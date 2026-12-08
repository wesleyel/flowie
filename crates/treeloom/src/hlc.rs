//! Hybrid logical clocks and compact per-field clock tables.
//!
//! A clock is `(wall, counter, actor)`, compared lexicographically, so any two writes
//! sort the same way on every device. A writer's clock never goes backwards: it tracks
//! wall milliseconds when they advance, increments `counter` when they do not (or move
//! backwards), and catches up with every clock it observes.

use std::borrow::Cow;
use std::fmt;
use std::hash::{Hash, Hasher};

/// Bitmask for the 48-bit millisecond wall-clock component of [`Hlc`].
pub const WALL_MASK: u64 = (1 << 48) - 1;

/// Outbox bit reserved for a record removed for good (tombstone).
pub const REMOVED: u16 = 1 << 15;

/// A hybrid logical clock value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hlc {
    /// Milliseconds since the Unix epoch (48 bits are serialized).
    pub wall: u64,
    /// Monotonic tie-breaker within the same wall millisecond.
    pub counter: u16,
    /// Writing replica identifier (`0` for clocks derived from legacy timestamps).
    pub actor: u64,
}

impl Hlc {
    /// Constructs a clock from a legacy millisecond timestamp with actor `0`.
    pub fn at_millis(millis: i64) -> Self {
        Self { wall: millis.max(0) as u64 & WALL_MASK, counter: 0, actor: 0 }
    }

    /// Encodes as 16 big-endian bytes: 6B `wall`, 2B `counter`, 8B `actor`.
    ///
    /// Lexicographic byte order matches [`Ord`] on [`Hlc`].
    pub fn to_bytes(self) -> [u8; 16] {
        let mut out = [0u8; 16];
        out[..6].copy_from_slice(&(self.wall & WALL_MASK).to_be_bytes()[2..]);
        out[6..8].copy_from_slice(&self.counter.to_be_bytes());
        out[8..].copy_from_slice(&self.actor.to_be_bytes());
        out
    }

    /// Decodes the 16-byte big-endian representation produced by [`Hlc::to_bytes`].
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let b: &[u8; 16] = b.try_into().ok()?;
        let mut wall = [0u8; 8];
        wall[2..].copy_from_slice(&b[..6]);
        Some(Self {
            wall: u64::from_be_bytes(wall),
            counter: u16::from_be_bytes([b[6], b[7]]),
            actor: u64::from_be_bytes(b[8..].try_into().ok()?),
        })
    }

    /// Encodes as fixed-width hex `wall12-counter4-actor16`.
    ///
    /// ASCII order matches [`Ord`] on [`Hlc`], and encoding `actor` as hex avoids
    /// precision loss in JavaScript numbers.
    pub fn to_wire(self) -> String {
        format!("{:012x}-{:04x}-{:016x}", self.wall & WALL_MASK, self.counter, self.actor)
    }

    /// Parses the fixed-width hex wire format `wall12-counter4-actor16`.
    pub fn from_wire(s: &str) -> Option<Self> {
        let mut parts = s.split('-');
        let (wall, counter, actor) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some()
            || wall.len() != 12
            || counter.len() != 4
            || actor.len() != 16
            || !wall.bytes().all(|b| b.is_ascii_hexdigit())
            || !counter.bytes().all(|b| b.is_ascii_hexdigit())
            || !actor.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Self {
            wall: u64::from_str_radix(wall, 16).ok()?,
            counter: u16::from_str_radix(counter, 16).ok()?,
            actor: u64::from_str_radix(actor, 16).ok()?,
        })
    }
}

impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:012x}-{:04x}-{:016x}", self.wall & WALL_MASK, self.counter, self.actor)
    }
}

impl serde::Serialize for Hlc {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for Hlc {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = <Cow<'de, str>>::deserialize(d)?;
        Self::from_wire(&s).ok_or_else(|| serde::de::Error::custom("expected a clock (wall12-counter4-actor16 in hex)"))
    }
}

/// Monotonic hybrid logical clock generator for a single actor/replica.
#[derive(Debug, Clone, Copy, Default)]
pub struct HlcClock {
    last: Hlc,
    actor: u64,
}

impl HlcClock {
    /// Creates a clock stamped with `actor`.
    pub fn new(actor: u64) -> Self {
        Self { last: Hlc { actor, ..Hlc::default() }, actor }
    }

    /// Returns the current actor identifier.
    pub fn actor(&self) -> u64 {
        self.actor
    }

    /// Updates the actor identifier for future ticks.
    pub fn set_actor(&mut self, actor: u64) {
        self.actor = actor;
        self.last.actor = actor;
    }

    /// Issues a new clock for a local write at wall time `millis`.
    ///
    /// The returned clock is strictly greater in `(wall, counter)` than every clock
    /// previously issued or observed via [`HlcClock::observe`].
    pub fn tick(&mut self, millis: i64) -> Hlc {
        let wall = millis.max(0) as u64 & WALL_MASK;
        self.last = if wall > self.last.wall {
            Hlc { wall, counter: 0, actor: self.actor }
        } else if self.last.counter == u16::MAX {
            Hlc { wall: (self.last.wall + 1) & WALL_MASK, counter: 0, actor: self.actor }
        } else {
            Hlc { wall: self.last.wall, counter: self.last.counter + 1, actor: self.actor }
        };
        self.last
    }

    /// Advances internal state to catch up with `seen` so subsequent ticks sort after it.
    pub fn observe(&mut self, seen: Hlc) {
        let wall = seen.wall & WALL_MASK;
        if (wall, seen.counter) > (self.last.wall, self.last.counter) {
            self.last.wall = wall;
            self.last.counter = seen.counter;
        }
    }
}

/// Compact per-field clock table for a record with `N` register slots.
///
/// Until any individual register is written with a clock different from `base`, all `N`
/// slots share `base` inline without heap allocation (`56` bytes total on 64-bit targets).
#[derive(Debug, Clone, Default)]
pub struct Clocks<const N: usize> {
    /// Creation clock of the record.
    pub created: Hlc,
    base: Hlc,
    regs: Option<Box<[Hlc; N]>>,
}

impl<const N: usize> PartialEq for Clocks<N> {
    fn eq(&self, other: &Self) -> bool {
        self.created == other.created && (0..N).all(|i| self.get_idx(i) == other.get_idx(i))
    }
}

impl<const N: usize> Eq for Clocks<N> {}

impl<const N: usize> Hash for Clocks<N> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.created.hash(state);
        for i in 0..N {
            self.get_idx(i).hash(state);
        }
    }
}

impl<const N: usize> Clocks<N> {
    /// Creates a table where creation and all registers share `created`.
    pub fn new(created: Hlc) -> Self {
        Self { created, base: created, regs: None }
    }

    /// Creates a table with distinct `created` and shared `base` clocks (e.g. from legacy timestamps).
    pub fn derived(created: Hlc, base: Hlc) -> Self {
        Self { created, base, regs: None }
    }

    /// Returns the creation clock.
    pub fn created(&self) -> Hlc {
        self.created
    }

    /// Returns the shared fallback clock used before per-register writes allocate storage.
    pub fn base(&self) -> Hlc {
        self.base
    }

    /// Sets the shared fallback clock.
    pub fn set_base(&mut self, base: Hlc) {
        self.base = base;
    }

    /// Returns `true` when all registers still share `base` with no heap allocation.
    pub fn is_compact(&self) -> bool {
        self.regs.is_none()
    }

    /// Returns the clock for register index `idx`.
    ///
    /// # Panics
    ///
    /// Panics if `idx >= N`.
    pub fn get_idx(&self, idx: usize) -> Hlc {
        assert!(idx < N, "clock register index {idx} out of bounds for Clocks<{N}>");
        self.regs.as_ref().map_or(self.base, |regs| regs[idx])
    }

    /// Sets the clock for register index `idx`, allocating per-register storage on first divergence.
    ///
    /// # Panics
    ///
    /// Panics if `idx >= N`.
    pub fn set_idx(&mut self, idx: usize, at: Hlc) {
        assert!(idx < N, "clock register index {idx} out of bounds for Clocks<{N}>");
        match &mut self.regs {
            Some(regs) => regs[idx] = at,
            None if at == self.base => {}
            None => {
                let mut regs = Box::new([self.base; N]);
                regs[idx] = at;
                self.regs = Some(regs);
            }
        }
    }

    /// Returns the maximum clock across `created` and all `N` register slots.
    pub fn max(&self) -> Hlc {
        match &self.regs {
            None if N == 0 => self.created,
            None => self.created.max(self.base),
            Some(regs) => regs.iter().copied().fold(self.created, Hlc::max),
        }
    }

    /// Maximum encoded byte length for [`Clocks::to_bytes`] and [`Clocks::encode_into`]: `16 + N * 17`.
    pub const MAX_ENCODED_LEN: usize = 16 + N * 17;

    /// Encodes into `buf` without heap allocation, returning the written prefix.
    ///
    /// Produces the exact same bytes as [`Clocks::to_bytes`].
    ///
    /// # Panics
    ///
    /// Panics if `N > 256` or `buf.len() < Self::MAX_ENCODED_LEN`.
    pub fn encode_into<'a>(&self, buf: &'a mut [u8]) -> &'a [u8] {
        assert!(N <= 256, "Clocks<{N}> exceeds 256-slot byte encoding");
        assert!(buf.len() >= Self::MAX_ENCODED_LEN, "buffer too small for Clocks<{N}>");
        buf[..16].copy_from_slice(&self.created.to_bytes());
        let mut len = 16;
        if let Some(regs) = &self.regs {
            for (idx, &at) in regs.iter().enumerate() {
                if at != self.created {
                    buf[len] = idx as u8;
                    buf[len + 1..len + 17].copy_from_slice(&at.to_bytes());
                    len += 17;
                }
            }
        } else if self.base != self.created {
            let base_bytes = self.base.to_bytes();
            for idx in 0..N {
                buf[len] = idx as u8;
                buf[len + 1..len + 17].copy_from_slice(&base_bytes);
                len += 17;
            }
        }
        &buf[..len]
    }

    /// Encodes as `created[16]` followed by `(idx_u8, hlc[16])` for each register differing from `created`.
    pub fn to_bytes(&self) -> Vec<u8> {
        assert!(N <= 256, "Clocks<{N}> exceeds 256-slot byte encoding");
        let mut out = self.created.to_bytes().to_vec();
        if let Some(regs) = &self.regs {
            for (idx, &at) in regs.iter().enumerate() {
                if at != self.created {
                    out.push(idx as u8);
                    out.extend_from_slice(&at.to_bytes());
                }
            }
        } else if self.base != self.created {
            let base_bytes = self.base.to_bytes();
            out.reserve(N * 17);
            for idx in 0..N {
                out.push(idx as u8);
                out.extend_from_slice(&base_bytes);
            }
        }
        out
    }

    /// Decodes the sparse binary representation produced by [`Clocks::to_bytes`].
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let mut clocks = Self::new(Hlc::from_bytes(b.get(..16)?)?);
        let mut rest = &b[16..];
        while !rest.is_empty() {
            let idx = *rest.first()? as usize;
            if idx >= N {
                return None;
            }
            clocks.set_idx(idx, Hlc::from_bytes(rest.get(1..17)?)?);
            rest = &rest[17..];
        }
        Some(clocks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hlc_order_matches_bytes_and_wire() {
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
        assert_eq!(Hlc::from_wire("+00000000006-0000-0000000000000002"), None);
    }

    #[test]
    fn hlc_wall_mask_and_clock_monotonicity() {
        let masked = Hlc::at_millis(-10);
        assert_eq!(masked, Hlc { wall: 0, counter: 0, actor: 0 });
        let high = Hlc::at_millis(i64::MAX);
        assert_eq!(high.wall, WALL_MASK);

        let mut clock = HlcClock::new(7);
        let first = clock.tick(1000);
        assert_eq!(first, Hlc { wall: 1000, counter: 0, actor: 7 });
        let second = clock.tick(400);
        assert!(second > first);
        assert_eq!(second.wall, 1000);
        clock.observe(Hlc { wall: 5000, counter: 3, actor: 1 });
        let third = clock.tick(1001);
        assert_eq!(third, Hlc { wall: 5000, counter: 4, actor: 7 });

        let mut rollover = HlcClock::new(1);
        rollover.observe(Hlc { wall: 10, counter: u16::MAX, actor: 2 });
        assert_eq!(rollover.tick(0), Hlc { wall: 11, counter: 0, actor: 1 });
    }

    #[test]
    fn clocks_compact_storage_and_sparse_bytes() {
        assert!(std::mem::size_of::<Clocks<9>>() <= 56);
        let created = Hlc { wall: 100, counter: 0, actor: 3 };
        let mut clocks = Clocks::<9>::new(created);
        clocks.set_idx(1, created);
        assert!(clocks.is_compact());

        let spelled_out = Clocks::<9> { created, base: created, regs: Some(Box::new([created; 9])) };
        assert_eq!(clocks, spelled_out);

        assert_eq!(clocks.to_bytes().len(), 16);
        let mut buf = [0u8; Clocks::<9>::MAX_ENCODED_LEN];
        assert_eq!(clocks.encode_into(&mut buf), clocks.to_bytes().as_slice());

        let derived = Clocks::<9>::derived(created, Hlc { wall: 150, counter: 2, actor: 1 });
        assert_eq!(derived.encode_into(&mut buf), derived.to_bytes().as_slice());
        assert_eq!(Clocks::<9>::from_bytes(derived.encode_into(&mut buf)), Some(derived));

        clocks.set_idx(1, Hlc { wall: 200, counter: 1, actor: 3 });
        clocks.set_idx(0, Hlc { wall: 300, counter: 0, actor: 4 });
        let saved = clocks.to_bytes();
        assert_eq!(clocks.encode_into(&mut buf), saved.as_slice());
        assert_eq!(saved.len(), 16 + 2 * 17);
        assert_eq!(Clocks::<9>::from_bytes(&saved), Some(clocks.clone()));
        assert_eq!(clocks.max(), Hlc { wall: 300, counter: 0, actor: 4 });
        assert_eq!(Clocks::<9>::from_bytes(&[]), None);
        assert_eq!(Clocks::<9>::from_bytes(&saved[..20]), None);
    }
}
