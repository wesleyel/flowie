//! Movable-tree CRDT topology settlement.
//!
//! Concurrent edits across replicas can produce records whose parent links disagree in ways
//! a single writer never creates:
//! - **Cycles**: concurrent moves put `A` under `B` and `B` under `A`. [`undo_cycles`]
//!   breaks cycles deterministically by undoing the move with the largest `(pos_at, id)` back
//!   to `moved_from` on its first undo (when `moved_from` is present and not self), or to
//!   `root` otherwise.
//! - **Waiting parents**: a child arrives before its parent. [`view_parent`] returns `None`
//!   so the child waits hidden until the parent arrives, unless the parent is in the purged
//!   tombstone set—in which case it surfaces at `root`.
//! - **Revival**: a non-deleted descendant created after a deleted ancestor's deletion
//!   clock (`created_at > deleted_at`) revives that deleted ancestor bottom-up via
//!   [`revivals`], unless hidden behind a nested standing deletion.
//!
//! All settlement functions are parameterized over `Id` and `S: BuildHasher` so callers can
//! plug in custom hashers (such as identity/mixing hashers on UUID keys) with zero extra
//! allocation.

use std::collections::hash_map::RandomState;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasher, Hash};

use crate::hlc::Hlc;

/// Minimal per-node metadata required to settle movable-tree CRDT topology.
pub trait TopologyNode<Id> {
    /// Recorded parent id.
    fn parent(&self) -> Id;
    /// Parent id the node moved away from on its latest move.
    fn moved_from(&self) -> Id;
    /// Sibling order key (compared lexicographically, breaking ties by `id`).
    fn rank(&self) -> &str;
    /// Clock of the latest position (`parent`/`rank`) write.
    fn pos_at(&self) -> Hlc;
    /// Creation clock of the record.
    fn created_at(&self) -> Hlc;
    /// Deletion clock (`Some(hlc)`) if soft-deleted, or `None` if live.
    fn deleted_at(&self) -> Option<Hlc>;
}

/// Read-only record collection abstraction for topology settlement.
pub trait RecordMap<Id> {
    /// Stored record type.
    type Record: TopologyNode<Id>;

    /// Looks up a record by `id`.
    fn get_record(&self, id: &Id) -> Option<&Self::Record>;

    /// Returns `true` if `id` is present in the record collection.
    fn contains_record(&self, id: &Id) -> bool {
        self.get_record(id).is_some()
    }

    /// Number of stored records.
    fn record_count(&self) -> usize;

    /// Appends all stored ids excluding `root` to `out`.
    fn push_ids_excluding(&self, root: Id, out: &mut Vec<Id>);

    /// Invokes `f` for each stored `(id, record)` pair.
    fn for_each_record(&self, f: impl FnMut(Id, &Self::Record));
}

impl<Id, R, S> RecordMap<Id> for HashMap<Id, R, S>
where
    Id: Copy + Eq + Hash,
    R: TopologyNode<Id>,
    S: BuildHasher,
{
    type Record = R;

    #[inline]
    fn get_record(&self, id: &Id) -> Option<&R> {
        self.get(id)
    }

    #[inline]
    fn contains_record(&self, id: &Id) -> bool {
        self.contains_key(id)
    }

    #[inline]
    fn record_count(&self) -> usize {
        self.len()
    }

    fn push_ids_excluding(&self, root: Id, out: &mut Vec<Id>) {
        out.extend(self.keys().copied().filter(|id| *id != root));
    }

    fn for_each_record(&self, mut f: impl FnMut(Id, &R)) {
        for (&id, rec) in self {
            f(id, rec);
        }
    }
}

impl<Id, R> RecordMap<Id> for BTreeMap<Id, R>
where
    Id: Copy + Ord,
    R: TopologyNode<Id>,
{
    type Record = R;

    #[inline]
    fn get_record(&self, id: &Id) -> Option<&R> {
        self.get(id)
    }

    #[inline]
    fn contains_record(&self, id: &Id) -> bool {
        self.contains_key(id)
    }

    #[inline]
    fn record_count(&self) -> usize {
        self.len()
    }

    fn push_ids_excluding(&self, root: Id, out: &mut Vec<Id>) {
        out.extend(self.keys().copied().filter(|id| *id != root));
    }

    fn for_each_record(&self, mut f: impl FnMut(Id, &R)) {
        for (&id, rec) in self {
            f(id, rec);
        }
    }
}

/// Set of ids permanently removed (tombstones).
pub trait PurgedSet<Id> {
    /// Returns `true` if `id` was permanently purged.
    fn is_purged(&self, id: &Id) -> bool;
}

impl<Id, S> PurgedSet<Id> for HashSet<Id, S>
where
    Id: Eq + Hash,
    S: BuildHasher,
{
    #[inline]
    fn is_purged(&self, id: &Id) -> bool {
        self.contains(id)
    }
}

impl<Id: Ord> PurgedSet<Id> for BTreeSet<Id> {
    #[inline]
    fn is_purged(&self, id: &Id) -> bool {
        self.contains(id)
    }
}

impl<Id, V, S> PurgedSet<Id> for HashMap<Id, V, S>
where
    Id: Eq + Hash,
    S: BuildHasher,
{
    #[inline]
    fn is_purged(&self, id: &Id) -> bool {
        self.contains_key(id)
    }
}

impl<Id: Ord, V> PurgedSet<Id> for BTreeMap<Id, V> {
    #[inline]
    fn is_purged(&self, id: &Id) -> bool {
        self.contains_key(id)
    }
}

/// Resolves the raw indexing parent of a record: cycle override if present, `root` if the
/// recorded parent is missing and purged, or the recorded parent otherwise (even if missing).
#[inline]
pub fn settled_parent_raw<Id, M, P, S>(records: &M, purged: &P, moved: &HashMap<Id, Id, S>, root: Id, id: Id, raw_parent: Id) -> Id
where
    Id: Copy + Eq + Hash,
    M: RecordMap<Id>,
    P: PurgedSet<Id>,
    S: BuildHasher,
{
    if let Some(&parent) = moved.get(&id) {
        return parent;
    }
    if raw_parent != root && !records.contains_record(&raw_parent) && purged.is_purged(&raw_parent) {
        return root;
    }
    raw_parent
}

/// Resolves the visible parent of `id`:
/// - `Some(root)` if `id == root` or its missing parent was permanently purged,
/// - `Some(parent)` if `parent` is present (or settled via `moved`),
/// - `None` if `id` is missing or its parent has not arrived yet (waiting/hidden).
#[inline]
pub fn view_parent<Id, M, P, S>(records: &M, purged: &P, moved: &HashMap<Id, Id, S>, root: Id, id: Id) -> Option<Id>
where
    Id: Copy + Eq + Hash,
    M: RecordMap<Id>,
    P: PurgedSet<Id>,
    S: BuildHasher,
{
    if id == root {
        return Some(root);
    }
    let rec = records.get_record(&id)?;
    let p = settled_parent_raw(records, purged, moved, root, id, rec.parent());
    if p == root || records.contains_record(&p) {
        Some(p)
    } else {
        None
    }
}

/// Finds the first parent cycle walking up from `ids` in order, applying `moved` overrides.
///
/// Missing parents end a walk (waiting records cannot participate in cycles).
pub fn find_cycle<Id, M, S>(records: &M, ids: &[Id], moved: &HashMap<Id, Id, S>, root: Id) -> Option<Vec<Id>>
where
    Id: Copy + Eq + Hash,
    M: RecordMap<Id>,
    S: BuildHasher + Default,
{
    use std::collections::hash_map::Entry;
    let mut visited: HashMap<Id, u32, S> = HashMap::with_capacity_and_hasher(records.record_count(), S::default());
    let mut path: Vec<Id> = Vec::new();
    let mut mark: u32 = 0;
    for &start in ids {
        if start == root || visited.contains_key(&start) {
            continue;
        }
        mark = mark.wrapping_add(1);
        if mark == 0 {
            visited.clear();
            mark = 1;
        }
        path.clear();
        let mut n = start;
        while n != root {
            match visited.entry(n) {
                Entry::Occupied(e) => {
                    if *e.get() == mark {
                        let i = path.iter().position(|&x| x == n).expect("marked node is on path");
                        return Some(path.split_off(i));
                    }
                    break;
                }
                Entry::Vacant(e) => {
                    let Some(rec) = records.get_record(&n) else {
                        break;
                    };
                    e.insert(mark);
                    path.push(n);
                    n = if moved.is_empty() { rec.parent() } else { moved.get(&n).copied().unwrap_or_else(|| rec.parent()) };
                }
            }
        }
    }
    None
}

/// Fast allocation-minimal cycle existence check that avoids sorting `ids` when the tree is acyclic.
fn has_any_cycle<Id, M, S>(records: &M, root: Id) -> bool
where
    Id: Copy + Eq + Hash,
    M: RecordMap<Id>,
    S: BuildHasher + Default,
{
    use std::collections::hash_map::Entry;
    let count = records.record_count();
    if count == 0 {
        return false;
    }
    let mut visited: HashMap<Id, u32, S> = HashMap::with_capacity_and_hasher(count, S::default());
    let mut mark: u32 = 0;
    let mut found = false;
    records.for_each_record(|start, rec| {
        if found || start == root {
            return;
        }
        let first_parent = match visited.entry(start) {
            Entry::Occupied(_) => return,
            Entry::Vacant(e) => {
                mark = mark.wrapping_add(1);
                if mark == 0 {
                    found = true;
                    return;
                }
                e.insert(mark);
                rec.parent()
            }
        };
        let mut n = first_parent;
        while n != root {
            match visited.entry(n) {
                Entry::Occupied(e) => {
                    if *e.get() == mark {
                        found = true;
                    }
                    break;
                }
                Entry::Vacant(e) => {
                    let Some(r) = records.get_record(&n) else {
                        break;
                    };
                    e.insert(mark);
                    n = r.parent();
                }
            }
        }
    });
    found
}

/// Computes cycle-breaking parent overrides (`id -> settled_parent`) deterministically.
///
/// Walks ids in [`Ord`] order; whenever a cycle is found, undoes the move with maximum
/// `(pos_at, id)` back to `moved_from` on its first undo (if `moved_from != latest` and
/// `moved_from == root` or present in `records`), or to `root` otherwise. Repeats until acyclic.
pub fn undo_cycles<Id, M, S>(records: &M, root: Id) -> HashMap<Id, Id, S>
where
    Id: Copy + Eq + Ord + Hash,
    M: RecordMap<Id>,
    S: BuildHasher + Default,
{
    let mut moved: HashMap<Id, Id, S> = HashMap::default();
    if !has_any_cycle::<Id, M, S>(records, root) {
        return moved;
    }
    let mut undone: HashMap<Id, u32, S> = HashMap::default();
    let mut ids = Vec::with_capacity(records.record_count());
    records.push_ids_excluding(root, &mut ids);
    ids.sort_unstable();
    while let Some(cycle) = find_cycle(records, &ids, &moved, root) {
        let latest = cycle
            .into_iter()
            .max_by_key(|c| (records.get_record(c).expect("cycle member exists").pos_at(), *c))
            .expect("cycle is non-empty");
        let times = undone.entry(latest).or_default();
        *times += 1;
        let from = records.get_record(&latest).expect("latest exists").moved_from();
        let back = *times == 1 && from != latest && (from == root || records.contains_record(&from));
        moved.insert(latest, if back { from } else { root });
    }
    moved
}

/// Returns `true` if placing `id` under `candidate_parent` would close a cycle under `moved`.
pub fn closes_cycle<Id, M, P, S>(records: &M, purged: &P, moved: &HashMap<Id, Id, S>, root: Id, id: Id, candidate_parent: Id) -> bool
where
    Id: Copy + Eq + Hash,
    M: RecordMap<Id>,
    P: PurgedSet<Id>,
    S: BuildHasher,
{
    if id == root {
        return false;
    }
    let mut n = candidate_parent;
    for _ in 0..=records.record_count() {
        if n == id {
            return true;
        }
        match records.get_record(&n) {
            Some(p) if n != root => {
                n = settled_parent_raw(records, purged, moved, root, n, p.parent());
            }
            _ => return false,
        }
    }
    true
}

/// Sorts sibling ids in place by `(rank, id)`.
pub fn sort_siblings<Id, M>(records: &M, siblings: &mut [Id])
where
    Id: Copy + Ord,
    M: RecordMap<Id>,
{
    if siblings.len() <= 1 {
        return;
    }
    if siblings.len() >= 64 {
        // Linear already-sorted fast path (common after batch imports with ascending ranks)
        // avoids allocating the temporary keyed vector.
        let mut prev_id = siblings[0];
        let mut prev_rank = records.get_record(&prev_id).expect("sibling exists").rank();
        let mut sorted = true;
        for &id in &siblings[1..] {
            let rank = records.get_record(&id).expect("sibling exists").rank();
            if (prev_rank, prev_id) > (rank, id) {
                sorted = false;
                break;
            }
            prev_rank = rank;
            prev_id = id;
        }
        if sorted {
            return;
        }
        let mut keyed: Vec<(&str, Id)> = siblings.iter().map(|&id| (records.get_record(&id).expect("sibling exists").rank(), id)).collect();
        keyed.sort_unstable();
        for (dst, (_, id)) in siblings.iter_mut().zip(keyed) {
            *dst = id;
        }
        return;
    }
    siblings.sort_unstable_by(|a, b| {
        let ra = records.get_record(a).expect("sibling exists").rank();
        let rb = records.get_record(b).expect("sibling exists").rank();
        ra.cmp(rb).then_with(|| a.cmp(b))
    });
}

/// Computes soft-deleted nodes revived by newer non-deleted descendants (`created_at > del_hlc`).
///
/// Computed bottom-up across the acyclic `children` forest: each subtree reports the newest
/// `created_at` of an unhidden non-deleted descendant. A deleted node whose subtree reports
/// `below > del_hlc` is revived and passes `below` upward (its own `created_at` does not
/// revive an ancestor); otherwise it becomes a standing deletion and passes `None` upward.
pub fn revivals<Id, M, S>(records: &M, children: &HashMap<Id, Vec<Id>, S>, root: Id) -> HashSet<Id, S>
where
    Id: Copy + Eq + Hash,
    M: RecordMap<Id>,
    S: BuildHasher + Default,
{
    let mut out: HashSet<Id, S> = HashSet::default();
    let mut newest: HashMap<Id, Option<Hlc>, S> = HashMap::default();
    let tops = children.keys().copied().filter(|id| *id == root || !records.contains_record(id));
    let mut stack: Vec<(Id, bool)> = tops.map(|id| (id, false)).collect();
    while let Some((id, done)) = stack.pop() {
        let kids = children.get(&id).into_iter().flatten();
        if !done {
            stack.push((id, true));
            stack.extend(kids.map(|&c| (c, false)));
            continue;
        }
        let below = kids.filter_map(|c| newest.get(c).copied().flatten()).max();
        let Some(rec) = records.get_record(&id).filter(|_| id != root) else {
            continue;
        };
        let up = match rec.deleted_at() {
            Some(at) if below.is_some_and(|b| b > at) => {
                out.insert(id);
                below
            }
            Some(_) => None,
            None => below.max(Some(rec.created_at())),
        };
        newest.insert(id, up);
    }
    out
}

/// Returns `true` if `id` is deleted and not revived.
#[inline]
pub fn is_standing_deletion<Id, M, S>(records: &M, revived: &HashSet<Id, S>, id: Id) -> bool
where
    Id: Copy + Eq + Hash,
    M: RecordMap<Id>,
    S: BuildHasher,
{
    records.get_record(&id).is_some_and(|r| r.deleted_at().is_some() && !revived.contains(&id))
}

/// Returns `true` if `id` is a standing deletion with no standing deletion above it
/// up to `root` or to a missing ancestor.
pub fn is_outermost_deletion<Id, M, P, S>(
    records: &M,
    purged: &P,
    moved: &HashMap<Id, Id, S>,
    hidden: &HashSet<Id, S>,
    revived: &HashSet<Id, S>,
    root: Id,
    id: Id,
) -> bool
where
    Id: Copy + Eq + Hash,
    M: RecordMap<Id>,
    P: PurgedSet<Id>,
    S: BuildHasher,
{
    let Some(rec) = records.get_record(&id) else {
        return false;
    };
    if rec.deleted_at().is_none() || revived.contains(&id) {
        return false;
    }
    let mut parent = settled_parent_raw(records, purged, moved, root, id, rec.parent());
    while parent != root && hidden.contains(&parent) {
        let Some(p) = records.get_record(&parent) else {
            break;
        };
        if p.deleted_at().is_some() && !revived.contains(&parent) {
            return false;
        }
        parent = settled_parent_raw(records, purged, moved, root, parent, p.parent());
    }
    true
}

/// Returns the ids of outermost standing deletions, ordered newest deletion HLC first,
/// breaking ties by `id`.
pub fn trashed<Id, M, P, S>(
    records: &M,
    purged: &P,
    moved: &HashMap<Id, Id, S>,
    hidden: &HashSet<Id, S>,
    revived: &HashSet<Id, S>,
    root: Id,
) -> Vec<Id>
where
    Id: Copy + Eq + Ord + Hash,
    M: RecordMap<Id>,
    P: PurgedSet<Id>,
    S: BuildHasher,
{
    let mut roots: Vec<(Hlc, Id)> = Vec::new();
    records.for_each_record(|id, rec| {
        if id != root && rec.deleted_at().is_some() && is_outermost_deletion(records, purged, moved, hidden, revived, root, id) {
            if let Some(at) = rec.deleted_at() {
                roots.push((at, id));
            }
        }
    });
    roots.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    roots.into_iter().map(|(_, id)| id).collect()
}

/// Returns the records in the standing-deleted subtree at `id` in pre-order (parents before
/// children), stopping at nested standing deletions. Returns empty if `id` is not a standing
/// deletion.
pub fn trashed_subtree<Id, M, S>(records: &M, children: &HashMap<Id, Vec<Id>, S>, revived: &HashSet<Id, S>, id: Id) -> Vec<Id>
where
    Id: Copy + Eq + Hash,
    M: RecordMap<Id>,
    S: BuildHasher,
{
    if !is_standing_deletion(records, revived, id) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut stack = vec![id];
    while let Some(n) = stack.pop() {
        out.push(n);
        let kids = children.get(&n).into_iter().flatten().rev();
        stack.extend(kids.copied().filter(|&c| records.get_record(&c).is_some_and(|r| r.deleted_at().is_none() || revived.contains(&c))));
    }
    out
}

/// Derived CRDT topology index over a record collection.
#[derive(Debug, Clone)]
pub struct TopologyIndex<Id, S = RandomState> {
    /// Parent -> all settled children (deleted or live), sorted by `(rank, id)`.
    pub children: HashMap<Id, Vec<Id>, S>,
    /// Parent -> sparse live-children override, only populated for parents whose live children
    /// differ from `children` (i.e. parents with at least one standing-deleted direct child).
    /// Absent parents inherit `children[parent]` directly; parents whose children are all deleted
    /// store an explicit empty `Vec`.
    pub live: HashMap<Id, Vec<Id>, S>,
    /// Records unreachable from `root` (standing deletions, their descendants, and waiting records).
    pub hidden: HashSet<Id, S>,
    /// Cycle-breaking parent overrides (`id -> view_parent`).
    pub moved: HashMap<Id, Id, S>,
    /// Deleted records revived by newer non-deleted descendants.
    pub revived: HashSet<Id, S>,
}

impl<Id, S: BuildHasher + Default> Default for TopologyIndex<Id, S> {
    fn default() -> Self {
        Self {
            children: HashMap::default(),
            live: HashMap::default(),
            hidden: HashSet::default(),
            moved: HashMap::default(),
            revived: HashSet::default(),
        }
    }
}

impl<Id, S> TopologyIndex<Id, S>
where
    Id: Copy + Eq + Ord + Hash,
    S: BuildHasher + Default,
{
    /// Recomputes the entire settled topology from `records` and `purged`.
    pub fn rebuild<M: RecordMap<Id>, P: PurgedSet<Id>>(&mut self, root: Id, records: &M, purged: &P) {
        self.moved = undo_cycles(records, root);

        let mut children: HashMap<Id, Vec<Id>, S> = HashMap::with_capacity_and_hasher(records.record_count() / 4 + 1, S::default());
        let mut any_deleted = false;
        let mut any_waiting = false;
        records.for_each_record(|id, rec| {
            if id != root {
                if rec.deleted_at().is_some() {
                    any_deleted = true;
                }
                let p = settled_parent_raw(records, purged, &self.moved, root, id, rec.parent());
                if p != root && !records.contains_record(&p) {
                    any_waiting = true;
                }
                children.entry(p).or_default().push(id);
            }
        });
        for list in children.values_mut() {
            sort_siblings(records, list);
        }

        if any_deleted {
            self.revived = revivals(records, &children, root);
        } else {
            self.revived.clear();
        }
        self.children = children;
        self.derive_reach_inner(root, records, any_deleted, any_waiting);
    }

    /// Rebuilds `live` lists and `hidden` reachability from `children` and `revived`.
    pub fn derive_reach<M: RecordMap<Id>>(&mut self, root: Id, records: &M) {
        self.derive_reach_inner(root, records, true, true);
    }

    /// Returns the live (non-standing-deleted) children of `parent` in `(rank, id)` order.
    #[inline]
    pub fn live_children(&self, parent: Id) -> &[Id] {
        if !self.live.is_empty() {
            if let Some(list) = self.live.get(&parent) {
                return list.as_slice();
            }
        }
        self.children.get(&parent).map(Vec::as_slice).unwrap_or(&[])
    }

    fn derive_reach_inner<M: RecordMap<Id>>(&mut self, root: Id, records: &M, check_deleted: bool, check_waiting: bool) {
        self.live.clear();
        if !check_deleted {
            if !check_waiting {
                // Acyclic, no standing deletions, and every settled parent is present (or root):
                // every non-root record is reachable from `root`, and `live` needs no overrides.
                self.hidden.clear();
                return;
            }
        } else {
            let children = &self.children;
            let revived = &self.revived;
            let live_map = &mut self.live;
            for (&parent, kids) in children {
                let is_live = |c: &Id| records.get_record(c).is_some_and(|r| r.deleted_at().is_none() || revived.contains(c));
                if kids.iter().any(|c| !is_live(c)) {
                    let live: Vec<Id> = kids.iter().copied().filter(is_live).collect();
                    live_map.insert(parent, live);
                }
            }
        }
        let mut seen: HashSet<Id, S> = HashSet::with_capacity_and_hasher(records.record_count() + 1, S::default());
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            if seen.insert(id) {
                stack.extend(self.live_children(id).iter().copied());
            }
        }
        self.hidden.clear();
        records.for_each_record(|id, _| {
            if id != root && !seen.contains(&id) {
                self.hidden.insert(id);
            }
        });
    }

    /// Re-derives `parent`'s sparse live-children override from `children`.
    pub fn relist<M: RecordMap<Id>>(&mut self, parent: Id, records: &M) {
        let Some(kids) = self.children.get(&parent) else {
            self.live.remove(&parent);
            return;
        };
        let is_live = |c: &Id| records.get_record(c).is_some_and(|r| r.deleted_at().is_none() || self.revived.contains(c));
        if kids.iter().any(|c| !is_live(c)) {
            let live: Vec<Id> = kids.iter().copied().filter(is_live).collect();
            self.live.insert(parent, live);
        } else {
            self.live.remove(&parent);
        }
    }
}

/// Standalone record type for [`MovableTree`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRecord<Id, V> {
    pub id: Id,
    pub parent: Id,
    pub moved_from: Id,
    pub rank: String,
    pub pos_at: Hlc,
    pub created_at: Hlc,
    pub deleted_at: Option<Hlc>,
    pub value: V,
}

impl<Id: Copy, V> TopologyNode<Id> for TreeRecord<Id, V> {
    #[inline]
    fn parent(&self) -> Id {
        self.parent
    }
    #[inline]
    fn moved_from(&self) -> Id {
        self.moved_from
    }
    #[inline]
    fn rank(&self) -> &str {
        &self.rank
    }
    #[inline]
    fn pos_at(&self) -> Hlc {
        self.pos_at
    }
    #[inline]
    fn created_at(&self) -> Hlc {
        self.created_at
    }
    #[inline]
    fn deleted_at(&self) -> Option<Hlc> {
        self.deleted_at
    }
}

/// Ready-to-use in-memory movable-tree CRDT with settled topology queries.
#[derive(Debug, Clone)]
pub struct MovableTree<Id, V, S = RandomState> {
    root: Id,
    records: HashMap<Id, TreeRecord<Id, V>, S>,
    purged: HashMap<Id, Hlc, S>,
    index: TopologyIndex<Id, S>,
}

impl<Id, V> MovableTree<Id, V, RandomState>
where
    Id: Copy + Eq + Ord + Hash,
{
    /// Creates an empty movable tree with sentinel `root` id using the default hasher.
    pub fn new(root: Id) -> Self {
        Self::with_hasher(root)
    }

    /// Builds a tree from an iterator of records and purged tombstones using the default hasher.
    pub fn from_parts(root: Id, records: impl IntoIterator<Item = TreeRecord<Id, V>>, purged: impl IntoIterator<Item = (Id, Hlc)>) -> Self {
        Self::from_parts_with_hasher(root, records, purged)
    }
}

impl<Id, V, S> MovableTree<Id, V, S>
where
    Id: Copy + Eq + Ord + Hash,
    S: BuildHasher + Default,
{
    /// Creates an empty movable tree with sentinel `root` id and a custom `BuildHasher`.
    pub fn with_hasher(root: Id) -> Self {
        let mut index = TopologyIndex::default();
        index.children.insert(root, Vec::new());
        Self { root, records: HashMap::default(), purged: HashMap::default(), index }
    }

    /// Builds a tree from an iterator of records and purged tombstones with a custom `BuildHasher`.
    pub fn from_parts_with_hasher(
        root: Id,
        records: impl IntoIterator<Item = TreeRecord<Id, V>>,
        purged: impl IntoIterator<Item = (Id, Hlc)>,
    ) -> Self {
        let mut tree = Self::with_hasher(root);
        for rec in records {
            if rec.id != root {
                tree.records.insert(rec.id, rec);
            }
        }
        for (id, at) in purged {
            if id != root && !tree.records.contains_key(&id) {
                let merged_at = tree.purged.get(&id).map_or(at, |prev| (*prev).max(at));
                tree.purged.insert(id, merged_at);
            }
        }
        tree.rebuild();
        tree
    }

    /// Recomputes the settled topology index from current records and purged tombstones.
    pub fn rebuild(&mut self) {
        self.index.rebuild(self.root, &self.records, &self.purged);
    }

    /// Returns the sentinel root id.
    #[inline]
    pub fn root(&self) -> Id {
        self.root
    }

    /// Inserts or replaces a record (ignoring `root`) and recomputes the topology.
    pub fn insert(&mut self, record: TreeRecord<Id, V>) {
        if record.id == self.root {
            return;
        }
        self.purged.remove(&record.id);
        self.records.insert(record.id, record);
        self.rebuild();
    }

    /// Permanently purges `id` at clock `at`, removing any record for `id`, and recomputes.
    pub fn purge(&mut self, id: Id, at: Hlc) {
        if id == self.root {
            return;
        }
        let merged_at = self.purged.get(&id).map_or(at, |prev| (*prev).max(at));
        self.purged.insert(id, merged_at);
        self.records.remove(&id);
        self.rebuild();
    }

    /// Returns `true` if `id` is reachable from `root`.
    #[inline]
    pub fn contains(&self, id: Id) -> bool {
        id == self.root || (!self.index.hidden.contains(&id) && self.records.contains_key(&id))
    }

    /// Returns the record for `id` if it is reachable from `root`.
    #[inline]
    pub fn get(&self, id: Id) -> Option<&TreeRecord<Id, V>> {
        if self.index.hidden.contains(&id) {
            return None;
        }
        self.records.get(&id)
    }

    /// Returns the raw record for `id`, whether reachable, waiting, or deleted.
    #[inline]
    pub fn record(&self, id: Id) -> Option<&TreeRecord<Id, V>> {
        self.records.get(&id)
    }

    /// Returns `true` if `id` is in the purged set.
    #[inline]
    pub fn is_purged(&self, id: Id) -> bool {
        self.purged.contains_key(&id)
    }

    /// Returns when `id` was purged, if known.
    #[inline]
    pub fn purged_at(&self, id: Id) -> Option<Hlc> {
        self.purged.get(&id).copied()
    }

    /// Returns the settled view parent of `id`, or `None` if `id` is missing or waiting.
    #[inline]
    pub fn parent(&self, id: Id) -> Option<Id> {
        view_parent(&self.records, &self.purged, &self.index.moved, self.root, id)
    }

    /// Returns the live reachable children of `id` in `(rank, id)` order.
    #[inline]
    pub fn children(&self, id: Id) -> &[Id] {
        if id != self.root && self.index.hidden.contains(&id) {
            return &[];
        }
        self.index.live_children(id)
    }

    /// Returns depth-first reachable descendants below `id`.
    pub fn descendants(&self, id: Id) -> Vec<Id> {
        let mut out = Vec::new();
        let mut stack: Vec<Id> = self.children(id).iter().rev().copied().collect();
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(self.children(n).iter().rev().copied());
        }
        out
    }

    /// Returns outermost standing deletions, newest deletion clock first.
    pub fn trashed(&self) -> Vec<Id> {
        trashed(&self.records, &self.purged, &self.index.moved, &self.index.hidden, &self.index.revived, self.root)
    }

    /// Returns the standing-deleted subtree at `id`, stopping at nested standing deletions.
    pub fn trashed_subtree(&self, id: Id) -> Vec<Id> {
        trashed_subtree(&self.records, &self.index.children, &self.index.revived, id)
    }

    /// Returns the number of reachable non-root nodes.
    #[inline]
    pub fn len(&self) -> usize {
        self.records.len().saturating_sub(self.index.hidden.len())
    }

    /// Returns `true` if there are no reachable non-root nodes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Iterates over all stored records (reachable or hidden).
    pub fn records(&self) -> impl Iterator<Item = &TreeRecord<Id, V>> {
        self.records.values()
    }

    /// Iterates over all purged `(id, hlc)` tombstones.
    pub fn purged(&self) -> impl Iterator<Item = (Id, Hlc)> + '_ {
        self.purged.iter().map(|(&id, &at)| (id, at))
    }

    /// Returns a reference to the underlying derived [`TopologyIndex`].
    #[inline]
    pub fn index(&self) -> &TopologyIndex<Id, S> {
        &self.index
    }
}
