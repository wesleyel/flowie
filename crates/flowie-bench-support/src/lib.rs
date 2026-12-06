//! Shared allocator, reporting, and deterministic text helpers for Flowie benchmarks.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static LIVE: AtomicUsize = AtomicUsize::new(0);

/// Global allocator wrapper that tracks currently live heap bytes.
pub struct CountingAllocator;

impl CountingAllocator {
    pub const fn new() -> Self {
        Self
    }
}

impl Default for CountingAllocator {
    fn default() -> Self {
        Self::new()
    }
}

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            LIVE.fetch_add(new_size, Ordering::Relaxed);
            LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        }
        p
    }
}

pub fn live_bytes() -> usize {
    LIVE.load(Ordering::Relaxed)
}

pub fn format_mb(bytes: usize) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

/// Deterministic xorshift64 generator for synthetic outline text.
pub struct Words(u64);

impl Words {
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn pick(&mut self, vocab: &[&str], count: usize, sep: &str) -> String {
        (0..count).map(|_| vocab[(self.next_u64() % vocab.len() as u64) as usize]).collect::<Vec<_>>().join(sep)
    }
}

/// Simple Markdown-table step timer that pairs each measurement with live heap size.
#[derive(Default)]
pub struct Report(Vec<(String, Duration, String)>);

impl Report {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn step<T>(&mut self, name: &str, f: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let out = f();
        self.0.push((name.to_string(), start.elapsed(), format_mb(live_bytes())));
        out
    }

    pub fn note(&mut self, name: &str, value: String) {
        self.0.push((name.to_string(), Duration::ZERO, value));
    }

    pub fn print(&self) {
        println!("| step | time | live heap / value |\n|---|---:|---:|");
        for (name, time, value) in &self.0 {
            let time = if time.is_zero() { String::new() } else { format!("{:.1} ms", time.as_secs_f64() * 1e3) };
            println!("| {name} | {time} | {value} |");
        }
    }
}
