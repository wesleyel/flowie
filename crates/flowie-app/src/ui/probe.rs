//! Frame and animation counters behind the screenshot tool's `shot.idle`
//! (cargo feature `screenshots`). Painting code reports here; `dev::shots` reads.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

static FRAMES: AtomicU64 = AtomicU64::new(0);
static CALL_FRAME: AtomicU64 = AtomicU64::new(0);
static ANIMATED_AT: AtomicU64 = AtomicU64::new(0);
const QUIET_MS: u64 = 100;

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn drew() {
    FRAMES.fetch_add(1, Ordering::Relaxed);
}

pub fn animating() {
    ANIMATED_AT.store(now_ms(), Ordering::Relaxed);
}

pub fn called() {
    CALL_FRAME.store(FRAMES.load(Ordering::Relaxed), Ordering::Relaxed);
}

pub fn idle() -> bool {
    FRAMES.load(Ordering::Relaxed) > CALL_FRAME.load(Ordering::Relaxed)
        && now_ms().saturating_sub(ANIMATED_AT.load(Ordering::Relaxed)) >= QUIET_MS
}
