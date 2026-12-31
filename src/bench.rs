//! TaxBench: frame-time statistics with explicit provenance.
//!
//! Every number this module produces is either measured (intervals recorded from the presentation
//! path), estimated (derived from a model) or simulated (development fixtures). The type makes
//! the third case impossible to present as the first by accident: a [`RunRecord`] carries its
//! [`Provenance`], and comparison refuses to call a non-measured delta an improvement.

use serde::{Deserialize, Serialize};

/// Below this many intervals a percentile is not meaningful, and a "1% low" would be derived
/// from a handful of frames. Release-quality summaries require more than this.
pub const MIN_FRAMES: usize = 300;

/// Gate thresholds from the Phase 0 proposal. They are calibration targets, not measured facts.
pub const REQUIRED_MEAN_FRACTION: f64 = 0.98;
pub const P99_BUDGET_MULTIPLE: f64 = 1.25;
pub const MAX_SEVERE_SPIKE_FRACTION: f64 = 0.001;
pub const SEVERE_SPIKE_MULTIPLE: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    Measured,
    Estimated,
    Simulated,
    Unavailable,
}

impl Provenance {
    pub fn label(self) -> &'static str {
        match self {
            Provenance::Measured => "measured",
            Provenance::Estimated => "estimated",
            Provenance::Simulated => "simulated",
            Provenance::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Summary {
    pub frames: usize,
    pub elapsed_ms: f64,
    pub average_fps: f64,
    /// Mean of the slowest 1% of intervals, expressed as FPS.
    pub low_1pct_fps: f64,
    /// Mean of the slowest 0.1% of intervals, expressed as FPS.
    pub low_0_1pct_fps: f64,
    pub median_ms: f64,
    pub p99_ms: f64,
    pub max_ms: f64,
    pub budget_ms: f64,
    pub severe_spikes: usize,
    pub severe_spike_fraction: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateCheck {
    pub name: String,
    pub passed: bool,
    pub observed: String,
    pub required: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verdict {
    pub passed: bool,
    pub target_fps: u32,
    pub checks: Vec<GateCheck>,
    /// Anything the gate cannot judge from these intervals alone.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunRecord {
    pub format_version: u32,
    pub label: String,
    pub provenance: Provenance,
    pub captured_unix: u64,
    pub game_id: String,
    pub game_build: String,
    pub hardware_fingerprint: String,
    pub config_digest: String,
    pub target_fps: u32,
    pub summary: Summary,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    pub comparable: bool,
    pub reasons: Vec<String>,
    /// Percent change in average FPS (positive is faster). `None` when not comparable or not
    /// measured: an incomparable or simulated delta is never reported as an improvement.
    pub average_fps_delta_pct: Option<f64>,
    pub low_1pct_fps_delta_pct: Option<f64>,
    pub sample_frames: (usize, usize),
}

#[derive(Debug, thiserror::Error)]
pub enum BenchError {
    #[error("only {0} intervals recorded; a release-quality summary needs at least {MIN_FRAMES}")]
    TooFewFrames(usize),
    #[error("interval {index} is not a positive, finite duration ({value})")]
    InvalidInterval { index: usize, value: f64 },
    #[error("target frame rate must be between 1 and 1000")]
    BadTarget,
    #[error("the capture has no recognised frame-interval column")]
    NoFrameColumn,
}

/// Computes the statistics a verdict needs. Intervals are in milliseconds.
pub fn summarize(frame_ms: &[f64], target_fps: u32) -> Result<Summary, BenchError> {
    if target_fps == 0 || target_fps > 1000 {
        return Err(BenchError::BadTarget);
    }
    if frame_ms.len() < MIN_FRAMES {
        return Err(BenchError::TooFewFrames(frame_ms.len()));
    }
    for (index, value) in frame_ms.iter().enumerate() {
        if !value.is_finite() || *value <= 0.0 {
            return Err(BenchError::InvalidInterval { index, value: *value });
        }
    }

    let elapsed_ms: f64 = frame_ms.iter().sum();
    let frames = frame_ms.len();
    let budget_ms = 1000.0 / f64::from(target_fps);

    let mut sorted: Vec<f64> = frame_ms.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    let median_ms = percentile(&sorted, 0.50);
    let p99_ms = percentile(&sorted, 0.99);
    let max_ms = *sorted.last().unwrap_or(&budget_ms);

    let slow_1pct = mean_of_slowest(&sorted, (frames as f64 / 100.0).ceil() as usize);
    let slow_0_1pct = mean_of_slowest(&sorted, (frames as f64 / 1000.0).ceil() as usize);

    let severe_spikes = frame_ms
        .iter()
        .filter(|ms| *ms > budget_ms * SEVERE_SPIKE_MULTIPLE)
        .count();

    Ok(Summary {
        frames,
        elapsed_ms,
        average_fps: frames as f64 / (elapsed_ms / 1000.0),
        low_1pct_fps: 1000.0 / slow_1pct,
        low_0_1pct_fps: 1000.0 / slow_0_1pct,
        median_ms,
        p99_ms,
        max_ms,
        budget_ms,
        severe_spikes,
        severe_spike_fraction: severe_spikes as f64 / frames as f64,
    })
}

fn mean_of_slowest(sorted_ascending: &[f64], count: usize) -> f64 {
    let count = count.max(1).min(sorted_ascending.len());
    let slice = &sorted_ascending[sorted_ascending.len() - count..];
    slice.iter().sum::<f64>() / count as f64
}

/// Nearest-rank percentile of an ascending slice.
fn percentile(sorted_ascending: &[f64], p: f64) -> f64 {
    if sorted_ascending.is_empty() {
        return f64::NAN;
    }
    let rank = ((p * sorted_ascending.len() as f64).ceil() as usize).clamp(1, sorted_ascending.len());
    sorted_ascending[rank - 1]
}

/// Evaluates the stability gate. A pass means "the measured run met the stated criteria", never
/// "the game will feel smooth": responsiveness and safety are separate acceptance items.
pub fn evaluate(summary: &Summary, target_fps: u32) -> Verdict {
    let required_average = f64::from(target_fps) * REQUIRED_MEAN_FRACTION;
    let p99_limit = summary.budget_ms * P99_BUDGET_MULTIPLE;

    let mut checks = vec![
        GateCheck {
            name: "average rendered FPS".into(),
            passed: summary.average_fps >= required_average,
            observed: format!("{:.2} FPS", summary.average_fps),
            required: format!("at least {required_average:.2} FPS"),
        },
        GateCheck {
            name: "99th-percentile frame time".into(),
            passed: summary.p99_ms <= p99_limit,
            observed: format!("{:.2} ms", summary.p99_ms),
            required: format!("at most {p99_limit:.2} ms"),
        },
        GateCheck {
            name: "severe frame-time spikes".into(),
            passed: summary.severe_spike_fraction <= MAX_SEVERE_SPIKE_FRACTION,
            observed: format!("{:.3}% of intervals", summary.severe_spike_fraction * 100.0),
            required: format!("at most {:.3}%", MAX_SEVERE_SPIKE_FRACTION * 100.0),
        },
    ];

    Verdict {
        passed: checks.iter().all(|c| c.passed),
        target_fps,
        checks,
        notes: vec![
            "a pass describes these intervals only; input latency, thermal stability and game behaviour are judged separately"
                .to_string(),
        ],
    }
}

/// Compares two runs. Refuses to describe a difference as an improvement when the runs are not
/// comparable or were not measured.
pub fn compare(baseline: &RunRecord, candidate: &RunRecord) -> Comparison {
    let mut reasons = Vec::new();
    if baseline.provenance != Provenance::Measured || candidate.provenance != Provenance::Measured {
        reasons.push(format!(
            "provenance is {} / {}: only measured runs are compared",
            baseline.provenance.label(),
            candidate.provenance.label()
        ));
    }
    if baseline.game_id != candidate.game_id {
        reasons.push("different games".into());
    }
    if baseline.game_build != candidate.game_build {
        reasons.push("different game builds".into());
    }
    if baseline.hardware_fingerprint != candidate.hardware_fingerprint {
        reasons.push("different hardware".into());
    }
    if baseline.target_fps != candidate.target_fps {
        reasons.push("different targets".into());
    }
    if baseline.summary.frames < MIN_FRAMES || candidate.summary.frames < MIN_FRAMES {
        reasons.push("sample too short".into());
    }

    let comparable = reasons.is_empty();
    Comparison {
        comparable,
        average_fps_delta_pct: comparable
            .then(|| delta_pct(baseline.summary.average_fps, candidate.summary.average_fps)),
        low_1pct_fps_delta_pct: comparable
            .then(|| delta_pct(baseline.summary.low_1pct_fps, candidate.summary.low_1pct_fps)),
        reasons,
        sample_frames: (baseline.summary.frames, candidate.summary.frames),
    }
}

fn delta_pct(before: f64, after: f64) -> f64 {
    if before <= 0.0 {
        return 0.0;
    }
    (after - before) / before * 100.0
}

/// Reads frame intervals from a PresentMon capture in CSV form.
///
/// PresentMon is a permitted external monitoring tool; TaxPatcher consumes the CSV it produces.
/// Only the presentation interval column is used, and a column that cannot be found is an error
/// rather than a substitute: the tool must state what it measured.
pub fn parse_presentmon_csv(text: &str) -> Result<Vec<f64>, BenchError> {
    const CANDIDATES: &[&str] = &[
        "msbetweenpresents",
        "msbetweenpresents(ms)",
        "frametime",
        "frametime(ms)",
        "msbetweendisplaychange",
    ];

    let mut lines = text.lines();
    let Some(header) = lines.next() else {
        return Err(BenchError::NoFrameColumn);
    };
    let columns: Vec<String> = header
        .split(',')
        .map(|c| c.trim().trim_matches('"').to_ascii_lowercase())
        .collect();
    let Some(index) = columns.iter().position(|c| CANDIDATES.contains(&c.as_str())) else {
        return Err(BenchError::NoFrameColumn);
    };

    let mut frames = Vec::new();
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let Some(field) = line.split(',').nth(index) else { continue };
        let field = field.trim().trim_matches('"');
        if let Ok(ms) = field.parse::<f64>() {
            if ms.is_finite() && ms > 0.0 {
                frames.push(ms);
            }
        }
    }
    if frames.is_empty() {
        return Err(BenchError::TooFewFrames(0));
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steady(frames: usize, fps: f64) -> Vec<f64> {
        vec![1000.0 / fps; frames]
    }

    fn record(fps: f64, provenance: Provenance, frames: usize) -> RunRecord {
        RunRecord {
            format_version: 1,
            label: "fixture".into(),
            provenance,
            captured_unix: 0,
            game_id: "fixture".into(),
            game_build: "1.0".into(),
            hardware_fingerprint: "hw".into(),
            config_digest: "cfg".into(),
            target_fps: 60,
            summary: summarize(&steady(frames, fps), 60).unwrap(),
            notes: vec![],
        }
    }

    #[test]
    fn steady_sixty_passes_the_gate() {
        let s = summarize(&steady(600, 60.0), 60).unwrap();
        assert!((s.average_fps - 60.0).abs() < 0.001);
        let v = evaluate(&s, 60);
        assert!(v.passed);
        assert_eq!(v.checks.len(), 3);
    }

    #[test]
    fn fifty_five_does_not_pass_a_sixty_target() {
        let s = summarize(&steady(600, 55.0), 60).unwrap();
        let v = evaluate(&s, 60);
        assert!(!v.passed);
        // 55/60 = 0.9167, below the 0.98 tolerance
        assert!(!v.checks[0].passed);
    }

    #[test]
    fn spikes_are_counted_against_the_budget() {
        let mut frames = steady(600, 60.0);
        frames[10] = 40.0; // > 2x the 16.67 ms budget
        let s = summarize(&frames, 60).unwrap();
        assert_eq!(s.severe_spikes, 1);
        assert!(s.max_ms >= 40.0);
    }

    #[test]
    fn short_samples_are_refused() {
        assert!(matches!(
            summarize(&steady(10, 60.0), 60),
            Err(BenchError::TooFewFrames(10))
        ));
    }

    #[test]
    fn invalid_intervals_are_refused() {
        let mut frames = steady(MIN_FRAMES, 60.0);
        frames[0] = 0.0;
        assert!(matches!(
            summarize(&frames, 60),
            Err(BenchError::InvalidInterval { .. })
        ));
    }

    #[test]
    fn simulated_runs_are_never_reported_as_improvements() {
        let baseline = record(60.0, Provenance::Simulated, 600);
        let candidate = record(75.0, Provenance::Simulated, 600);
        let c = compare(&baseline, &candidate);
        assert!(!c.comparable);
        assert!(c.average_fps_delta_pct.is_none());
        assert!(c.reasons.iter().any(|r| r.contains("simulated")));
    }

    #[test]
    fn measured_comparable_runs_report_a_delta() {
        let baseline = record(45.0, Provenance::Measured, 600);
        let candidate = record(54.0, Provenance::Measured, 600);
        let c = compare(&baseline, &candidate);
        assert!(c.comparable);
        let delta = c.average_fps_delta_pct.unwrap();
        assert!((delta - 20.0).abs() < 0.01);
    }

    #[test]
    fn different_hardware_is_not_comparable() {
        let baseline = record(60.0, Provenance::Measured, 600);
        let mut candidate = record(60.0, Provenance::Measured, 600);
        candidate.hardware_fingerprint = "other".into();
        assert!(!compare(&baseline, &candidate).comparable);
    }
}
