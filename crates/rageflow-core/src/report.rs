//! Turn the raw inputs of one run into a [`RunReport`].

use crate::ingest::presentmon::Capture;
use crate::ingest::vodka_log::{MarkerKind, ParsedLog};
use crate::stats::{FrameStats, MIN_FRAMES_FOR_1_LOW, frame_stats, median};
use crate::sysmon::SystemSummary;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const RUN_SCHEMA: &str = "rageflow.run.v1";

/// Where the per-frame numbers came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FrameSource {
    /// Exact per-present times from a PresentMon capture.
    Presentmon,
    /// Only VODKA's 5-second interval summaries: averages are exact, tails are
    /// approximate and 1%/0.1% lows are not available.
    VodkaIntervals,
    None,
}

/// Whether the run is limited by the GPU or by CPU-side preparation, judged
/// from VODKA's own per-second split. A heuristic, reported with its inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Bound {
    Gpu,
    Cpu,
    Mixed,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoundCall {
    pub bound: Bound,
    pub median_frame_ms: Option<f64>,
    pub median_prep_ms: Option<f64>,
    pub median_gpu_wait_ms: Option<f64>,
    pub rule: String,
}

/// Classify from median frame, CPU-preparation and GPU-wait times (ms).
///
/// - GPU-bound: GPU wait ≥ 25% of the frame and ≥ 2× preparation.
/// - CPU-bound: preparation ≥ 60% of the frame and GPU wait < 10% of it.
/// - Otherwise mixed. VODKA notes these counters overlap; they are used only as
///   a ratio, never added up.
pub fn classify(frame_ms: Option<f64>, prep_ms: Option<f64>, gpu_ms: Option<f64>) -> BoundCall {
    let rule = "gpu: gpu_wait>=25% frame && gpu_wait>=2*prep; cpu: prep>=60% frame && gpu_wait<10% frame".to_owned();
    let bound = match (frame_ms, prep_ms, gpu_ms) {
        (Some(f), Some(p), Some(g)) if f > 0.0 => {
            if g >= 0.25 * f && g >= 2.0 * p {
                Bound::Gpu
            } else if p >= 0.60 * f && g < 0.10 * f {
                Bound::Cpu
            } else {
                Bound::Mixed
            }
        }
        _ => Bound::Unknown,
    };
    BoundCall {
        bound,
        median_frame_ms: frame_ms,
        median_prep_ms: prep_ms,
        median_gpu_wait_ms: gpu_ms,
        rule,
    }
}

/// Totals over VODKA's interval windows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowSummary {
    pub windows: usize,
    pub frames: u64,
    pub total_s: f64,
    /// Exact: frames / total interval time.
    pub avg_fps: f64,
    /// Approximate: median of the windows' own p99 values.
    pub median_window_p99_ms: f64,
    /// Approximate: the worst window's p99.
    pub worst_window_p99_ms: f64,
    /// Exact: the longest interval of any window.
    pub longest_ms: f64,
}

pub fn window_summary(log: &ParsedLog) -> Option<WindowSummary> {
    let w: Vec<_> = log
        .intervals
        .iter()
        .filter(|i| i.frames > 0 && i.total_us > 0)
        .collect();
    if w.is_empty() {
        return None;
    }
    let frames: u64 = w.iter().map(|i| i.frames).sum();
    let total_us: u64 = w.iter().map(|i| i.total_us).sum();
    let p99s: Vec<f64> = w.iter().map(|i| i.p99_ms).collect();
    Some(WindowSummary {
        windows: w.len(),
        frames,
        total_s: total_us as f64 / 1e6,
        avg_fps: frames as f64 * 1e6 / total_us as f64,
        median_window_p99_ms: median(&p99s).unwrap_or(f64::NAN),
        worst_window_p99_ms: p99s.iter().copied().fold(f64::MIN, f64::max),
        longest_ms: w.iter().map(|i| i.longest_ms).fold(f64::MIN, f64::max),
    })
}

/// Medians of VODKA's per-second frame lines and memory lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VodkaSummary {
    pub frame_lines: usize,
    pub median_fps: Option<f64>,
    pub median_ms_per_frame: Option<f64>,
    pub median_prep_ms: Option<f64>,
    pub median_gpu_wait_ms: Option<f64>,
    pub median_draws: Option<f64>,
    pub median_copies_mb: Option<f64>,
    /// Highest "being made" pipeline count seen: > 0 means a cold cache.
    pub max_pipelines_making: u64,
    /// Sum of per-second dropped-draw averages: > 0 means missing pipelines.
    pub dropped_draws_sum: f64,
    pub hitches: usize,
    /// Median of each hitch field across hitch reports.
    pub hitch_field_medians: BTreeMap<String, f64>,
    pub vram_peak_used_mb: Option<f64>,
    pub vram_first_budget_mb: Option<f64>,
    /// Memory lines where VODKA noted the card's use passing its budget.
    pub over_budget_lines: usize,
    /// Lines where VODKA lowered streamed textures or paused a feature for memory.
    pub memory_pressure_lines: usize,
    /// `pipelines:` lines (shader and pipeline preparation activity).
    pub pipeline_lines: usize,
    /// VODKA reported frame generation running in this window.
    pub frame_generation_seen: bool,
    pub warning_lines: usize,
    pub median_copyback_mb: Option<f64>,
    pub windows: Option<WindowSummary>,
    /// What the activity counters say, in words.
    pub activity: Vec<String>,
}

pub fn vodka_summary(log: &ParsedLog) -> VodkaSummary {
    let col = |f: fn(&crate::ingest::vodka_log::FrameLine) -> f64| -> Option<f64> {
        median(&log.frames.iter().map(f).collect::<Vec<_>>())
    };
    let mut fields: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for h in &log.hitches {
        for (k, v) in &h.fields {
            fields.entry(k.clone()).or_default().push(*v);
        }
    }
    VodkaSummary {
        frame_lines: log.frames.len(),
        median_fps: col(|f| f.fps),
        median_ms_per_frame: col(|f| f.ms_per_frame),
        median_prep_ms: col(|f| f.prep_ms),
        median_gpu_wait_ms: col(|f| f.gpu_wait_ms),
        median_draws: col(|f| f.draws),
        median_copies_mb: col(|f| f.copies_mb),
        max_pipelines_making: log.frames.iter().map(|f| f.making).max().unwrap_or(0),
        dropped_draws_sum: log.frames.iter().map(|f| f.dropped).sum(),
        hitches: log.hitches.len(),
        hitch_field_medians: fields.into_iter().filter_map(|(k, v)| Some((k, median(&v)?))).collect(),
        vram_peak_used_mb: log.memory.iter().map(|m| m.vram_used_mb).reduce(f64::max),
        vram_first_budget_mb: log.memory.first().map(|m| m.vram_budget_mb),
        over_budget_lines: log.memory.iter().filter(|m| m.over_budget).count(),
        memory_pressure_lines: log.count(&MarkerKind::MemoryPressure),
        pipeline_lines: log.count(&MarkerKind::Pipelines),
        frame_generation_seen: log.count(&MarkerKind::FrameGenerationRunning) > 0,
        warning_lines: log.count(&MarkerKind::Warning),
        median_copyback_mb: col(|f| f.copyback_mb),
        windows: window_summary(log),
        activity: Vec::new(),
    }
    .with_activity()
}

impl VodkaSummary {
    fn with_activity(mut self) -> Self {
        let mut a = Vec::new();
        if self.max_pipelines_making > 0 || self.dropped_draws_sum > 0.0 {
            a.push(format!(
                "shader/pipeline compilation: up to {} pipelines being made; draws dropped while waiting",
                self.max_pipelines_making
            ));
        } else if self.frame_lines > 0 {
            a.push("shader/pipeline compilation: none seen (warm cache)".into());
        }
        if let Some(mb) = self.median_copies_mb {
            a.push(format!(
                "streaming: median {mb:.1} MB/frame copied from title memory while preparing"
            ));
        }
        if self.memory_pressure_lines + self.over_budget_lines > 0 {
            a.push(format!(
                "memory pressure: {} over-budget memory lines, {} texture-level or pause notices",
                self.over_budget_lines, self.memory_pressure_lines
            ));
        } else if !self.vram_peak_used_mb.is_some_and(|v| v > 0.0) {
            a.push("memory pressure: no VODKA memory lines (needs LARP_MEM_LOG=1)".into());
        } else {
            a.push("memory pressure: none reported".into());
        }
        self.activity = a;
        self
    }
}

/// What the run was configured with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RunConfig {
    pub vodka_exe: Option<String>,
    /// The registered runtime the run used, if it was started through one.
    #[serde(default)]
    pub runtime: Option<crate::runtime::RuntimeRef>,
    pub console: Option<String>,
    pub env: BTreeMap<String, String>,
    pub settings_overrides: BTreeMap<String, String>,
    pub settings_id: Option<String>,
    /// Effective frame generation ("off", "2x", ...), from `LARP_FRAME_GENERATION`
    /// or the copied settings.
    pub frame_generation: Option<String>,
    pub upscaler: Option<String>,
    pub warmup_s: f64,
    pub measure_s: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Validity {
    /// Only scored runs enter comparisons.
    pub scored: bool,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunReport {
    pub schema: String,
    pub tool_version: String,
    pub id: String,
    pub label: String,
    pub scenario: String,
    pub repeat: u32,
    pub started_utc: Option<String>,
    pub config: RunConfig,
    pub hardware: Option<serde_json::Value>,
    pub vodka_version: Option<String>,
    pub frame_source: FrameSource,
    /// Native frames only (generated frames excluded), measurement window only.
    pub native: Option<FrameStats>,
    pub generated_frames: usize,
    pub vodka: VodkaSummary,
    pub bound: BoundCall,
    pub system: Option<SystemSummary>,
    pub exit: Option<String>,
    pub warnings: Vec<String>,
    pub validity: Validity,
}

/// Inputs to [`build`].
pub struct Inputs<'a> {
    pub id: String,
    pub label: String,
    pub scenario: String,
    pub repeat: u32,
    pub started_utc: Option<String>,
    pub config: RunConfig,
    pub hardware: Option<serde_json::Value>,
    /// The VODKA log already cut to the measurement window.
    pub log: &'a ParsedLog,
    /// The PresentMon capture already cut to the measurement window.
    pub capture: Option<&'a Capture>,
    pub system: Option<SystemSummary>,
    /// The VODKA version, from the whole log (the build line is before the window).
    pub vodka_version: Option<String>,
    pub warnings: Vec<String>,
    /// How the child ended, e.g. "stopped by rageflow after 120 s", "exit code 1".
    pub exit: Option<String>,
    pub exited_early: bool,
}

fn is_off(v: &str) -> bool {
    matches!(
        v.trim().to_ascii_lowercase().as_str(),
        "off" | "0" | "false" | "none" | ""
    )
}

pub fn build(i: Inputs<'_>) -> RunReport {
    let vodka = vodka_summary(i.log);
    let mut reasons = Vec::new();

    let (frame_source, native, generated) = match i.capture {
        Some(c) if !c.presents.is_empty() => {
            let ms: Vec<f64> = c.native().map(|p| p.frame_ms).collect();
            (FrameSource::Presentmon, frame_stats(&ms), c.presents.len() - ms.len())
        }
        _ if vodka.windows.is_some() => (FrameSource::VodkaIntervals, None, 0),
        _ => (FrameSource::None, None, 0),
    };

    if let Some(fg) = i.config.frame_generation.as_deref().filter(|v| !is_off(v)) {
        reasons.push(format!("frame generation is {fg}: not a native-frame run"));
    }
    if vodka.frame_generation_seen {
        reasons.push("VODKA reported frame generation running: not a native-frame run".into());
    }
    if generated > 0 {
        reasons.push(format!(
            "{generated} generated frames in the capture: not a native-frame run"
        ));
    }
    if vodka.max_pipelines_making > 0 || vodka.dropped_draws_sum > 0.0 {
        reasons.push(format!(
            "pipeline cache not warm: up to {} pipelines being made, {:.1} dropped draws/frame summed",
            vodka.max_pipelines_making, vodka.dropped_draws_sum
        ));
    }
    match frame_source {
        FrameSource::None => reasons.push("no frame data: no PresentMon capture and no VODKA interval lines".into()),
        FrameSource::Presentmon => match &native {
            None => reasons.push("the capture has no native frames".into()),
            Some(s) if s.frames < MIN_FRAMES_FOR_1_LOW => {
                reasons.push(format!("only {} native frames (need {MIN_FRAMES_FOR_1_LOW})", s.frames))
            }
            _ => {}
        },
        FrameSource::VodkaIntervals => {}
    }
    if i.exited_early {
        reasons.push(format!(
            "vodka.exe ended before the measurement finished ({})",
            i.exit.as_deref().unwrap_or("?")
        ));
    }
    if vodka.frame_lines == 0 {
        reasons.push("no VODKA frame lines in the window: check that the log is captured at info level".into());
    }

    let frame_ms = native.as_ref().map(|s| s.mean_ms).or(vodka.median_ms_per_frame);
    let bound = classify(frame_ms, vodka.median_prep_ms, vodka.median_gpu_wait_ms);
    RunReport {
        schema: RUN_SCHEMA.into(),
        tool_version: env!("CARGO_PKG_VERSION").into(),
        id: i.id,
        label: i.label,
        scenario: i.scenario,
        repeat: i.repeat,
        started_utc: i.started_utc,
        config: i.config,
        hardware: i.hardware,
        vodka_version: i.vodka_version,
        frame_source,
        native,
        generated_frames: generated,
        vodka,
        bound,
        system: i.system,
        exit: i.exit,
        warnings: i.warnings,
        validity: Validity {
            scored: reasons.is_empty(),
            reasons,
        },
    }
}

impl RunReport {
    /// The headline average FPS: PresentMon native if present, else VODKA's
    /// interval total.
    pub fn avg_fps(&self) -> Option<f64> {
        self.native
            .as_ref()
            .map(|s| s.avg_fps)
            .or(self.vodka.windows.as_ref().map(|w| w.avg_fps))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::presentmon::Present;

    fn log_text(making: u64) -> String {
        let mut s = String::new();
        for sec in 0..10 {
            s.push_str(&format!(
                "2026-12-20T16:00:{sec:02}.000000Z  INFO larp_gpu::host: 30.0 fps, 33.3 ms/frame (4.0 ms preparing: copies 0.4 ms 12.0 MB; 27.0 ms on the GPU; 0.2 ms copying back 1.0 MB), 8000 draws/frame; dropped per frame: 0 without a host pipeline ({making} being made), 10 indirect executions\n"
            ));
        }
        s.push_str("2026-12-20T16:00:05.000000Z  INFO larp_gpu::host: times between presents over 150 frames: shortest 30.0 ms, median 33.3, 95th percentile 36.0, 99th 40.0, longest 50.0; change from one to the next: median 1.0 ms, 95th percentile 3.0, largest 9.0; total interval 5000000 us\n");
        s.push_str("2026-12-20T16:00:10.000000Z  INFO larp_gpu::host: times between presents over 150 frames: shortest 30.0 ms, median 33.3, 95th percentile 36.0, 99th 44.0, longest 70.0; change from one to the next: median 1.0 ms, 95th percentile 3.0, largest 9.0; total interval 5000000 us\n");
        s
    }

    fn inputs<'a>(log: &'a ParsedLog, cap: Option<&'a Capture>, fg: &str) -> Inputs<'a> {
        Inputs {
            id: "r1".into(),
            label: "A".into(),
            scenario: "city".into(),
            repeat: 1,
            started_utc: None,
            config: RunConfig {
                frame_generation: Some(fg.into()),
                ..Default::default()
            },
            hardware: None,
            log,
            capture: cap,
            system: None,
            vodka_version: None,
            warnings: Vec::new(),
            exit: Some("stopped".into()),
            exited_early: false,
        }
    }

    #[test]
    fn interval_only_run_is_scored_and_gpu_bound() {
        let log = ParsedLog::parse(&log_text(0));
        let r = build(inputs(&log, None, "off"));
        assert_eq!(r.frame_source, FrameSource::VodkaIntervals);
        assert!(r.validity.scored, "{:?}", r.validity.reasons);
        let w = r.vodka.windows.as_ref().unwrap();
        assert_eq!(w.frames, 300);
        assert!((w.avg_fps - 30.0).abs() < 1e-9);
        assert_eq!(w.worst_window_p99_ms, 44.0);
        assert_eq!(w.longest_ms, 70.0);
        assert_eq!(r.bound.bound, Bound::Gpu);
        assert_eq!(r.avg_fps(), Some(30.0));
    }

    #[test]
    fn cold_cache_and_frame_generation_are_not_scored() {
        let log = ParsedLog::parse(&log_text(4));
        let r = build(inputs(&log, None, "2x"));
        assert!(!r.validity.scored);
        assert_eq!(r.validity.reasons.len(), 2, "{:?}", r.validity.reasons);
    }

    #[test]
    fn presentmon_generated_frames_are_excluded_and_flag_the_run() {
        let log = ParsedLog::parse(&log_text(0));
        let mut presents: Vec<Present> = (0..400)
            .map(|i| Present {
                t_s: i as f64 * 0.025,
                frame_ms: 25.0,
                generated: false,
                dropped: false,
            })
            .collect();
        presents.push(Present {
            t_s: 10.0,
            frame_ms: 12.5,
            generated: true,
            dropped: false,
        });
        let cap = Capture {
            presents,
            format: "2.x".into(),
            swap_chain: None,
            rows_read: 401,
            rows_kept: 401,
        };
        let r = build(inputs(&log, Some(&cap), "off"));
        assert_eq!(r.frame_source, FrameSource::Presentmon);
        assert_eq!(r.generated_frames, 1);
        assert_eq!(r.native.as_ref().unwrap().frames, 400);
        assert!((r.avg_fps().unwrap() - 40.0).abs() < 1e-9);
        assert!(!r.validity.scored);
    }

    #[test]
    fn classify_rules() {
        assert_eq!(classify(Some(33.0), Some(4.0), Some(27.0)).bound, Bound::Gpu);
        assert_eq!(classify(Some(33.0), Some(25.0), Some(1.0)).bound, Bound::Cpu);
        assert_eq!(classify(Some(33.0), Some(12.0), Some(12.0)).bound, Bound::Mixed);
        assert_eq!(classify(None, Some(1.0), Some(1.0)).bound, Bound::Unknown);
    }

    #[test]
    fn empty_log_explains_itself() {
        let log = ParsedLog::default();
        let r = build(inputs(&log, None, "off"));
        assert_eq!(r.frame_source, FrameSource::None);
        assert!(!r.validity.scored);
        assert!(r.validity.reasons.iter().any(|x| x.contains("no frame data")));
    }
}
