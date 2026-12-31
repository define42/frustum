//! Optional multiplayer diagnostics. A single query set is reused only after
//! its asynchronous readback finishes. Drawing never waits for a measurement.
use super::{performance_now, w};
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, Mutex},
};

// Sample at most about four frames per second. Avoid a multiple of the
// 125 ms solar tick, which would repeatedly select the same shadow phase.
const INTERVAL_MS: f64 = 241.;
// Sun, opaque capture, composition, overdraw layers and heatmap resolve.
const MAX_PASSES: usize = 5;
const QUERIES: u32 = 2 * MAX_PASSES as u32;
const BYTES: u64 = QUERIES as u64 * w::QUERY_SIZE as u64;

#[derive(Clone, Copy, Default)]
struct Metric {
    count: u32,
    sum: f64,
    peak: f64,
}

impl Metric {
    fn record(&mut self, ms: f64) {
        if (0.0..=60_000.).contains(&ms) {
            self.count += 1;
            self.sum += ms;
            self.peak = self.peak.max(ms);
        }
    }

    fn values(self) -> [f64; 3] {
        [self.count.into(), self.sum, self.peak]
    }
}

#[derive(Default)]
struct Timings {
    frame: Metric,
    shadow: Metric,
    opaque: Metric,
    composition: Metric,
}

#[derive(Clone, Copy, Default)]
pub(super) enum Pass {
    #[default]
    Other,
    Shadow,
    Opaque,
    Composition,
}

struct Queries {
    set: w::QuerySet,
    resolve: w::Buffer,
    readback: w::Buffer,
    pending: Cell<bool>,
    next: Cell<f64>,
    timings: Cell<Timings>,
}

impl Queries {
    fn new(device: &w::Device) -> Self {
        let buffer = |label, usage| {
            device.create_buffer(&w::BufferDescriptor {
                label: Some(label),
                size: BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            set: device.create_query_set(&w::QuerySetDescriptor {
                label: Some("Frame timestamps"),
                ty: w::QueryType::Timestamp,
                count: QUERIES,
            }),
            resolve: buffer(
                "Timestamp resolve",
                w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC,
            ),
            readback: buffer(
                "Timestamp readback",
                w::BufferUsages::MAP_READ | w::BufferUsages::COPY_DST,
            ),
            pending: Cell::new(false),
            next: Cell::new(0.),
            timings: Cell::default(),
        }
    }

    fn collect(&self, passes: &[Pass]) {
        let mapped = self.readback.slice(..).get_mapped_range();
        // WebGPU timestamps are nanoseconds. Subtract the integers before
        // converting so large absolute timestamps retain their precision.
        let time = |i: usize| u64::from_le_bytes(mapped.as_chunks::<8>().0[i]);
        // Discard the whole sample if the frame clock wrapped or reset.
        let Some(elapsed) = time(2 * passes.len() - 1).checked_sub(time(0)) else {
            return;
        };
        if elapsed > 60_000_000_000 {
            return;
        }
        let mut totals = self.timings.take();
        totals.frame.record(elapsed as f64 / 1e6);
        for (i, pass) in passes.iter().enumerate() {
            let metric = match pass {
                Pass::Shadow => &mut totals.shadow,
                Pass::Opaque => &mut totals.opaque,
                Pass::Composition => &mut totals.composition,
                Pass::Other => continue,
            };
            if let Some(duration) = time(2 * i + 1).checked_sub(time(2 * i)) {
                metric.record(duration as f64 / 1e6);
            }
        }
        self.timings.set(totals);
    }
}

// Create fresh accumulators for each reporting session. Callbacks outstanding
// on disconnect or tab hide can only write to the previous session.
#[derive(Default)]
pub(super) struct Reporting {
    // wgpu requires the existing queue completion callback to be Send.
    latency: Arc<Mutex<Metric>>,
    queries: Option<Rc<Queries>>,
}

impl Reporting {
    pub fn new(device: &w::Device) -> Self {
        Self {
            queries: device
                .features()
                .contains(w::Features::TIMESTAMP_QUERY)
                .then(|| Rc::new(Queries::new(device))),
            ..Self::default()
        }
    }

    pub fn submitted(&self) -> impl FnOnce() + Send + 'static {
        let latency = Arc::clone(&self.latency);
        let start = performance_now();
        move || latency.lock().unwrap().record(performance_now() - start)
    }

    pub fn take(&self) -> Vec<f64> {
        let latency = std::mem::take(&mut *self.latency.lock().unwrap());
        let t = self
            .queries
            .as_ref()
            .map(|q| q.timings.take())
            .unwrap_or_default();
        [latency, t.frame, t.shadow, t.opaque, t.composition]
            .into_iter()
            .flat_map(Metric::values)
            .collect()
    }

    pub fn sample(&self) -> Sample<'_> {
        let queries = self.queries.as_ref().filter(|q| {
            let now = performance_now();
            if q.pending.get() || now < q.next.get() {
                return false;
            }
            q.next.set(now + INTERVAL_MS);
            true
        });
        Sample {
            queries,
            ..Sample::default()
        }
    }
}

#[derive(Default)]
pub(super) struct Sample<'a> {
    queries: Option<&'a Rc<Queries>>,
    passes: [Pass; MAX_PASSES],
    count: usize,
}

impl<'a> Sample<'a> {
    pub fn pass(&mut self, kind: Pass) -> Option<w::RenderPassTimestampWrites<'a>> {
        let q = self.queries?;
        let first = 2 * self.count as u32;
        self.passes[self.count] = kind;
        self.count += 1;
        Some(w::RenderPassTimestampWrites {
            query_set: &q.set,
            beginning_of_pass_write_index: Some(first),
            end_of_pass_write_index: Some(first + 1),
        })
    }

    pub fn resolve(&self, encoder: &mut w::CommandEncoder) {
        if let Some(q) = self.queries {
            let count = 2 * self.count as u32;
            encoder.resolve_query_set(&q.set, 0..count, &q.resolve, 0);
            encoder.copy_buffer_to_buffer(
                &q.resolve,
                0,
                &q.readback,
                0,
                u64::from(count * w::QUERY_SIZE),
            );
        }
    }

    pub fn read(self) {
        let Some(q) = self.queries else { return };
        q.pending.set(true);
        let queries = Rc::clone(q);
        q.readback.map_async(w::MapMode::Read, .., move |result| {
            if result.is_ok() {
                queries.collect(&self.passes[..self.count]);
            }
            queries.readback.unmap();
            queries.pending.set(false);
        });
    }
}
