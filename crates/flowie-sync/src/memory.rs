//! A backend in memory, with the semantics every real one follows:
//! conditional saves that answer a stale version with the stored record, and an ordered change
//! feed to pull from. Tests drive engines against it; it stores envelopes without reading them.

use crate::wire::Envelope;

pub type MemoryServer = treeloom::memory::MemoryServer<Envelope>;
