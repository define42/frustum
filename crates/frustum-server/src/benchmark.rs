//! Opt-in timing for tools/benchmarks/benchmark-live-render.py. Keep all I/O
//! outside the measured interval and collect no player or world data.
use std::io::Write;
use tokio::time::Instant;

const MAX_TICKS: usize = 60 * 300;

pub struct TickTrace {
    epoch: Instant,
    times: Vec<(u64, u64)>,
}

impl TickTrace {
    pub fn new() -> Self {
        let enabled = std::env::var("FRUSTUM_BENCHMARK_TICKS").as_deref() == Ok("1");
        Self {
            epoch: Instant::now(),
            times: Vec::with_capacity(if enabled { MAX_TICKS } else { 0 }),
        }
    }

    pub fn record(&mut self, deadline: Instant) {
        if self.times.len() < self.times.capacity() {
            let completed = Instant::now();
            if self.times.is_empty() {
                self.epoch = deadline;
            }
            self.times.push((
                deadline.duration_since(self.epoch).as_micros() as u64,
                completed.duration_since(self.epoch).as_micros() as u64,
            ));
        }
    }
}

impl Drop for TickTrace {
    fn drop(&mut self) {
        if !self.times.is_empty() {
            let data = serde_json::to_string(&self.times).expect("integer tick timings");
            let _ = writeln!(std::io::stdout().lock(), "Tick trace us {data}");
        }
    }
}
