//! Hybrid logical clocks, and the clock each synced field of a node carries.
//!
//! A clock is (wall milliseconds, counter, actor), compared in that order, so any two writes
//! are ordered the same way on every device. A writer's clock never goes backwards: it
//! follows the wall clock when that moves ahead, counts up while it doesn't (or goes back),
//! and catches up with every clock it sees, so a write sorts after everything its writer had
//! seen. The actor is one per writing process, so two processes never stamp the same clock.

pub use treeloom::hlc::{Hlc, HlcClock, REMOVED};

/// A node's synced fields, each a last-writer-wins register with its own clock.
/// Collapsed state and the edit time aren't synced, so they have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reg {
    /// Parent and rank together, so a move is atomic.
    Position,
    Text,
    Note,
    Completed,
    Kind,
    Mirror,
    Image,
    Star,
    Deleted,
}

impl Reg {
    pub const ALL: [Reg; 9] =
        [Reg::Position, Reg::Text, Reg::Note, Reg::Completed, Reg::Kind, Reg::Mirror, Reg::Image, Reg::Star, Reg::Deleted];

    fn index(self) -> usize {
        self as usize
    }

    /// This register's bit in an outbox mask.
    pub fn bit(self) -> u16 {
        1 << self.index()
    }
}

/// Every register's bit: a record new to the outbox.
pub const ALL_REGS: u16 = (1 << Reg::ALL.len()) - 1;

/// When a node was created, and when each of its synced fields was last written.
///
/// Every node has one, so it is kept small: until a field is written on its own, all of them
/// share one clock (`base`: the creation, or the edit time of a node saved before Flowie kept
/// clocks), and only a node with a field written since holds a clock per field.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Clocks(treeloom::hlc::Clocks<9>);

impl std::ops::Deref for Clocks {
    type Target = treeloom::hlc::Clocks<9>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Clocks {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl Clocks {
    /// Every field written when the node was created.
    pub fn new(created: Hlc) -> Self {
        Self(treeloom::hlc::Clocks::new(created))
    }

    /// For a node saved before Flowie kept clocks: created at `created`, every field last
    /// written at `modified` (milliseconds), by actor 0.
    pub fn derived(created: i64, modified: i64) -> Self {
        Self(treeloom::hlc::Clocks::derived(Hlc::at_millis(created), Hlc::at_millis(modified)))
    }

    pub fn get(&self, reg: Reg) -> Hlc {
        self.0.get_idx(reg.index())
    }

    pub fn set(&mut self, reg: Reg, at: Hlc) {
        self.0.set_idx(reg.index(), at);
    }

    /// The latest clock of the node: when it was last written.
    pub fn max(&self) -> Hlc {
        self.0.max()
    }

    /// The saved form: `created`, then a (register, clock) pair for each field written after
    /// it. A field nobody touched since creation costs nothing.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.0.to_bytes()
    }

    /// Reads [`Clocks::to_bytes`]; `None` for anything else (an empty blob included).
    pub fn from_bytes(b: &[u8]) -> Option<Clocks> {
        treeloom::hlc::Clocks::from_bytes(b).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_order_by_wall_then_counter_then_actor_in_every_form() {
        let a = Hlc { wall: 5, counter: 9, actor: u64::MAX };
        let b = Hlc { wall: 6, counter: 0, actor: 1 };
        let c = Hlc { wall: 6, counter: 0, actor: 2 };
        assert!(a < b && b < c);
        assert!(a.to_bytes() < b.to_bytes() && b.to_bytes() < c.to_bytes());
        assert!(a.to_wire() < b.to_wire() && b.to_wire() < c.to_wire());
        for h in [a, b, c] {
            assert_eq!(Hlc::from_bytes(&h.to_bytes()), Some(h));
            assert_eq!(Hlc::from_wire(&h.to_wire()), Some(h));
        }
        assert_eq!(c.to_wire(), "000000000006-0000-0000000000000002");
        assert_eq!(Hlc::from_wire("6-0-2"), None);
    }

    #[test]
    fn a_clock_never_goes_back_and_passes_what_it_sees() {
        let mut clock = HlcClock::new(7);
        let first = clock.tick(1000);
        assert_eq!(first, Hlc { wall: 1000, counter: 0, actor: 7 });
        // The wall clock went back: count up instead.
        let second = clock.tick(400);
        assert!(second > first);
        assert_eq!(second.wall, 1000);
        // A clock seen from a device ahead pulls this one along.
        clock.observe(Hlc { wall: 5000, counter: 3, actor: 1 });
        let third = clock.tick(1001);
        assert_eq!(third, Hlc { wall: 5000, counter: 4, actor: 7 });
        // The counter running out moves the wall on.
        let mut clock = HlcClock::new(1);
        clock.observe(Hlc { wall: 10, counter: u16::MAX, actor: 2 });
        assert_eq!(clock.tick(0), Hlc { wall: 11, counter: 0, actor: 1 });
    }

    #[test]
    fn clocks_hold_one_clock_until_a_field_is_written_on_its_own() {
        // Every node has clocks (#18): 56 bytes, not ten clocks inline.
        assert!(std::mem::size_of::<Clocks>() <= 56, "{}", std::mem::size_of::<Clocks>());
        let created = Hlc { wall: 100, counter: 0, actor: 1 };
        let mut clocks = Clocks::new(created);
        clocks.set(Reg::Text, created);
        assert!(clocks.is_compact());
        let mut spelled_out = Clocks::new(created);
        spelled_out.set(Reg::Text, Hlc { wall: 999, ..created });
        spelled_out.set(Reg::Text, created);
        assert!(!spelled_out.is_compact());
        assert_eq!(clocks, spelled_out, "equal by what they say, not how they keep it");

        let later = Hlc { wall: 200, ..created };
        clocks.set(Reg::Note, later);
        assert_eq!((clocks.get(Reg::Note), clocks.get(Reg::Text), clocks.max()), (later, created, later));
        let derived = Clocks::derived(100, 300);
        assert_eq!((derived.created.wall, derived.get(Reg::Position).wall, derived.max().wall), (100, 300, 300));
    }

    #[test]
    fn clocks_save_only_the_fields_written_after_creation() {
        let created = Hlc { wall: 100, counter: 0, actor: 3 };
        let mut clocks = Clocks::new(created);
        assert_eq!(clocks.to_bytes().len(), 16);
        clocks.set(Reg::Text, Hlc { wall: 200, counter: 1, actor: 3 });
        clocks.set(Reg::Position, Hlc { wall: 300, counter: 0, actor: 4 });
        let saved = clocks.to_bytes();
        assert_eq!(saved.len(), 16 + 2 * 17);
        assert_eq!(Clocks::from_bytes(&saved), Some(clocks.clone()));
        assert_eq!(clocks.max(), Hlc { wall: 300, counter: 0, actor: 4 });
        assert_eq!(Clocks::from_bytes(&[]), None);
        assert_eq!(Clocks::from_bytes(&saved[..20]), None);
    }
}
