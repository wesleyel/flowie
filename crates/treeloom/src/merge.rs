//! Field-level last-writer-wins (LWW) registers and deterministic merge primitives.
//!
//! Each register carries an [`Hlc`]. Merging keeps the write with the higher clock, using
//! canonical JSON text as a deterministic tie-breaker if two corrupted/legacy writes share
//! an identical clock. This guarantees commutativity, associativity, and idempotence.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::hlc::Hlc;

/// A synced register: a value and the clock of its last write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reg<T> {
    /// Stored register value.
    pub v: T,
    /// Hybrid logical clock of the last write.
    pub at: Hlc,
}

impl<T> Reg<T> {
    /// Creates a register stamped at `at`.
    pub fn new(v: T, at: Hlc) -> Self {
        Self { v, at }
    }
}

/// Atomic position register value: `(parent, rank, from)`.
///
/// Keeping `from` in the same register lets concurrent cycle-breaking undo a move back to
/// the parent it left without losing atomicity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position<Id> {
    pub parent: Id,
    pub rank: String,
    pub from: Id,
}

#[inline]
fn json_str<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

/// Deterministic LWW merge of two registers.
///
/// Selects the write with the higher `at`; if `a.at == b.at`, breaks ties by serialized
/// JSON string so merges remain commutative, associative, and idempotent.
pub fn merge_reg<T: Clone + Serialize>(a: &Reg<T>, b: &Reg<T>) -> Reg<T> {
    if a.at.cmp(&b.at).then_with(|| json_str(&a.v).cmp(&json_str(&b.v))).is_ge() {
        a.clone()
    } else {
        b.clone()
    }
}

/// Merges two optional registers via [`merge_reg`].
pub fn later<T: Clone + Serialize>(a: &Option<Reg<T>>, b: &Option<Reg<T>>) -> Option<Reg<T>> {
    match (a, b) {
        (Some(x), Some(y)) => Some(merge_reg(x, y)),
        (x, y) => x.clone().or_else(|| y.clone()),
    }
}

/// Merges two key-value register maps entry-by-entry via [`merge_reg`].
pub fn merge_reg_map<V: Clone + Serialize>(a: &BTreeMap<String, Reg<V>>, b: &BTreeMap<String, Reg<V>>) -> BTreeMap<String, Reg<V>> {
    let mut out = a.clone();
    for (key, theirs) in b {
        let merged = match out.get(key) {
            Some(mine) => merge_reg(mine, theirs),
            None => theirs.clone(),
        };
        out.insert(key.clone(), merged);
    }
    out
}

/// Merges unknown forward-compatible JSON fields (`extra`), keeping the larger JSON text
/// where keys collide.
pub fn merge_extra(a: &Map<String, Value>, b: &Map<String, Value>) -> Map<String, Value> {
    let mut extra = Map::new();
    for (key, value) in a.iter().chain(b.iter()) {
        let keep = extra.get(key).is_none_or(|kept| json_str(kept) < json_str(value));
        if keep {
            extra.insert(key.clone(), value.clone());
        }
    }
    extra
}

/// Three-way conflict detection for a register.
///
/// Returns `Some(losing_value)` when both `local` and `remote` wrote different values
/// strictly after `base` (or when `base` is `None` and both sides wrote different values).
/// Uses the exact complement of [`merge_reg`]'s deterministic JSON tie-break when
/// `local.at == remote.at`.
pub fn lost_reg<T: Clone + PartialEq + Serialize>(base: Option<&Reg<T>>, local: Option<&Reg<T>>, remote: Option<&Reg<T>>) -> Option<T> {
    let (local, remote) = (local?, remote?);
    let since = base.map(|b| b.at);
    let both = since.is_none_or(|at| local.at > at && remote.at > at) && local.v != remote.v;
    both.then(|| {
        if local.at.cmp(&remote.at).then_with(|| json_str(&local.v).cmp(&json_str(&remote.v))).is_lt() {
            local.v.clone()
        } else {
            remote.v.clone()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hlc(wall: u64, counter: u16, actor: u64) -> Hlc {
        Hlc { wall, counter, actor }
    }

    #[test]
    fn lost_reg_complements_merge_reg_even_on_equal_clocks() {
        let t = hlc(10, 0, 1);
        let a = Reg::new("alpha".to_string(), t);
        let b = Reg::new("beta".to_string(), t);
        let merged = merge_reg(&a, &b);
        assert_eq!(merged.v, "beta");
        assert_eq!(lost_reg(None, Some(&a), Some(&b)), Some("alpha".to_string()));
        assert_eq!(lost_reg(None, Some(&b), Some(&a)), Some("alpha".to_string()));

        let base = Reg::new("orig".to_string(), hlc(5, 0, 1));
        assert_eq!(lost_reg(Some(&base), Some(&a), Some(&b)), Some("alpha".to_string()));

        let old = Reg::new("stale".to_string(), hlc(5, 0, 1));
        assert_eq!(lost_reg(Some(&base), Some(&old), Some(&b)), None);
        assert_eq!(lost_reg(Some(&base), Some(&a), Some(&a)), None);
    }
}
