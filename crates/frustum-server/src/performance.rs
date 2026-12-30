//! Ephemeral diagnostics. Reports belong to a WebSocket guest and are never
//! part of the world, checkpoints or the public player snapshot.
use frustum_world::live::Performance;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const INTERVAL_MS: u32 = 2000;
const RETENTION: Duration = Duration::from_secs(30);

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
    shadow_triangles: u64,
    scene_builds: u32,
    peak_scene_ms: f64,
    bricks: u32,
    chunks: u16,
    instances: u32,
    snapshots: u32,
    peak_snapshot_gap_ms: f64,
    rtt_ms: Option<f64>,
}

impl Stats {
    fn valid(&self) -> bool {
        let duration = |ms| (0.0..=60_000.0).contains(&ms);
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
            && self.peak_triangles <= 1_000_000_000_000
            && self.triangles_per_second <= 1_000_000_000_000
            && self.shadow_triangles <= 1_000_000_000_000
            && self.scene_builds <= 60_000
            && (1..=225).contains(&self.chunks)
            && self.bricks <= 22_500_000
            && self.instances <= 22_500_000
            && self.snapshots <= 10_000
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
            "peakSceneMs":0, "bricks":50000, "chunks":25, "instances":22000,
            "snapshots":39, "peakSnapshotGapMs":70, "rttMs":null
        }))
        .unwrap()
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
