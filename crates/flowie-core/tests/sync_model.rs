//! A model of per-node state sync, to check `treeloom`'s HLC, LWW merge, and
//! topology settlement rules.
//!
//! Each replica holds records whose fields are last-writer-wins registers stamped with
//! `treeloom::hlc::Hlc`, plus a grow-only set of purged ids. Replicas edit locally and swap
//! random subsets of their records in random order, duplicates included; at the end they sync
//! fully. Then every replica must hold the same records and derive the same outline via
//! `treeloom::topology`, with no cycles, nothing left waiting for a parent, no record lost,
//! and nothing hidden that was created after the last deletion on its path.

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet};

use proptest::collection::vec;
use proptest::prelude::*;
use treeloom::hlc::{Hlc, HlcClock};
use treeloom::merge::{merge_reg, Position, Reg};
use treeloom::topology::{view_parent, TopologyIndex, TopologyNode};

type Id = u32;
const ROOT: Id = 0;
/// Where a record shows while its parent hasn't arrived yet.
const SYNCING: Id = u32::MAX;
/// How long (in model time) a deleted subtree stays before a replica may purge it.
const RETENTION: u64 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Rec {
    /// Written once, by the replica that creates the node.
    created: Hlc,
    pos: Reg<Position<Id>>,
    text: Reg<u32>,
    deleted: Reg<bool>,
}

impl TopologyNode<Id> for Rec {
    fn parent(&self) -> Id {
        self.pos.v.parent
    }

    fn moved_from(&self) -> Id {
        self.pos.v.from
    }

    fn rank(&self) -> &str {
        &self.pos.v.rank
    }

    fn pos_at(&self) -> Hlc {
        self.pos.at
    }

    fn created_at(&self) -> Hlc {
        self.created
    }

    fn deleted_at(&self) -> Option<Hlc> {
        self.deleted.v.then_some(self.deleted.at)
    }
}

impl Rec {
    fn merge(&mut self, other: &Rec) {
        self.pos = merge_reg(&self.pos, &other.pos);
        self.text = merge_reg(&self.text, &other.text);
        self.deleted = merge_reg(&self.deleted, &other.deleted);
    }

    fn clocks(&self) -> [Hlc; 3] {
        [self.pos.at, self.text.at, self.deleted.at]
    }
}

struct Replica {
    /// How far this replica's wall clock is off.
    skew: i64,
    clock: HlcClock,
    records: BTreeMap<Id, Rec>,
    purged: BTreeSet<Id>,
}

impl Replica {
    fn new(actor: u8, skew: i64) -> Self {
        Replica { skew, clock: HlcClock::new(u64::from(actor)), records: BTreeMap::new(), purged: BTreeSet::new() }
    }

    fn wall(&self, t: u64) -> u64 {
        (t as i64 + self.skew).max(0) as u64
    }

    fn tick(&mut self, t: u64) -> Hlc {
        self.clock.tick(self.wall(t) as i64)
    }

    fn receive(&mut self, id: Id, rec: &Rec) {
        for at in rec.clocks() {
            self.clock.observe(at);
        }
        if self.purged.contains(&id) {
            return;
        }
        match self.records.get_mut(&id) {
            Some(mine) => mine.merge(rec),
            None => {
                self.records.insert(id, rec.clone());
            }
        }
    }

    fn receive_purge(&mut self, id: Id) {
        self.purged.insert(id);
        self.records.remove(&id);
    }

    fn view(&self) -> View {
        View::derive(&self.records, &self.purged)
    }
}

/// The outline derived from the records via `treeloom::topology`.
#[derive(Debug, PartialEq, Eq)]
struct View {
    parent: BTreeMap<Id, Id>,
    children: BTreeMap<Id, Vec<Id>>,
    /// Deleted subtree roots whose deletion stands.
    deleted: BTreeSet<Id>,
    reachable: BTreeSet<Id>,
    /// Nodes whose latest move the view undid to break a cycle.
    undone: BTreeSet<Id>,
}

impl View {
    fn derive(records: &BTreeMap<Id, Rec>, purged: &BTreeSet<Id>) -> View {
        let mut topo = TopologyIndex::<Id, RandomState>::default();
        topo.rebuild(ROOT, records, purged);

        let parent: BTreeMap<Id, Id> =
            records.keys().map(|&id| (id, view_parent(records, purged, &topo.moved, ROOT, id).unwrap_or(SYNCING))).collect();

        let children: BTreeMap<Id, Vec<Id>> = topo.children.into_iter().filter(|(_, kids)| !kids.is_empty()).collect();

        let deleted: BTreeSet<Id> = records.iter().filter(|(id, r)| r.deleted.v && !topo.revived.contains(id)).map(|(&id, _)| id).collect();

        let reachable: BTreeSet<Id> = records.keys().copied().filter(|id| !topo.hidden.contains(id)).collect();

        let undone: BTreeSet<Id> = topo.moved.keys().copied().collect();

        View { parent, children, deleted, reachable, undone }
    }

    fn subtree(&self, id: Id) -> Vec<Id> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() {
            if let Some(list) = self.children.get(&out[i]) {
                out.extend(list);
            }
            i += 1;
        }
        out
    }
}

/// splitmix64, seeded per step so a history replays exactly.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn pick(&mut self, xs: &[Id]) -> Option<Id> {
        (!xs.is_empty()).then(|| xs[self.below(xs.len() as u64) as usize])
    }

    fn shuffle<T>(&mut self, xs: &mut [T]) {
        for i in (1..xs.len()).rev() {
            xs.swap(i, self.below(i as u64 + 1) as usize);
        }
    }
}

/// How often the random histories hit each rule, so a weak generator can't pass quietly.
#[derive(Default, Debug)]
struct Stats {
    cycles: usize,
    waiting: usize,
    revived: usize,
    restores: usize,
    purges: usize,
    purged_parents: usize,
}

struct Sim {
    stats: Stats,
    rng: Rng,
    /// True time; each replica reads it through its own skew.
    t: u64,
    replicas: Vec<Replica>,
    next_id: Id,
    created: BTreeSet<Id>,
}

impl Sim {
    fn new(seed: u64, skews: &[i64]) -> Self {
        let replicas = skews.iter().enumerate().map(|(i, &s)| Replica::new(i as u8 + 1, s)).collect();
        Sim { stats: Stats::default(), rng: Rng(seed), t: 100, replicas, next_id: 1, created: BTreeSet::new() }
    }

    fn advance(&mut self, dt: u64) {
        self.t += dt;
    }

    fn create(&mut self, r: usize, parent: Id) -> Id {
        let id = self.next_id;
        self.next_id += 1;
        self.created.insert(id);
        let rank = format!("{:04}", self.rng.below(1000));
        let rep = &mut self.replicas[r];
        let at = rep.tick(self.t);
        let pos = Reg::new(Position { parent, rank, from: parent }, at);
        rep.records.insert(id, Rec { created: at, pos, text: Reg::new(0, at), deleted: Reg::new(false, at) });
        id
    }

    fn move_to(&mut self, r: usize, node: Id, parent: Id) {
        let from = self.replicas[r].view().parent[&node];
        let rank = format!("{:04}", self.rng.below(1000));
        let rep = &mut self.replicas[r];
        let at = rep.tick(self.t);
        rep.records.get_mut(&node).unwrap().pos = Reg::new(Position { parent, rank, from }, at);
    }

    fn edit(&mut self, r: usize, node: Id) {
        let text = self.rng.below(1000) as u32;
        let rep = &mut self.replicas[r];
        let at = rep.tick(self.t);
        rep.records.get_mut(&node).unwrap().text = Reg::new(text, at);
    }

    fn set_deleted(&mut self, r: usize, node: Id, deleted: bool) {
        let rep = &mut self.replicas[r];
        let at = rep.tick(self.t);
        rep.records.get_mut(&node).unwrap().deleted = Reg::new(deleted, at);
    }

    /// Deletes a subtree for good: it leaves the records and joins the purged set.
    fn purge(&mut self, r: usize, root: Id) {
        for id in self.replicas[r].view().subtree(root) {
            self.replicas[r].receive_purge(id);
        }
    }

    /// Sends `a`'s records and purges to `b`: all of them, or (when `partial`) a random part,
    /// in random order, with some sent twice.
    fn send(&mut self, a: usize, b: usize, partial: bool) {
        let mut recs: Vec<(Id, Rec)> = self.replicas[a].records.iter().map(|(&id, r)| (id, r.clone())).collect();
        let mut purged: Vec<Id> = self.replicas[a].purged.iter().copied().collect();
        if partial {
            recs.retain(|_| self.rng.chance(60));
            purged.retain(|_| self.rng.chance(60));
            let again: Vec<(Id, Rec)> = recs.iter().filter(|_| self.rng.chance(10)).cloned().collect();
            recs.extend(again);
            self.rng.shuffle(&mut recs);
        }
        for id in purged {
            self.replicas[b].receive_purge(id);
        }
        for (id, rec) in &recs {
            self.replicas[b].receive(*id, rec);
        }
    }

    fn sync_all(&mut self) {
        let n = self.replicas.len();
        for _ in 0..2 {
            for a in 0..n {
                for b in 0..n {
                    if a != b {
                        self.send(a, b, false);
                    }
                }
            }
        }
    }

    /// One random local edit on replica `r`, on what it can see.
    fn random_edit(&mut self, r: usize) {
        let view = self.replicas[r].view();
        let visible: Vec<Id> = view.reachable.iter().copied().collect();
        let mut targets = visible.clone();
        targets.push(ROOT);
        match self.rng.below(10) {
            0..=3 => {
                let parent = self.rng.pick(&targets).unwrap();
                self.create(r, parent);
            }
            4 | 5 => {
                let Some(node) = self.rng.pick(&visible) else { return };
                let below: BTreeSet<Id> = view.subtree(node).into_iter().collect();
                let allowed: Vec<Id> = targets.iter().copied().filter(|t| !below.contains(t)).collect();
                let parent = self.rng.pick(&allowed).unwrap();
                self.move_to(r, node, parent);
            }
            6 => {
                if let Some(node) = self.rng.pick(&visible) {
                    self.edit(r, node);
                }
            }
            7 => {
                if let Some(node) = self.rng.pick(&visible) {
                    self.set_deleted(r, node, true);
                }
            }
            8 => {
                let restorable: Vec<Id> = view
                    .deleted
                    .iter()
                    .copied()
                    .filter(|d| {
                        let p = view.parent[d];
                        p == ROOT || view.reachable.contains(&p)
                    })
                    .collect();
                if let Some(node) = self.rng.pick(&restorable) {
                    self.set_deleted(r, node, false);
                    self.stats.restores += 1;
                }
            }
            _ => {
                let rep = &self.replicas[r];
                let now = rep.wall(self.t);
                let expired: Vec<Id> = view.deleted.iter().copied().filter(|d| rep.records[d].deleted.at.wall + RETENTION <= now).collect();
                if let Some(node) = self.rng.pick(&expired) {
                    self.purge(r, node);
                    self.stats.purges += 1;
                }
            }
        }
        self.observe(r);
    }

    fn observe(&mut self, r: usize) {
        let rep = &self.replicas[r];
        let view = rep.view();
        let s = &mut self.stats;
        s.cycles += view.undone.len();
        s.waiting += view.parent.values().filter(|&&p| p == SYNCING).count();
        s.revived += rep.records.iter().filter(|(id, r)| r.deleted.v && !view.deleted.contains(id)).count();
        s.purged_parents += rep.records.values().filter(|r| rep.purged.contains(&r.pos.v.parent)).count();
    }

    fn check_converged(&self) {
        let first = &self.replicas[0];
        for rep in &self.replicas[1..] {
            assert_eq!(rep.records, first.records, "records differ between replicas");
            assert_eq!(rep.purged, first.purged, "purged ids differ between replicas");
        }
        let view = first.view();
        for rep in &self.replicas[1..] {
            assert_eq!(rep.view(), view, "views differ between replicas");
        }
        assert!(view.parent.values().all(|&p| p != SYNCING), "a record still waits for its parent");
        assert!(first.records.keys().all(|id| !first.purged.contains(id)), "a stale record revived a purged one");
        for id in &self.created {
            assert!(first.records.contains_key(id) || first.purged.contains(id), "{id} was lost");
        }
        for (&id, rec) in &first.records {
            if view.reachable.contains(&id) {
                continue;
            }
            let mut n = id;
            let explained = loop {
                if n == ROOT {
                    break false;
                }
                let r = &first.records[&n];
                if view.deleted.contains(&n) && r.deleted.at > rec.created {
                    break true;
                }
                n = view.parent[&n];
            };
            assert!(explained, "{id} is hidden though nothing above it was deleted after it was created");
        }
        for (&id, rec) in first.records.iter().filter(|(id, r)| r.deleted.v && !view.deleted.contains(id)) {
            let explained = view.subtree(id).into_iter().skip(1).any(|d| {
                let dr = &first.records[&d];
                let mut n = view.parent[&d];
                while n != id && !view.deleted.contains(&n) {
                    n = view.parent[&n];
                }
                !dr.deleted.v && dr.created > rec.deleted.at && n == id
            });
            assert!(explained, "{id} is revived though nothing new would show under it");
        }
    }
}

fn run(skews: &[i64], steps: &[u64]) -> Stats {
    let mut sim = Sim::new(0, skews);
    for &seed in steps {
        sim.rng = Rng(seed);
        let dt = sim.rng.below(4);
        sim.advance(dt);
        let n = sim.replicas.len() as u64;
        let a = sim.rng.below(n) as usize;
        if sim.rng.chance(65) {
            sim.random_edit(a);
        } else {
            let b = (a + 1 + sim.rng.below(n - 1) as usize) % n as usize;
            sim.send(a, b, true);
            sim.observe(b);
        }
    }
    sim.sync_all();
    sim.check_converged();
    sim.observe(0);
    sim.stats
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn random_histories_converge(
        skews in vec(-15i64..=15, 3),
        steps in vec(any::<u64>(), 1..150),
    ) {
        run(&skews, &steps);
    }
}

#[test]
fn random_histories_reach_every_rule() {
    let mut total = Stats::default();
    for seed in 0..300 {
        let mut rng = Rng(seed);
        let skews: Vec<i64> = (0..3).map(|_| rng.below(31) as i64 - 15).collect();
        let steps: Vec<u64> = (0..150).map(|_| rng.next()).collect();
        let s = run(&skews, &steps);
        total.cycles += s.cycles;
        total.waiting += s.waiting;
        total.revived += s.revived;
        total.restores += s.restores;
        total.purges += s.purges;
        total.purged_parents += s.purged_parents;
    }
    let Stats { cycles, waiting, revived, restores, purges, purged_parents } = total;
    for (rule, n) in [
        ("cycles", cycles),
        ("waiting", waiting),
        ("revived", revived),
        ("restores", restores),
        ("purges", purges),
        ("purged parents", purged_parents),
    ] {
        assert!(n > 0, "the random histories never hit {rule}");
    }
}

#[test]
fn concurrent_moves_that_close_a_cycle_undo_the_later_move() {
    let mut sim = Sim::new(1, &[0, 0]);
    let a = sim.create(0, ROOT);
    let b = sim.create(0, ROOT);
    sim.sync_all();
    sim.move_to(0, a, b);
    sim.advance(1);
    sim.move_to(1, b, a);
    sim.sync_all();
    sim.check_converged();
    let view = sim.replicas[0].view();
    assert_eq!(view.parent[&a], b, "the earlier move stands");
    assert_eq!(view.parent[&b], ROOT, "the later move goes back where it came from");
}

#[test]
fn a_child_added_under_a_concurrently_deleted_parent_brings_it_back() {
    let mut sim = Sim::new(2, &[0, 0]);
    let p = sim.create(0, ROOT);
    sim.sync_all();
    sim.set_deleted(0, p, true);
    sim.advance(1);
    let c = sim.create(1, p);
    sim.sync_all();
    sim.check_converged();
    let view = sim.replicas[0].view();
    assert!(view.reachable.contains(&p) && view.reachable.contains(&c));
}

#[test]
fn a_child_the_deleting_device_had_seen_stays_in_the_trash() {
    let mut sim = Sim::new(3, &[0, 0]);
    let p = sim.create(0, ROOT);
    let c = sim.create(0, p);
    sim.sync_all();
    sim.advance(1);
    sim.set_deleted(1, p, true);
    sim.sync_all();
    sim.check_converged();
    let view = sim.replicas[0].view();
    assert!(view.deleted.contains(&p));
    assert!(!view.reachable.contains(&p) && !view.reachable.contains(&c));
}

#[test]
fn a_child_added_under_a_purged_parent_shows_at_the_top() {
    let mut sim = Sim::new(4, &[0, 0]);
    let p = sim.create(0, ROOT);
    sim.sync_all();
    sim.set_deleted(0, p, true);
    sim.advance(RETENTION + 1);
    sim.purge(0, p);
    sim.edit(1, p);
    let c = sim.create(1, p);
    sim.sync_all();
    sim.check_converged();
    let rep = &sim.replicas[1];
    assert!(rep.purged.contains(&p) && !rep.records.contains_key(&p), "stale edits don't revive a purge");
    let view = rep.view();
    assert_eq!(view.parent[&c], ROOT);
    assert!(view.reachable.contains(&c));
}

#[test]
fn a_record_waits_for_a_parent_that_hasnt_arrived() {
    let mut sim = Sim::new(5, &[0, 0]);
    let p = sim.create(0, ROOT);
    let c = sim.create(0, p);
    let rec = sim.replicas[0].records[&c].clone();
    sim.replicas[1].receive(c, &rec);
    let view = sim.replicas[1].view();
    assert_eq!(view.parent[&c], SYNCING);
    assert!(!view.reachable.contains(&c));
    sim.sync_all();
    let view = sim.replicas[1].view();
    assert_eq!(view.parent[&c], p);
    assert!(view.reachable.contains(&c));
}

#[test]
fn content_hidden_by_a_nested_deletion_does_not_bring_back_the_outer_one() {
    let mut sim = Sim::new(7, &[0, 0]);
    let a = sim.create(0, ROOT);
    let b = sim.create(0, a);
    sim.sync_all();
    sim.advance(1);
    sim.set_deleted(0, a, true);
    sim.advance(1);
    let c = sim.create(1, b);
    sim.advance(1);
    sim.set_deleted(1, b, true);
    sim.sync_all();
    sim.check_converged();
    let view = sim.replicas[0].view();
    assert_eq!(view.deleted, [a, b].into());
    assert!([a, b, c].iter().all(|id| !view.reachable.contains(id)));
}

#[test]
fn a_slow_clock_can_leave_a_concurrent_child_in_the_trash() {
    let mut sim = Sim::new(6, &[0, -30]);
    let p = sim.create(0, ROOT);
    sim.sync_all();
    sim.advance(10);
    sim.set_deleted(0, p, true);
    let c = sim.create(1, p);
    sim.sync_all();
    sim.check_converged();
    let view = sim.replicas[0].view();
    assert!(!view.reachable.contains(&c));
    assert!(sim.replicas[0].records.contains_key(&c));
    sim.set_deleted(0, p, false);
    assert!(sim.replicas[0].view().reachable.contains(&c));
}
