//! Parser for the text log that `vodka.exe` writes to stdout/stderr (and to
//! `LARP_LOG_FILE`).
//!
//! The formats below were read from VODKA v0.8.1 (`da4549a`):
//!
//! - Frame line, `info`, about once a second (`crates/larp-gpu/src/host.rs`):
//!   `30.4 fps, 33.0 ms/frame (3.9 ms preparing: copies 0.4 ms 12.1 MB; 28.1 ms
//!   on the GPU; 0.2 ms copying back 1.0 MB), 8400 draws/frame; dropped per
//!   frame: 0 without a host pipeline (0 being made), 12 indirect executions`
//! - Present-interval line, `info`, every report window (about 5 s):
//!   `times between presents over N frames: shortest a ms, median b, 95th
//!   percentile c, 99th d, longest e; change from one to the next: median f ms,
//!   95th percentile g, largest h; total interval T us`
//! - Hitch line, `warn`: `hitch: frame interval exceeded threshold dt_ms=..
//!   present_ms=.. ... draws=.. making=..` (`LARP_HITCH_MS`, default 65).
//! - Memory line, `info` every 10 s with `LARP_MEM_LOG=1`, containing
//!   `the card's own memory in use U of a budget of B, the PC's shared with the
//!   card in use S of SB`.
//!
//! - Markers (all `info`/`warn`): `vodka build version=..`, `DLSS frame
//!   generation: running ... presented_each=N` (frame generation is active),
//!   `pipelines: ...` (shader/pipeline preparation), `card memory: streamed
//!   textures N levels below the title's choice` and `paused for GPU memory
//!   pressure` (memory pressure), and the memory line's `as the card's use
//!   passes its budget`.
//!
//! Lines carry the `tracing_subscriber` prefix
//! (`<RFC3339 time>  INFO <target>: `). The parser accepts lines with or without
//! that prefix and with ANSI colour codes, and ignores everything it does not
//! recognise. Formats can change between VODKA versions: an unrecognised log is
//! reported as "no samples", never guessed at.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// One recognised log event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LogEvent {
    Frame(FrameLine),
    Intervals(IntervalLine),
    Hitch(HitchLine),
    Memory(MemoryLine),
    Marker(Marker),
}

/// A one-off line worth counting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub t_s: Option<f64>,
    pub kind: MarkerKind,
    /// The line's message, trimmed to 300 characters.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "marker", rename_all = "snake_case")]
pub enum MarkerKind {
    /// `vodka build version=X`.
    Build { version: String },
    /// DLSS/FSR/XeSS frame generation reports that it is running.
    FrameGenerationRunning,
    /// A `pipelines:` line: shader or pipeline preparation activity.
    Pipelines,
    /// VODKA lowered streamed texture levels or paused a feature for memory.
    MemoryPressure,
    /// A `warn` or `error` line not otherwise recognised.
    Warning,
}

/// The once-a-second frame line. All times are per-frame averages over the
/// last report second, as VODKA computes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameLine {
    pub t_s: Option<f64>,
    pub fps: f64,
    pub ms_per_frame: f64,
    pub prep_ms: f64,
    pub copies_ms: f64,
    pub copies_mb: f64,
    pub gpu_wait_ms: f64,
    pub copyback_ms: f64,
    pub copyback_mb: f64,
    pub draws: f64,
    pub dropped: f64,
    pub making: u64,
    pub indirect: f64,
}

/// The present-interval summary over one report window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IntervalLine {
    pub t_s: Option<f64>,
    pub frames: u64,
    pub shortest_ms: f64,
    pub median_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub longest_ms: f64,
    pub step_median_ms: f64,
    pub step_p95_ms: f64,
    pub step_largest_ms: f64,
    pub total_us: u64,
}

/// A hitch report. `fields` holds every `key=value` VODKA printed, in ms or MB
/// as named; their samples overlap and must not be summed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitchLine {
    pub t_s: Option<f64>,
    pub dt_ms: f64,
    pub fields: BTreeMap<String, f64>,
}

/// Card and shared memory as the system reports them to VODKA (MB).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryLine {
    pub t_s: Option<f64>,
    pub vram_used_mb: f64,
    pub vram_budget_mb: f64,
    pub shared_used_mb: Option<f64>,
    pub shared_budget_mb: Option<f64>,
    /// VODKA's own note that the card's use passed its budget.
    pub over_budget: bool,
}

struct Patterns {
    ansi: Regex,
    stamp: Regex,
    frame: Regex,
    intervals: Regex,
    hitch_field: Regex,
    memory: Regex,
    build: Regex,
    level: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| {
        let n = r"(-?\d+(?:\.\d+)?)";
        Patterns {
            ansi: Regex::new(r"\x1b\[[0-9;]*m").unwrap(),
            stamp: Regex::new(r"^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2}(?:\.\d+)?)Z").unwrap(),
            frame: Regex::new(&format!(
                r"{n} fps, {n} ms/frame \({n} ms preparing: copies {n} ms {n} MB; {n} ms on the GPU; {n} ms copying back {n} MB\), {n} draws/frame; dropped per frame: {n} without a host pipeline \((\d+) being made\), {n} indirect executions"
            ))
            .unwrap(),
            intervals: Regex::new(&format!(
                r"times between presents over (\d+) frames: shortest {n} ms, median {n}, 95th percentile {n}, 99th {n}, longest {n}; change from one to the next: median {n} ms, 95th percentile {n}, largest {n}; total interval (\d+) us"
            ))
            .unwrap(),
            hitch_field: Regex::new(r"\b([a-z_]+)=(-?\d+(?:\.\d+)?)\b").unwrap(),
            memory: Regex::new(&format!(
                r"the card's own memory in use {n} of a budget of {n}(?:, the PC's shared with the card in use {n} of {n})?"
            ))
            .unwrap(),
            build: Regex::new(r"vodka build\b.*?\bversion=([0-9A-Za-z.+_-]+)").unwrap(),
            level: Regex::new(r"^(?:\S+\s+)?(WARN|ERROR)\s").unwrap(),
        }
    })
}

fn message_text(line: &str) -> String {
    let mut s: String = line.trim().chars().take(300).collect();
    if s.len() < line.trim().len() {
        s.push('…');
    }
    s
}

/// Seconds since the Unix epoch for a `tracing` RFC3339 UTC prefix.
fn stamp_seconds(line: &str) -> Option<f64> {
    let c = patterns().stamp.captures(line)?;
    let num = |i: usize| c.get(i).unwrap().as_str().parse::<f64>().ok();
    let (y, mo, d) = (num(1)? as i64, num(2)? as i64, num(3)? as i64);
    let days = days_from_civil(y, mo, d);
    Some(days as f64 * 86_400.0 + num(4)? * 3600.0 + num(5)? * 60.0 + num(6)?)
}

/// Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parse one log line. Returns `None` for anything not recognised.
pub fn parse_line(raw: &str) -> Option<LogEvent> {
    let p = patterns();
    let cleaned;
    let line = if raw.contains('\x1b') {
        cleaned = p.ansi.replace_all(raw, "");
        cleaned.as_ref()
    } else {
        raw
    };
    let line = line.trim_end_matches(['\r', '\n']);
    let t_s = stamp_seconds(line.trim_start());
    let f = |c: &regex::Captures, i: usize| c.get(i).and_then(|m| m.as_str().parse::<f64>().ok());

    if line.contains("hitch: frame interval exceeded threshold") {
        let mut fields = BTreeMap::new();
        let tail = &line[line.find("hitch:").unwrap_or(0)..];
        for c in p.hitch_field.captures_iter(tail) {
            if let Ok(v) = c[2].parse::<f64>() {
                fields.insert(c[1].to_owned(), v);
            }
        }
        let dt_ms = *fields.get("dt_ms")?;
        return Some(LogEvent::Hitch(HitchLine { t_s, dt_ms, fields }));
    }
    if let Some(c) = p.intervals.captures(line) {
        return Some(LogEvent::Intervals(IntervalLine {
            t_s,
            frames: c[1].parse().ok()?,
            shortest_ms: f(&c, 2)?,
            median_ms: f(&c, 3)?,
            p95_ms: f(&c, 4)?,
            p99_ms: f(&c, 5)?,
            longest_ms: f(&c, 6)?,
            step_median_ms: f(&c, 7)?,
            step_p95_ms: f(&c, 8)?,
            step_largest_ms: f(&c, 9)?,
            total_us: c[10].parse().ok()?,
        }));
    }
    if let Some(c) = p.frame.captures(line) {
        return Some(LogEvent::Frame(FrameLine {
            t_s,
            fps: f(&c, 1)?,
            ms_per_frame: f(&c, 2)?,
            prep_ms: f(&c, 3)?,
            copies_ms: f(&c, 4)?,
            copies_mb: f(&c, 5)?,
            gpu_wait_ms: f(&c, 6)?,
            copyback_ms: f(&c, 7)?,
            copyback_mb: f(&c, 8)?,
            draws: f(&c, 9)?,
            dropped: f(&c, 10)?,
            making: c[11].parse().ok()?,
            indirect: f(&c, 12)?,
        }));
    }
    if let Some(c) = p.memory.captures(line) {
        return Some(LogEvent::Memory(MemoryLine {
            t_s,
            vram_used_mb: f(&c, 1)?,
            vram_budget_mb: f(&c, 2)?,
            shared_used_mb: f(&c, 3),
            shared_budget_mb: f(&c, 4),
            over_budget: line.contains("as the card's use passes its budget"),
        }));
    }
    let marker = |kind| {
        Some(LogEvent::Marker(Marker {
            t_s,
            kind,
            text: message_text(line),
        }))
    };
    if let Some(c) = p.build.captures(line) {
        return marker(MarkerKind::Build {
            version: c[1].to_owned(),
        });
    }
    if line.contains("frame generation: running") {
        return marker(MarkerKind::FrameGenerationRunning);
    }
    if line.contains("pipelines: ") {
        return marker(MarkerKind::Pipelines);
    }
    if line.contains("levels below the title's choice") || line.contains("for GPU memory pressure") {
        return marker(MarkerKind::MemoryPressure);
    }
    if p.level.is_match(line.trim_start()) {
        return marker(MarkerKind::Warning);
    }
    None
}

/// Everything recognised in a log, in order.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParsedLog {
    pub frames: Vec<FrameLine>,
    pub intervals: Vec<IntervalLine>,
    pub hitches: Vec<HitchLine>,
    pub memory: Vec<MemoryLine>,
    pub markers: Vec<Marker>,
    pub lines_read: u64,
}

impl LogEvent {
    fn set_time_if_missing(&mut self, t: f64) {
        let slot = match self {
            LogEvent::Frame(x) => &mut x.t_s,
            LogEvent::Intervals(x) => &mut x.t_s,
            LogEvent::Hitch(x) => &mut x.t_s,
            LogEvent::Memory(x) => &mut x.t_s,
            LogEvent::Marker(x) => &mut x.t_s,
        };
        slot.get_or_insert(t);
    }
}

impl ParsedLog {
    pub fn push_line(&mut self, line: &str) {
        self.push_event(parse_line(line));
    }

    /// Like [`push_line`](Self::push_line), but an event without its own
    /// timestamp gets `arrival_s` (seconds on any steady clock). Mixing lines
    /// with and without prefixes in one log is not supported.
    pub fn push_line_at(&mut self, line: &str, arrival_s: f64) {
        let mut event = parse_line(line);
        if let Some(e) = event.as_mut() {
            e.set_time_if_missing(arrival_s);
        }
        self.push_event(event);
    }

    fn push_event(&mut self, event: Option<LogEvent>) {
        self.lines_read += 1;
        match event {
            Some(LogEvent::Frame(x)) => self.frames.push(x),
            Some(LogEvent::Intervals(x)) => self.intervals.push(x),
            Some(LogEvent::Hitch(x)) => self.hitches.push(x),
            Some(LogEvent::Memory(x)) => self.memory.push(x),
            Some(LogEvent::Marker(x)) => self.markers.push(x),
            None => {}
        }
    }

    pub fn version(&self) -> Option<&str> {
        self.markers.iter().find_map(|m| match &m.kind {
            MarkerKind::Build { version } => Some(version.as_str()),
            _ => None,
        })
    }

    pub fn count(&self, kind: &MarkerKind) -> usize {
        self.markers
            .iter()
            .filter(|m| std::mem::discriminant(&m.kind) == std::mem::discriminant(kind))
            .count()
    }

    /// Time of the first frame line, the anchor for warm-up and measurement.
    pub fn first_frame_t(&self) -> Option<f64> {
        self.frames.iter().find_map(|f| f.t_s)
    }

    pub fn parse(text: &str) -> Self {
        let mut log = Self::default();
        for line in text.lines() {
            log.push_line(line);
        }
        log
    }

    /// Whether anything recognisable was found.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
            && self.intervals.is_empty()
            && self.hitches.is_empty()
            && self.memory.is_empty()
            && self.markers.is_empty()
    }

    /// Keep only events whose time falls in `[origin + from_s, origin + to_s)`.
    /// The origin is the first frame line (the world is drawing), or the first
    /// timed event when there is no frame line. Events without any time are
    /// kept only when nothing in the log has a time.
    pub fn window(&self, from_s: f64, to_s: f64) -> ParsedLog {
        let origin = self.first_frame_t().or_else(|| self.origin());
        let keep = |t: Option<f64>| match (origin, t) {
            (Some(o), Some(t)) => {
                let rel = t - o;
                rel >= from_s && rel < to_s
            }
            (None, _) => true,
            (Some(_), None) => false,
        };
        ParsedLog {
            frames: self.frames.iter().filter(|e| keep(e.t_s)).cloned().collect(),
            intervals: self.intervals.iter().filter(|e| keep(e.t_s)).cloned().collect(),
            hitches: self.hitches.iter().filter(|e| keep(e.t_s)).cloned().collect(),
            memory: self.memory.iter().filter(|e| keep(e.t_s)).cloned().collect(),
            markers: self.markers.iter().filter(|e| keep(e.t_s)).cloned().collect(),
            lines_read: self.lines_read,
        }
    }

    fn origin(&self) -> Option<f64> {
        [
            self.frames.iter().find_map(|e| e.t_s),
            self.intervals.iter().find_map(|e| e.t_s),
            self.hitches.iter().find_map(|e| e.t_s),
            self.memory.iter().find_map(|e| e.t_s),
            self.markers.iter().find_map(|e| e.t_s),
        ]
        .into_iter()
        .flatten()
        .reduce(f64::min)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: &str = "2026-12-20T16:00:01.500000Z  INFO larp_gpu::host: 30.4 fps, 33.0 ms/frame (3.9 ms preparing: copies 0.4 ms 12.1 MB; 28.1 ms on the GPU; 0.2 ms copying back 1.0 MB), 8400 draws/frame; dropped per frame: 0 without a host pipeline (3 being made), 12 indirect executions";
    const INTERVALS: &str = "2026-12-20T16:00:05.000000Z  INFO larp_gpu::host: times between presents over 150 frames: shortest 28.0 ms, median 33.1, 95th percentile 38.2, 99th 45.0, longest 61.3; change from one to the next: median 1.2 ms, 95th percentile 5.0, largest 20.1; total interval 5000000 us";
    const HITCH: &str = "2026-12-20T16:00:06.000000Z  WARN larp_gpu::host: hitch: frame interval exceeded threshold dt_ms=81.4 present_ms=0.2 dlssfg_ms=0.0 prep_ms=12.5 pre_prep_ms=0.3 gpu_wait_ms=40.1 thin_wait_ms=0.0 reflex_ms=0.0 frame_wait_ms=0.0 heapfeed_ms=0.0 pso_wait_ms=0.0 residency_ms=1.1 copies_ms=3.2 copies_mb=44.10 copyback_ms=0.4 copyback_mb=2.00 draws=9100 making=0";
    const MEMORY: &str = "2026-12-20T16:00:10.000000Z  INFO larp_gpu::hostmem: the layer's memory on the host device, MB: on the card 6000: ...; the system's count: the card's own memory in use 7100 of a budget of 11264, the PC's shared with the card in use 300 of 16000; on the card and in no pool";

    #[test]
    fn frame_line_fields() {
        let Some(LogEvent::Frame(f)) = parse_line(FRAME) else {
            panic!("not a frame line")
        };
        assert_eq!(f.fps, 30.4);
        assert_eq!(f.ms_per_frame, 33.0);
        assert_eq!(f.prep_ms, 3.9);
        assert_eq!(f.gpu_wait_ms, 28.1);
        assert_eq!(f.draws, 8400.0);
        assert_eq!(f.making, 3);
        assert!(f.t_s.is_some());
    }

    #[test]
    fn interval_line_fields() {
        let Some(LogEvent::Intervals(i)) = parse_line(INTERVALS) else {
            panic!()
        };
        assert_eq!(i.frames, 150);
        assert_eq!(i.p99_ms, 45.0);
        assert_eq!(i.total_us, 5_000_000);
    }

    #[test]
    fn hitch_line_fields() {
        let Some(LogEvent::Hitch(h)) = parse_line(HITCH) else {
            panic!()
        };
        assert_eq!(h.dt_ms, 81.4);
        assert_eq!(h.fields["gpu_wait_ms"], 40.1);
        assert_eq!(h.fields["draws"], 9100.0);
        assert_eq!(h.fields.len(), 18);
    }

    #[test]
    fn memory_line_fields() {
        let Some(LogEvent::Memory(m)) = parse_line(MEMORY) else {
            panic!()
        };
        assert_eq!(m.vram_used_mb, 7100.0);
        assert_eq!(m.vram_budget_mb, 11264.0);
        assert_eq!(m.shared_used_mb, Some(300.0));
    }

    #[test]
    fn ansi_and_missing_prefix_are_accepted() {
        let coloured = format!(
            "\x1b[2m2026-12-20T16:00:01Z\x1b[0m \x1b[32m INFO\x1b[0m {}",
            &FRAME[FRAME.find("30.4").unwrap()..]
        );
        assert!(matches!(parse_line(&coloured), Some(LogEvent::Frame(_))));
        let bare = &INTERVALS[INTERVALS.find("times").unwrap()..];
        let Some(LogEvent::Intervals(i)) = parse_line(bare) else {
            panic!()
        };
        assert_eq!(i.t_s, None);
    }

    #[test]
    fn unrelated_and_garbled_lines_are_ignored() {
        for line in [
            "",
            "cap 60 fps",
            "60.0 fps, 16.7 ms/frame (13.1 ms preparing)",
            "times between presents over 50 frames: median 21.0",
            "hitch: frame interval exceeded threshold present_ms=1.0",
        ] {
            assert_eq!(parse_line(line), None, "{line}");
        }
    }

    #[test]
    fn window_uses_first_timestamp_as_origin() {
        let text = [FRAME, INTERVALS, HITCH, MEMORY].join("\n");
        let log = ParsedLog::parse(&text);
        assert_eq!(log.frames.len(), 1);
        // The first frame line (16:00:01.5) is the origin.
        let w = log.window(3.0, 100.0);
        assert!(w.frames.is_empty());
        assert_eq!(w.intervals.len(), 1);
        assert_eq!(w.hitches.len(), 1);
        assert_eq!(w.memory.len(), 1);
    }

    #[test]
    fn markers() {
        let kind = |l: &str| match parse_line(l) {
            Some(LogEvent::Marker(m)) => Some(m.kind),
            _ => None,
        };
        assert_eq!(
            kind("2026-12-20T16:00:00Z  INFO larp: vodka build version=0.8.1 build=abc"),
            Some(MarkerKind::Build {
                version: "0.8.1".into()
            })
        );
        assert_eq!(
            kind("INFO larp_gpu::dlssfg: DLSS frame generation: running status=0x0 presented_each=2"),
            Some(MarkerKind::FrameGenerationRunning)
        );
        assert_eq!(
            kind("INFO larp_gpu::pipeline: pipelines: skipped prediction replay for lack of memory headroom"),
            Some(MarkerKind::Pipelines)
        );
        assert_eq!(
            kind("INFO larp_gpu::cardmem: card memory: streamed textures 2 levels below the title's choice"),
            Some(MarkerKind::MemoryPressure)
        );
        assert_eq!(
            kind("2026-12-20T16:00:00Z  WARN larp_gpu::x: shaders of ours: one did not compile: x"),
            Some(MarkerKind::Warning)
        );
        assert_eq!(kind("2026-12-20T16:00:00Z  INFO larp_gpu::x: something else"), None);
        let over = format!("{MEMORY}, as the card's use passes its budget");
        let Some(LogEvent::Memory(m)) = parse_line(&over) else {
            panic!()
        };
        assert!(m.over_budget);
    }

    #[test]
    fn arrival_time_fills_missing_stamps() {
        let mut log = ParsedLog::default();
        log.push_line_at(&FRAME[FRAME.find("30.4").unwrap()..], 12.5);
        log.push_line_at(FRAME, 99.0);
        assert_eq!(log.frames[0].t_s, Some(12.5));
        assert_ne!(log.frames[1].t_s, Some(99.0), "own stamp wins");
    }

    #[test]
    fn civil_days() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
    }
}
