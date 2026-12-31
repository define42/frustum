//! Ephemeral diagnostics. Reports belong to a WebSocket guest and are never
//! part of the world, checkpoints or the public player snapshot.
use frustum_world::live::Performance;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const INTERVAL_MS: u32 = 2000;
const RETENTION: Duration = Duration::from_secs(30);
const MAX_TRIANGLES: u64 = 1_000_000_000_000;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Backend {
    WebGPU,
    WebGL2,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum Camera {
    FirstPerson,
    Chase,
    Explorer,
    Map,
}

fn duration(ms: f64) -> bool {
    (0.0..=60_000.0).contains(&ms)
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
enum GpuTimer {
    TimestampQuery,
    DisjointTimerQuery,
    Unavailable,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Queue {
    skipped: u32,
    blocked_ms: f64,
    completions: u32,
    mean_ms: f64,
    peak_ms: f64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GpuTiming {
    samples: u32,
    mean_ms: f64,
    peak_ms: f64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Gpu {
    timer: GpuTimer,
    #[serde(skip_serializing_if = "Option::is_none")]
    queue: Option<Queue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frame: Option<GpuTiming>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shadow: Option<GpuTiming>,
    #[serde(skip_serializing_if = "Option::is_none")]
    opaque: Option<GpuTiming>,
    #[serde(skip_serializing_if = "Option::is_none")]
    composition: Option<GpuTiming>,
}

impl Gpu {
    fn valid(&self, backend: Backend, window_ms: u32) -> bool {
        // A callback or timestamp readback can belong to a frame submitted
        // in a previous window, even when this window has no draws.
        let passes = [&self.shadow, &self.opaque, &self.composition];
        let supported = match (backend, &self.queue) {
            (Backend::WebGPU, Some(q)) => {
                !matches!(self.timer, GpuTimer::DisjointTimerQuery)
                    && q.skipped <= 60_000
                    && (0.0..=f64::from(window_ms)).contains(&q.blocked_ms)
                    && q.completions <= 60_000
                    && duration(q.peak_ms)
                    && (0.0..=q.peak_ms).contains(&q.mean_ms)
                    && (q.completions > 0 || q.peak_ms == 0.)
            }
            (Backend::WebGL2, None) => {
                !matches!(self.timer, GpuTimer::TimestampQuery)
                    && passes.iter().all(|p| p.is_none())
            }
            _ => false,
        };
        let frames = self.frame.as_ref().map_or(0, |f| f.samples);
        supported
            && passes
                .into_iter()
                .flatten()
                .all(|pass| pass.samples <= frames)
            && self
                .frame
                .iter()
                .chain(passes.into_iter().flatten())
                .all(|t| {
                    !matches!(self.timer, GpuTimer::Unavailable)
                        && (1..=60_000).contains(&t.samples)
                        && duration(t.peak_ms)
                        && (0.0..=t.peak_ms).contains(&t.mean_ms)
                })
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StageMeans {
    movement_ms: f64,
    chunks_ms: f64,
    uploads_ms: f64,
    landscape_ms: f64,
    shadows_ms: f64,
    render_ms: f64,
    other_ms: f64,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SlowFrame {
    frame: u32,
    camera: Camera,
    resolution: [u16; 2],
    submitted: bool,
    interval_ms: Option<f64>,
    frame_ms: f64,
    cpu_ms: f64,
    movement_ms: f64,
    chunks_ms: f64,
    uploads_ms: f64,
    landscape_ms: f64,
    shadows_ms: f64,
    render_ms: f64,
    other_ms: f64,
    worker_ms: f64,
    camera_triangles: u64,
    shadow_triangles: u64,
    diagnostic_triangles: u64,
    cached_triangles: u64,
    staged: u16,
    reused: u16,
    loaded: u16,
    repacked: u16,
    shifted: bool,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Diagnostics {
    frames: u32,
    slow_updates: u32,
    over16: u32,
    over33: u32,
    worst_ms: f64,
    mean_ms: StageMeans,
    slow_frames: Vec<SlowFrame>,
}

impl Diagnostics {
    fn valid(&self) -> bool {
        let means = &self.mean_ms;
        self.frames <= 60_000
            && self.slow_updates <= 60_000
            && self.over16 <= self.frames + self.slow_updates
            && self.slow_updates <= self.over16
            && self.over33 <= self.over16
            && self.slow_frames.len() <= self.over16.min(3) as usize
            && [
                self.worst_ms,
                means.movement_ms,
                means.chunks_ms,
                means.uploads_ms,
                means.landscape_ms,
                means.shadows_ms,
                means.render_ms,
                means.other_ms,
            ]
            .into_iter()
            .all(duration)
            && self.slow_frames.iter().all(|sample| sample.valid(self))
    }
}

impl SlowFrame {
    fn valid(&self, report: &Diagnostics) -> bool {
        self.frame <= report.frames
            && (!self.submitted || self.frame > 0)
            && self.resolution.into_iter().all(|n| n > 0)
            && self.interval_ms.is_none_or(duration)
            && self.frame_ms > 16.7
            && self.frame_ms <= report.worst_ms
            && self.cpu_ms <= self.frame_ms
            && [
                self.cpu_ms,
                self.movement_ms,
                self.chunks_ms,
                self.uploads_ms,
                self.landscape_ms,
                self.shadows_ms,
                self.render_ms,
                self.other_ms,
                self.worker_ms,
            ]
            .into_iter()
            .all(duration)
            && [
                self.camera_triangles,
                self.shadow_triangles,
                self.diagnostic_triangles,
                self.cached_triangles,
            ]
            .into_iter()
            .all(|n| n <= MAX_TRIANGLES && (self.submitted || n == 0))
            && [self.staged, self.reused, self.loaded, self.repacked]
                .into_iter()
                .all(|n| n <= 225)
    }
}

// Accept only bounded measurements, never arbitrary browser metadata.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stats {
    #[serde(skip_serializing_if = "Option::is_none")]
    client_version: Option<String>,
    backend: Backend,
    camera: Camera,
    active: bool,
    touch: bool,
    viewport: [u16; 2],
    resolution: [u16; 2],
    pixel_ratio: f64,
    samples: u8,
    window_ms: u32,
    frames: u32,
    fps: f64,
    callback_hz: f64,
    peak_callback_gap_ms: f64,
    peak_ms: f64,
    cpu_ms: f64,
    peak_cpu_ms: f64,
    triangles_per_second: u64,
    peak_triangles: u64,
    camera_triangles: u64,
    shadow_triangles: u64,
    diagnostic_triangles: u64,
    cached_triangles: u64,
    diagnostic_frames: u32,
    scene_builds: u32,
    peak_scene_ms: f64,
    bricks: u32,
    chunks: u16,
    instances: u32,
    snapshots: u32,
    peak_snapshot_gap_ms: f64,
    rtt_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostics: Option<Diagnostics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gpu: Option<Gpu>,
}

impl Stats {
    fn valid(&self) -> bool {
        self.client_version
            .as_deref()
            .is_none_or(crate::valid_version)
            && self
                .viewport
                .into_iter()
                .chain(self.resolution)
                .all(|n| n > 0)
            && (0.01..=16.).contains(&self.pixel_ratio)
            && matches!(self.samples, 1 | 4)
            && (1000..=60_000).contains(&self.window_ms)
            && self.frames <= 60_000
            && (0.0..=1000.).contains(&self.callback_hz)
            && (0.0..=self.callback_hz).contains(&self.fps)
            && [
                self.peak_callback_gap_ms,
                self.peak_ms,
                self.cpu_ms,
                self.peak_cpu_ms,
                self.peak_scene_ms,
                self.peak_snapshot_gap_ms,
            ]
            .into_iter()
            .all(duration)
            && self.rtt_ms.is_none_or(duration)
            && self.diagnostic_frames <= self.frames
            && (self.diagnostic_frames == 0) == (self.diagnostic_triangles == 0)
            && [
                self.peak_triangles,
                self.triangles_per_second,
                self.camera_triangles,
                self.shadow_triangles,
                self.diagnostic_triangles,
                self.cached_triangles,
            ]
            .into_iter()
            .all(|n| n <= MAX_TRIANGLES && (self.frames > 0 || n == 0))
            && self.scene_builds <= 60_000
            && (1..=225).contains(&self.chunks)
            && self.bricks <= 22_500_000
            && self.instances <= 22_500_000
            && self.snapshots <= 10_000
            && self.diagnostics.as_ref().is_none_or(Diagnostics::valid)
            && self
                .gpu
                .as_ref()
                .is_none_or(|gpu| gpu.valid(self.backend, self.window_ms))
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Sample {
    tick: u64,
    revision: u64,
    position: [f64; 3],
    stats: Stats,
}

#[derive(Default)]
pub struct History(VecDeque<(Instant, Sample)>);

impl History {
    pub fn record(
        &mut self,
        now: Instant,
        tick: u64,
        revision: u64,
        position: [f64; 3],
        stats: Stats,
    ) -> Result<(), String> {
        // Allow some network jitter around the advertised two-second interval.
        if self
            .0
            .back()
            .is_some_and(|(t, _)| now.duration_since(*t) < Duration::from_secs(1))
        {
            return Err("Performance reports too frequent".into());
        }
        if !stats.valid() {
            return Err("Invalid performance report".into());
        }
        if self.0.len() == usize::from(Performance::MAX_SAMPLES) {
            self.0.pop_front();
        }
        self.0.push_back((
            now,
            Sample {
                tick,
                revision,
                position,
                stats,
            },
        ));
        Ok(())
    }

    pub fn expire(&mut self, now: Instant) {
        while self
            .0
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) >= RETENTION)
        {
            self.0.pop_front();
        }
    }

    pub fn recent(&self, player_id: u32, limit: u8, now: Instant) -> PlayerReports {
        let samples = self
            .0
            .iter()
            .rev()
            .take_while(|(t, _)| now.duration_since(*t) < RETENTION)
            .take(usize::from(limit))
            .map(|(t, sample)| Recent {
                age_ms: now.duration_since(*t).as_millis() as u64,
                sample: sample.clone(),
            })
            .collect();
        PlayerReports { player_id, samples }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Recent {
    age_ms: u64,
    #[serde(flatten)]
    sample: Sample,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerReports {
    player_id: u32,
    samples: Vec<Recent>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub tick: u64,
    pub revision: u64,
    pub server_tick_hz: Option<f64>,
    pub players: Vec<PlayerReports>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Command;
    use serde_json::json;

    fn stats() -> Stats {
        serde_json::from_value(json!({
            "clientVersion":"1700000000000-0123456789abcdef",
            "backend":"webgl2", "camera":"firstPerson", "active":false, "touch":true,
            "viewport":[1024,768], "resolution":[1536,1152], "pixelRatio":2, "samples":1,
            "windowMs":2000, "frames":0, "fps":0, "peakMs":0, "cpuMs":0, "peakCpuMs":0,
            "callbackHz":60, "peakCallbackGapMs":18,
            "trianglesPerSecond":0, "peakTriangles":0, "shadowTriangles":0, "sceneBuilds":0,
            "cameraTriangles":0, "diagnosticTriangles":0, "cachedTriangles":0, "diagnosticFrames":0,
            "peakSceneMs":0, "bricks":50000, "chunks":25, "instances":22000,
            "snapshots":39, "peakSnapshotGapMs":70, "rttMs":null
        }))
        .unwrap()
    }

    fn detailed_report() -> serde_json::Value {
        let means = json!({
            "movementMs":1.0, "chunksMs":2.0, "uploadsMs":3.0, "landscapeMs":4.0,
            "shadowsMs":1.0, "renderMs":6.0, "otherMs":1.0
        });
        let mut sample = json!({
            "frame":3, "camera":"firstPerson", "resolution":[1536,1152], "submitted":true,
            "intervalMs":40.0, "frameMs":40.0, "cpuMs":18.0, "workerMs":22.0,
            "shadowTriangles":42000, "staged":1, "reused":3, "loaded":1,
            "cameraTriangles":2191, "diagnosticTriangles":225709, "cachedTriangles":223518,
            "repacked":1, "shifted":true
        });
        sample
            .as_object_mut()
            .unwrap()
            .extend(means.as_object().unwrap().clone());
        let mut second = sample.clone();
        second["frame"] = json!(1);
        second["camera"] = json!("chase");
        second["frameMs"] = json!(25.0);
        second["intervalMs"] = json!(25.0);
        let mut update = sample.clone();
        update["frame"] = json!(0);
        update["submitted"] = json!(false);
        update["intervalMs"] = json!(null);
        update["frameMs"] = json!(18.0);
        update["shadowTriangles"] = json!(0);
        update["cameraTriangles"] = json!(0);
        update["diagnosticTriangles"] = json!(0);
        update["cachedTriangles"] = json!(0);
        let mut report = json!({"type":"performance","seq":u32::MAX,"stats":stats()});
        report["stats"]["frames"] = json!(3);
        report["stats"]["fps"] = json!(1.5);
        report["stats"]["cameraTriangles"] = json!(6573);
        report["stats"]["shadowTriangles"] = json!(84000);
        report["stats"]["peakTriangles"] = json!(44191);
        report["stats"]["trianglesPerSecond"] = json!(45287);
        report["stats"]["diagnosticFrames"] = json!(2);
        report["stats"]["diagnosticTriangles"] = json!(451418);
        report["stats"]["cachedTriangles"] = json!(447036);
        report["stats"]["diagnostics"] = json!({
            "frames":3, "slowUpdates":1, "over16":4, "over33":1, "worstMs":40.0,
            "meanMs":means, "slowFrames":[sample,second,update]
        });
        report
    }

    #[test]
    fn detailed_reports_fit_the_socket_and_round_trip_through_history() {
        let mut report = detailed_report();
        report["stats"]["backend"] = json!("webgpu");
        report["stats"]["gpu"] = gpu();
        let wire = report.to_string();
        assert!(wire.len() <= 4096);
        let Command::Performance { stats, .. } = serde_json::from_str(&wire).unwrap() else {
            panic!("expected performance command");
        };
        let now = Instant::now();
        let mut history = History::default();
        history.record(now, 12, 3, [0.; 3], *stats).unwrap();
        let recent = json!(history.recent(7, 1, now));
        assert_eq!(recent["samples"][0]["stats"], report["stats"]);
        assert!(history.recent(7, 1, now + RETENTION).samples.is_empty());
    }

    fn gpu() -> serde_json::Value {
        json!({
            "timer":"timestamp-query",
            "queue":{"skipped":3,"blockedMs":50.0,"completions":4,"meanMs":30.0,"peakMs":48.0},
            "frame":{"samples":2,"meanMs":15.5,"peakMs":21.0},
            "shadow":{"samples":1,"meanMs":2.0,"peakMs":2.0},
            "opaque":{"samples":1,"meanMs":12.0,"peakMs":12.0},
            "composition":{"samples":2,"meanMs":6.0,"peakMs":7.0}
        })
    }

    #[test]
    fn gpu_reports_allow_delayed_results_and_unsupported_timers() {
        let mut s = stats();
        assert_eq!(s.frames, 0);
        assert!(json!(s).get("gpu").is_none());
        s.gpu = Some(serde_json::from_value(gpu()).unwrap());
        assert!(!s.valid()); // WebGL has no WebGPU queue.
        s.backend = Backend::WebGPU;
        assert!(s.valid());
        s.gpu = Some(
            serde_json::from_value(json!({
                "timer":"unavailable",
                "queue":{"skipped":2,"blockedMs":33.3,"completions":0,"meanMs":0,"peakMs":0}
            }))
            .unwrap(),
        );
        assert!(s.valid());
        s.gpu.as_mut().unwrap().queue.as_mut().unwrap().peak_ms = 1.;
        assert!(!s.valid());

        s.backend = Backend::WebGL2;
        s.gpu = Some(serde_json::from_value(json!({"timer":"unavailable"})).unwrap());
        assert!(s.valid());
        s.gpu = Some(
            serde_json::from_value(json!({
                "timer":"disjoint-timer-query","frame":{"samples":1,"meanMs":0,"peakMs":0}
            }))
            .unwrap(),
        );
        assert!(s.valid());
        let g = s.gpu.as_mut().unwrap();
        g.shadow = g.frame.clone();
        assert!(!s.valid());
        s.backend = Backend::WebGPU;
        assert!(!s.valid());
    }

    #[test]
    fn gpu_reports_reject_invalid_measurements_and_metadata() {
        let mut s = stats();
        s.backend = Backend::WebGPU;
        for (path, value) in [
            ("/queue", json!(null)),
            ("/timer", json!("disjoint-timer-query")),
            ("/timer", json!("unavailable")),
            ("/queue/skipped", json!(60001)),
            ("/queue/blockedMs", json!(2000.1)),
            ("/queue/completions", json!(60001)),
            ("/queue/meanMs", json!(49)),
            ("/queue/peakMs", json!(60001)),
            ("/frame", json!(null)),
            ("/frame/samples", json!(0)),
            ("/shadow/samples", json!(3)),
            ("/shadow/samples", json!(60001)),
            ("/opaque/peakMs", json!(60001)),
            ("/frame/meanMs", json!(-1)),
            ("/composition/meanMs", json!(8)),
        ] {
            let mut bad = gpu();
            *bad.pointer_mut(path).unwrap() = value;
            s.gpu = Some(serde_json::from_value(bad).unwrap());
            assert!(!s.valid(), "{path}");
        }
        for path in ["", "/queue", "/frame"] {
            let mut bad = gpu();
            bad.pointer_mut(path).unwrap()["adapter"] = json!("private");
            assert!(serde_json::from_value::<Gpu>(bad).is_err(), "{path}");
        }
    }

    #[test]
    fn triangle_reports_bound_each_counter_and_exclude_idle_work() {
        let report = detailed_report();
        for field in [
            "cameraTriangles",
            "shadowTriangles",
            "diagnosticTriangles",
            "cachedTriangles",
        ] {
            for path in ["", "/diagnostics/slowFrames/0"] {
                let mut bad = report["stats"].clone();
                bad.pointer_mut(path).unwrap()[field] = json!(MAX_TRIANGLES + 1);
                assert!(!serde_json::from_value::<Stats>(bad).unwrap().valid());
            }
            let mut bad = report["stats"].clone();
            bad["diagnostics"]["slowFrames"][2][field] = json!(1);
            assert!(!serde_json::from_value::<Stats>(bad).unwrap().valid());
        }
        for frames in [0, 4] {
            let mut bad = report["stats"].clone();
            bad["diagnosticFrames"] = json!(frames);
            assert!(!serde_json::from_value::<Stats>(bad).unwrap().valid());
        }
    }

    #[test]
    fn diagnostics_reject_unbounded_metrics_and_unknown_fields_at_each_level() {
        let report = detailed_report();
        for path in ["", "/meanMs", "/slowFrames/0"] {
            let mut bad = report.clone();
            bad["stats"]["diagnostics"].pointer_mut(path).unwrap()["url"] = json!("private");
            assert!(serde_json::from_value::<Command>(bad).is_err(), "{path}");
        }
        for (path, value) in [
            ("/over33", json!(5)),
            ("/over16", json!(5)),
            ("/frames", json!(60001)),
            ("/worstMs", json!(60001)),
            ("/meanMs/uploadsMs", json!(-1)),
            ("/slowFrames/0/shadowsMs", json!(60001)),
            ("/slowFrames/0/intervalMs", json!(-1)),
            ("/slowFrames/0/workerMs", json!(60001)),
            ("/slowFrames/0/reused", json!(226)),
            ("/slowFrames/0/frame", json!(4)),
            ("/slowFrames/0/resolution", json!([0, 100])),
        ] {
            let mut bad = report["stats"].clone();
            *bad["diagnostics"].pointer_mut(path).unwrap() = value;
            assert!(
                !serde_json::from_value::<Stats>(bad).unwrap().valid(),
                "{path}"
            );
        }
        let mut stats: Stats = serde_json::from_value(report["stats"].clone()).unwrap();
        let samples = &mut stats.diagnostics.as_mut().unwrap().slow_frames;
        samples.push(samples[0].clone());
        assert!(!stats.valid());
    }

    #[test]
    fn reports_are_rate_limited_bounded_and_expire_on_wall_time() {
        let mut history = History::default();
        let start = Instant::now();
        let position = [1., 2., 3.];
        for i in 0..=15 {
            let now = start + Duration::from_secs(i);
            history.record(now, i, 42, position, stats()).unwrap();
            assert!(history.record(now, 99, 99, position, stats()).is_err());
        }
        let now = start + Duration::from_millis(15_500);
        assert_eq!(history.0.len(), 15);
        let reports = history.recent(9, 2, now);
        assert_eq!(reports.samples.len(), 2);
        let latest = &reports.samples[0];
        assert_eq!(latest.age_ms, 500);
        assert_eq!(latest.sample.tick, 15);
        assert_eq!(latest.sample.revision, 42);
        assert_eq!(latest.sample.position, position);
        assert_eq!(reports.samples[1].sample.tick, 14);
        // Expired entries are invisible even before the next simulation step.
        let expiry = start + Duration::from_secs(45);
        assert!(history.recent(9, 15, expiry).samples.is_empty());
        history.expire(expiry);
        assert!(history.0.is_empty());
    }

    #[test]
    fn idle_reports_are_valid_but_untrusted_metadata_and_bad_measurements_are_rejected() {
        let mut stats = stats();
        assert!(stats.valid());
        assert!(json!(stats).get("diagnostics").is_none());
        let mut command = json!({"type":"performance","seq":5,"stats":stats});
        assert!(serde_json::from_value::<Command>(command.clone()).is_ok());
        command["playerId"] = json!(2);
        assert!(serde_json::from_value::<Command>(command.clone()).is_err());
        command.as_object_mut().unwrap().remove("playerId");
        command["stats"]["token"] = json!("unexpected");
        assert!(serde_json::from_value::<Command>(command).is_err());
        stats.fps = -1.;
        assert!(!stats.valid());
        stats.fps = 0.;
        stats.rtt_ms = Some(f64::INFINITY);
        assert!(!stats.valid());
        stats.rtt_ms = None;
        stats.client_version = Some("arbitrary text".into());
        assert!(!stats.valid());
    }
}
