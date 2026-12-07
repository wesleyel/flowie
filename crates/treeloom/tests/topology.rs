//! Standalone movable-tree CRDT topology tests and multi-replica convergence proptests.

use std::collections::{BTreeMap, BTreeSet};

use proptest::collection::vec;
use proptest::prelude::*;
use serde::{Deserialize, Serialize};
use treeloom::hlc::{Hlc, HlcClock};
use treeloom::merge::{later, merge_reg, Position, Reg};
use treeloom::topology::{MovableTree, TopologyNode, TreeRecord};

type Id = u32;
const ROOT: Id = 0;
const RETENTION: u64 = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Rec {
    created: Hlc,
    pos: Reg<Position<Id>>,
    text: Reg<u32>,
    deleted: Reg<bool>,
}

impl Rec {
    fn merge(&self, other: &Self) -> Self {
        Self {
            created: self.created.min(other.created),
            pos: merge_reg(&self.pos, &other.pos),
            text: merge_reg(&self.text, &other.text),
            deleted: merge_reg(&self.deleted, &other.deleted),
        }
    }

    fn to_tree_record(&self, id: Id) -> TreeRecord<Id, u32> {
        TreeRecord {
            id,
            parent: self.pos.v.parent,
            moved_from: self.pos.v.from,
            rank: format!("{:04}", self.pos.v.rank),
            pos_at: self.pos.at,
            created_at: self.created,
            deleted_at: self.deleted.v.then_some(self.deleted.at),
            value: self.text.v,
        }
    }
}

struct Replica {
    skew: i64,
    clock: HlcClock,
    records: BTreeMap<Id, Rec>,
    purged: BTreeMap<Id, Hlc>,
}

impl Replica {
    fn new(actor: u64, skew: i64) -> Self {
        Self { skew, clock: HlcClock::new(actor), records: BTreeMap::new(), purged: BTreeMap::new() }
    }

    fn wall(&self, t: u64) -> i64 {
        (t as i64 + self.skew).max(0)
    }

    fn tick(&mut self, t: u64) -> Hlc {
        self.clock.tick(self.wall(t))
    }

    fn receive(&mut self, id: Id, rec: &Rec) {
        self.clock.observe(rec.created);
        self.clock.observe(rec.pos.at);
        self.clock.observe(rec.text.at);
        self.clock.observe(rec.deleted.at);
        if self.purged.contains_key(&id) {
            return;
        }
        match self.records.get_mut(&id) {
            Some(mine) => *mine = mine.merge(rec),
            None => {
                self.records.insert(id, rec.clone());
            }
        }
    }

    fn receive_purge(&mut self, id: Id, at: Hlc) {
        self.clock.observe(at);
        let merged = self.purged.get(&id).map_or(at, |prev| (*prev).max(at));
        self.purged.insert(id, merged);
        self.records.remove(&id);
    }

    fn tree(&self) -> MovableTree<Id, u32> {
        MovableTree::from_parts(
            ROOT,
            self.records.iter().map(|(&id, r)| r.to_tree_record(id)),
            self.purged.iter().map(|(&id, &at)| (id, at)),
        )
    }
}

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

fn run_history(skews: &[i64], steps: &[u64]) {
    let mut replicas: Vec<Replica> = skews.iter().enumerate().map(|(i, &s)| Replica::new(i as u64 + 1, s)).collect();
    let mut t = 100u64;
    let mut next_id = 1u32;
    let mut created = BTreeSet::new();

    for &seed in steps {
        let mut rng = Rng(seed);
        t += rng.below(4);
        let n = replicas.len() as u64;
        let a = rng.below(n) as usize;
        if rng.chance(65) {
            let tree = replicas[a].tree();
            let visible = tree.descendants(ROOT);
            let mut targets = visible.clone();
            targets.push(ROOT);
            match rng.below(10) {
                0..=3 => {
                    let parent = rng.pick(&targets).unwrap();
                    let id = next_id;
                    next_id += 1;
                    created.insert(id);
                    let rank = format!("{:04}", rng.below(1000));
                    let at = replicas[a].tick(t);
                    replicas[a].records.insert(
                        id,
                        Rec {
                            created: at,
                            pos: Reg::new(Position { parent, rank, from: parent }, at),
                            text: Reg::new(0, at),
                            deleted: Reg::new(false, at),
                        },
                    );
                }
                4 | 5 => {
                    if let Some(node) = rng.pick(&visible) {
                        let mut below: BTreeSet<Id> = tree.descendants(node).into_iter().collect();
                        below.insert(node);
                        let allowed: Vec<Id> = targets.iter().copied().filter(|x| !below.contains(x)).collect();
                        let parent = rng.pick(&allowed).unwrap();
                        let from = tree.parent(node).unwrap_or(ROOT);
                        let rank = format!("{:04}", rng.below(1000));
                        let at = replicas[a].tick(t);
                        replicas[a].records.get_mut(&node).unwrap().pos = Reg::new(Position { parent, rank, from }, at);
                    }
                }
                6 => {
                    if let Some(node) = rng.pick(&visible) {
                        let val = rng.below(1000) as u32;
                        let at = replicas[a].tick(t);
                        replicas[a].records.get_mut(&node).unwrap().text = Reg::new(val, at);
                    }
                }
                7 => {
                    if let Some(node) = rng.pick(&visible) {
                        let at = replicas[a].tick(t);
                        replicas[a].records.get_mut(&node).unwrap().deleted = Reg::new(true, at);
                    }
                }
                8 => {
                    let restorable: Vec<Id> = tree
                        .trashed()
                        .into_iter()
                        .filter(|&d| {
                            let p = tree.parent(d).unwrap_or(ROOT);
                            p == ROOT || tree.contains(p)
                        })
                        .collect();
                    if let Some(node) = rng.pick(&restorable) {
                        let at = replicas[a].tick(t);
                        replicas[a].records.get_mut(&node).unwrap().deleted = Reg::new(false, at);
                    }
                }
                _ => {
                    let now = replicas[a].wall(t) as u64;
                    let expired: Vec<Id> =
                        tree.trashed().into_iter().filter(|d| replicas[a].records[d].deleted.at.wall + RETENTION <= now).collect();
                    if let Some(root_del) = rng.pick(&expired) {
                        let to_purge = tree.trashed_subtree(root_del);
                        let at = replicas[a].tick(t);
                        for id in to_purge {
                            replicas[a].receive_purge(id, at);
                        }
                    }
                }
            }
        } else {
            let b = (a + 1 + rng.below(n - 1) as usize) % n as usize;
            let mut recs: Vec<(Id, Rec)> = replicas[a].records.iter().map(|(&id, r)| (id, r.clone())).collect();
            let mut purged: Vec<(Id, Hlc)> = replicas[a].purged.iter().map(|(&id, &at)| (id, at)).collect();
            recs.retain(|_| rng.chance(60));
            purged.retain(|_| rng.chance(60));
            let dup: Vec<(Id, Rec)> = recs.iter().filter(|_| rng.chance(10)).cloned().collect();
            recs.extend(dup);
            rng.shuffle(&mut recs);
            for (id, at) in purged {
                replicas[b].receive_purge(id, at);
            }
            for (id, rec) in &recs {
                replicas[b].receive(*id, rec);
            }
        }
    }

    // Full anti-entropy sync.
    for _ in 0..2 {
        for a in 0..replicas.len() {
            for b in 0..replicas.len() {
                if a == b {
                    continue;
                }
                let recs: Vec<(Id, Rec)> = replicas[a].records.iter().map(|(&id, r)| (id, r.clone())).collect();
                let purged: Vec<(Id, Hlc)> = replicas[a].purged.iter().map(|(&id, &at)| (id, at)).collect();
                for (id, at) in purged {
                    replicas[b].receive_purge(id, at);
                }
                for (id, rec) in &recs {
                    replicas[b].receive(*id, rec);
                }
            }
        }
    }

    let first_tree = replicas[0].tree();
    let expected_desc = first_tree.descendants(ROOT);
    let expected_trashed = first_tree.trashed();
    for rep in &replicas[1..] {
        assert_eq!(rep.records, replicas[0].records);
        assert_eq!(rep.purged, replicas[0].purged);
        let t = rep.tree();
        assert_eq!(t.descendants(ROOT), expected_desc);
        assert_eq!(t.trashed(), expected_trashed);
    }

    for &id in replicas[0].records.keys() {
        // No waiting records remain after full sync.
        assert!(first_tree.parent(id).is_some(), "record {id} still waiting");
        // Every parent chain reaches ROOT without cycles.
        let mut cur = id;
        for _ in 0..=replicas[0].records.len() {
            if cur == ROOT {
                break;
            }
            cur = first_tree.parent(cur).unwrap();
        }
        assert_eq!(cur, ROOT, "cycle through {id}");
    }
    for id in created {
        assert!(replicas[0].records.contains_key(&id) || replicas[0].purged.contains_key(&id), "record {id} lost");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn movable_tree_replicas_converge(
        skews in vec(-15i64..=15, 3),
        steps in vec(any::<u64>(), 1..120),
    ) {
        run_history(&skews, &steps);
    }
}

fn hlc(wall: u64, actor: u64) -> Hlc {
    Hlc { wall, counter: 0, actor }
}

fn rec(
    id: Id,
    parent: Id,
    moved_from: Id,
    rank: &str,
    pos_at: Hlc,
    created_at: Hlc,
    deleted_at: Option<Hlc>,
) -> TreeRecord<Id, &'static str> {
    TreeRecord { id, parent, moved_from, rank: rank.into(), pos_at, created_at, deleted_at, value: "" }
}

#[test]
fn cycle_breaking_uses_moved_from_once_then_root() {
    // Node 1 was under 3; concurrently 1 moved under 2 and 2 moved under 1.
    // Node 2 moved later (wall 20 > wall 10), and its `moved_from` is 1 (still forms a cycle? No, 0).
    // Also test a case where `moved_from` itself would close another cycle -> falls back to ROOT.
    let tree = MovableTree::from_parts(
        ROOT,
        [
            rec(1, 2, 1, "a0", hlc(10, 1), hlc(1, 1), None),
            rec(2, 1, 1, "a1", hlc(20, 2), hlc(1, 2), None), // moved_from=1, same as parent -> second cycle -> ROOT
        ],
        [],
    );
    assert_eq!(tree.parent(2), Some(ROOT));
    assert_eq!(tree.parent(1), Some(2));
    assert_eq!(tree.descendants(ROOT), vec![2, 1]);

    // When `moved_from` is a non-cycling ancestor `3`, the undone move lands back under `3`.
    let tree2 = MovableTree::from_parts(
        ROOT,
        [
            rec(3, ROOT, ROOT, "a0", hlc(1, 1), hlc(1, 1), None),
            rec(1, 2, 3, "a0", hlc(20, 1), hlc(2, 1), None),
            rec(2, 1, 3, "a1", hlc(10, 2), hlc(3, 2), None),
        ],
        [],
    );
    assert_eq!(tree2.parent(1), Some(3));
    assert_eq!(tree2.parent(2), Some(1));
    assert_eq!(tree2.descendants(ROOT), vec![3, 1, 2]);
}

#[test]
fn waiting_vs_purged_parent_and_revival_with_nested_deletion() {
    let tree = MovableTree::from_parts(
        ROOT,
        [
            rec(1, 99, ROOT, "a0", hlc(1, 1), hlc(1, 1), None), // 99 is missing -> waiting
            rec(2, 88, ROOT, "a1", hlc(1, 1), hlc(1, 1), None), // 88 is purged -> ROOT
            // Revival: 10 deleted at 100, 11 under 10 deleted at 300, 12 under 11 created at 200 -> 10 stays deleted!
            rec(10, ROOT, ROOT, "a2", hlc(1, 1), hlc(50, 1), Some(hlc(100, 1))),
            rec(11, 10, 10, "a0", hlc(1, 1), hlc(50, 1), Some(hlc(300, 1))),
            rec(12, 11, 11, "a0", hlc(1, 1), hlc(200, 1), None),
        ],
        [(88, hlc(5, 1))],
    );
    assert_eq!(tree.parent(1), None);
    assert!(!tree.contains(1));
    assert_eq!(tree.parent(2), Some(ROOT));
    assert!(tree.contains(2));
    assert!(!tree.contains(10));
    assert_eq!(tree.trashed(), vec![10]);
    assert_eq!(tree.trashed_subtree(10), vec![10]); // stops at nested standing deletion 11

    // Now make 12 created at 400 (> 300 and > 100): both 11 and 10 revive.
    let tree_revived = MovableTree::from_parts(
        ROOT,
        [
            rec(10, ROOT, ROOT, "a2", hlc(1, 1), hlc(50, 1), Some(hlc(100, 1))),
            rec(11, 10, 10, "a0", hlc(1, 1), hlc(50, 1), Some(hlc(300, 1))),
            rec(12, 11, 11, "a0", hlc(1, 1), hlc(400, 1), None),
        ],
        [],
    );
    assert!(tree_revived.contains(10));
    assert!(tree_revived.contains(11));
    assert!(tree_revived.contains(12));
    assert!(tree_revived.trashed().is_empty());

    // Sibling sort by (rank, id) and TopologyNode trait usage check:
    let node_rec = tree_revived.record(12).unwrap();
    assert_eq!(node_rec.rank(), "a0");
    let _ = later::<u32>(&None, &None);
}
