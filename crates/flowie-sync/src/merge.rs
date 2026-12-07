//! Merging two versions of a record.
//!
//! Each field keeps the write with the later clock. The merge is commutative, associative and
//! idempotent, so however records arrive (in any order, more than once) every device ends
//! with the same one.

use treeloom::merge::{later, merge_extra, merge_reg_map};

use crate::wire::{NodeRecord, PrefsRecord};

/// Merge two versions of the preferences: each key takes its later write.
pub fn merge_prefs(a: &PrefsRecord, b: &PrefsRecord) -> PrefsRecord {
    PrefsRecord { values: merge_reg_map(&a.values, &b.values) }
}

/// Two versions of one record merged, field by field.
pub fn merge(a: &NodeRecord, b: &NodeRecord) -> NodeRecord {
    debug_assert_eq!(a.id, b.id);
    NodeRecord {
        id: a.id,
        created: match (a.created, b.created) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        },
        position: later(&a.position, &b.position),
        text: later(&a.text, &b.text),
        note: later(&a.note, &b.note),
        completed: later(&a.completed, &b.completed),
        kind: later(&a.kind, &b.kind),
        mirror: later(&a.mirror, &b.mirror),
        image: later(&a.image, &b.image),
        star: later(&a.star, &b.star),
        deleted: later(&a.deleted, &b.deleted),
        removed: a.removed.max(b.removed),
        extra: merge_extra(&a.extra, &b.extra),
    }
}
