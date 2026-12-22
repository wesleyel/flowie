//! An ordinary page is an ordered subset of the physical navigation tree.
//! Keep its reverse index in navigation slots. A fully expanded Home needs
//! only the navigation map itself. Mirrors can add virtual IDs and therefore
//! use an independent index, as do very sparse search results.
use flowie_core::{NodeId, NodeIdMap};
use std::{ops::Range, rc::Rc};

#[derive(Default, Clone)]
pub(crate) struct Positions(pub(crate) Rc<NodeIdMap<usize>>);

fn key(id: &str) -> Option<NodeId> {
    // Field keys use the canonical spelling, even though import accepts
    // several additional UUID formats.
    if id.len() != 32 || id.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    id.parse().ok()
}

impl Positions {
    pub(crate) fn get(&self, id: &str) -> Option<&usize> {
        self.0.get(&key(id)?)
    }

    pub(crate) fn reset(&mut self, size: usize) -> &mut NodeIdMap<usize> {
        if Rc::get_mut(&mut self.0).is_none() {
            self.0 = Rc::default();
        }
        let map = Rc::get_mut(&mut self.0).unwrap();
        map.clear();
        map.reserve(size);
        map
    }
}

impl std::ops::Index<&str> for Positions {
    type Output = usize;

    fn index(&self, id: &str) -> &Self::Output {
        self.get(id).expect("indexed outline item")
    }
}

#[derive(Default)]
pub(super) struct PagePositions {
    navigation: Option<Positions>,
    scope: Range<usize>,
    slots: Vec<usize>,
    local: NodeIdMap<usize>,
    pub(super) count: usize,
}

impl PagePositions {
    pub(super) fn clear(&mut self) {
        self.count = 0;
        self.navigation = None;
        self.slots.clear();
        self.local.clear();
    }

    pub(super) fn share(&mut self, navigation: &Positions, scope: Range<usize>) {
        self.navigation = Some(navigation.clone());
        self.scope = scope;
        self.local = NodeIdMap::default();
        if self.slots.capacity() > self.scope.len().saturating_mul(4).max(2048) {
            self.slots = Vec::new();
        }
    }

    pub(super) fn independent(&mut self, size: usize) {
        if self.local.capacity() > size.saturating_mul(4).max(2048) {
            self.local = NodeIdMap::default();
        }
        self.local.reserve(size);
        self.slots = Vec::new();
    }

    pub(super) fn insert(&mut self, id: NodeId) {
        self.local.insert(id, self.count);
        self.count += 1;
    }

    pub(super) fn push(&mut self, slot: usize) {
        debug_assert!(self.scope.contains(&slot));
        if self.slots.is_empty() && slot != self.count {
            // An earlier gap is impossible here. Only the prefix before
            // the first hidden row has the same page and document index.
            self.slots.reserve(self.scope.len());
            self.slots.extend(0..self.count);
            self.slots.resize(self.scope.len(), usize::MAX);
        }
        if !self.slots.is_empty() {
            self.slots[slot - self.scope.start] = self.count;
        }
        self.count += 1;
    }

    pub(super) fn get(&self, id: &str) -> Option<&usize> {
        let Some(physical) = &self.navigation else { return self.local.get(&key(id)?) };
        let slot = physical.get(id)?;
        if self.slots.is_empty() {
            return (*slot < self.count).then_some(slot);
        }
        self.slots.get(slot.checked_sub(self.scope.start)?).filter(|&&i| i != usize::MAX)
    }
}
