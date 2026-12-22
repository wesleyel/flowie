//! Match scripts/bench/journeys.py's median, nearest-rank tails and separate
//! first sample. Keep raw samples in event order to make outliers inspectable.
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::Instant};

pub(super) struct Trace {
    start: Instant,
    marks: Vec<(&'static str, Instant)>,
}

impl Trace {
    pub(super) fn start() -> Self {
        let marks = Vec::with_capacity(8);
        Self { start: Instant::now(), marks }
    }

    pub(super) fn mark(&mut self, phase: &'static str) {
        self.marks.push((phase, Instant::now()));
    }

    pub(super) fn finish(self, action: &'static str) -> Sample {
        let mut phases_ns = BTreeMap::new();
        let mut prev = self.start;
        for (label, end) in self.marks {
            assert!(phases_ns.insert(label, (end - prev).as_nanos() as u64).is_none());
            prev = end;
        }
        let total_ns = (prev - self.start).as_nanos() as u64;
        assert!(total_ns > 0 && total_ns == phases_ns.values().sum::<u64>());
        Sample { action, total_ns, phases_ns }
    }
}

#[derive(Serialize)]
pub(super) struct Sample {
    action: &'static str,
    total_ns: u64,
    phases_ns: BTreeMap<&'static str, u64>,
}

fn stats(first: u64, values: impl Iterator<Item = u64>) -> Value {
    let mut sorted = values.collect::<Vec<_>>();
    sorted.sort_unstable();
    let n = sorted.len();
    assert!(n > 0);
    let ms = |ns: u64| ns as f64 / 1e6;
    let p50 = (ms(sorted[(n - 1) / 2]) + ms(sorted[n / 2])) * 0.5;
    let rank = |q: usize| ms(sorted[(q * n).div_ceil(100) - 1]);
    json!({"first_ms":ms(first), "p50_ms":p50, "p95_ms":rank(95), "p99_ms":rank(99), "n":n})
}

pub(super) fn summary(rounds: &[Vec<Sample>], warmup: usize) -> Value {
    let mut report = json!({});
    let first = &rounds[0];
    for round in rounds.iter().skip(1) {
        assert_eq!(round.len(), first.len());
        for (sample, expected) in round.iter().zip(first) {
            assert_eq!(sample.action, expected.action);
            assert!(sample.phases_ns.keys().eq(expected.phases_ns.keys()));
        }
    }
    for sample in first {
        let key = sample.action;
        if report.get(key).is_some() {
            continue;
        }
        let samples = || rounds[1 + warmup..].iter().flatten().filter(move |s| s.action == key);
        report[key]["total"] = stats(sample.total_ns, samples().map(|s| s.total_ns));
        for (&phase, &duration) in &sample.phases_ns {
            report[key][phase] = stats(duration, samples().map(|s| s.phases_ns[phase]));
        }
    }
    report
}

#[test]
fn timing_summary_excludes_cold_and_warmup_rounds() {
    let rounds = [200, 300, 40, 10, 20, 30]
        .into_iter()
        .map(|n| vec![Sample { action: "fold", total_ns: n * 1_000_000, phases_ns: BTreeMap::from([("apply", n * 1_000_000)]) }])
        .collect::<Vec<_>>();
    let r = summary(&rounds, 1);
    assert_eq!(r["fold"]["total"], json!({"first_ms":200., "p50_ms":25., "p95_ms":40., "p99_ms":40., "n":4}));
    assert_eq!(r["fold"]["apply"], r["fold"]["total"]);
}
