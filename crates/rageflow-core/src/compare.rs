//! Compare groups of runs (for example A = baseline, B = one changed switch).
//!
//! Only scored runs are used. Groups whose runs disagree on frame generation or
//! (unless told otherwise) on the scenario are refused, so native and generated
//! frame rates can never be compared as if they were the same thing.

use crate::report::RunReport;
use crate::stats::{Spread, spread};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const COMPARE_SCHEMA: &str = "rageflow.compare.v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroupSummary {
    pub label: String,
    /// The runtimes the group's scored runs used: `name version build`, or
    /// `unregistered` for runs started from a bare vodka.exe.
    #[serde(default)]
    pub runtimes: Vec<String>,
    pub runs: Vec<String>,
    pub skipped: Vec<String>,
    pub metrics: BTreeMap<String, Spread>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub metric: String,
    pub baseline: f64,
    pub candidate: f64,
    pub change: f64,
    pub change_pct: f64,
    /// True when the candidate's whole range lies outside the baseline's range
    /// in the better direction (a crude but honest separation test).
    pub separated: bool,
    pub better: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub schema: String,
    pub scenario: String,
    pub baseline: GroupSummary,
    pub candidates: Vec<(GroupSummary, Vec<Delta>)>,
    pub notes: Vec<String>,
}

/// Metric name and whether higher is better.
const METRICS: &[(&str, bool)] = &[
    ("avg_fps", true),
    ("p50_ms", false),
    ("p99_ms", false),
    ("p999_ms", false),
    ("low_1pct_fps", true),
    ("low_01pct_fps", true),
    ("hitches_per_min_50ms", false),
    ("hitches_per_min_100ms", false),
    ("vodka_prep_ms", false),
    ("vodka_gpu_wait_ms", false),
    ("vram_peak_mb", false),
    ("gpu_3d_process_pct", true),
    ("cpu_process_pct", false),
    ("vram_process_max_mib", false),
    ("disk_read_mib_s", false),
];

fn metric(r: &RunReport, name: &str) -> Option<f64> {
    let n = r.native.as_ref();
    match name {
        "avg_fps" => r.avg_fps(),
        "p50_ms" => n.map(|s| s.p50_ms),
        "p99_ms" => n.map(|s| s.p99_ms),
        "p999_ms" => n.map(|s| s.p999_ms),
        "low_1pct_fps" => n.and_then(|s| s.low_1pct_fps),
        "low_01pct_fps" => n.and_then(|s| s.low_01pct_fps),
        "hitches_per_min_50ms" => n.map(|s| s.hitches_per_min_50ms),
        "hitches_per_min_100ms" => n.map(|s| s.hitches_per_min_100ms),
        "vodka_prep_ms" => r.vodka.median_prep_ms,
        "vodka_gpu_wait_ms" => r.vodka.median_gpu_wait_ms,
        "vram_peak_mb" => r.vodka.vram_peak_used_mb,
        "gpu_3d_process_pct" => sys(r, "gpu_3d_process_pct", false),
        "cpu_process_pct" => sys(r, "cpu_process_pct", false),
        "vram_process_max_mib" => sys(r, "vram_process_mib", true),
        "disk_read_mib_s" => sys(r, "disk_read_mib_s", false),
        _ => None,
    }
}

fn sys(r: &RunReport, field: &str, max: bool) -> Option<f64> {
    let f = r.system.as_ref()?.fields.get(field)?;
    Some(if max { f.max } else { f.median })
}

fn summarize(label: &str, runs: &[&RunReport]) -> GroupSummary {
    let (scored, skipped): (Vec<&&RunReport>, Vec<&&RunReport>) = runs.iter().partition(|r| r.validity.scored);
    let mut metrics = BTreeMap::new();
    for (name, _) in METRICS {
        let vals: Vec<f64> = scored.iter().filter_map(|r| metric(r, name)).collect();
        if let Some(s) = spread(&vals) {
            metrics.insert((*name).to_owned(), s);
        }
    }
    let mut runtimes: Vec<String> = scored
        .iter()
        .map(|r| match &r.config.runtime {
            Some(rt) => format!(
                "{} {} {}",
                rt.name,
                rt.version.as_deref().unwrap_or("?"),
                rt.build_id.as_deref().unwrap_or("no-build-id")
            ),
            None => "unregistered".into(),
        })
        .collect();
    runtimes.sort();
    runtimes.dedup();
    GroupSummary {
        label: label.to_owned(),
        runtimes,
        runs: scored.iter().map(|r| r.id.clone()).collect(),
        skipped: skipped
            .iter()
            .map(|r| format!("{}: {}", r.id, r.validity.reasons.join("; ")))
            .collect(),
        metrics,
    }
}

fn deltas(base: &GroupSummary, cand: &GroupSummary) -> Vec<Delta> {
    METRICS
        .iter()
        .filter_map(|(name, higher_better)| {
            let (b, c) = (base.metrics.get(*name)?, cand.metrics.get(*name)?);
            let change = c.median - b.median;
            let better = (change != 0.0).then_some((change > 0.0) == *higher_better);
            let separated = if *higher_better { c.min > b.max } else { c.max < b.min }
                || if *higher_better { c.max < b.min } else { c.min > b.max };
            Some(Delta {
                metric: (*name).to_owned(),
                baseline: b.median,
                candidate: c.median,
                change,
                change_pct: if b.median != 0.0 {
                    change / b.median.abs() * 100.0
                } else {
                    0.0
                },
                separated: separated && b.n >= 3 && c.n >= 3,
                better,
            })
        })
        .collect()
}

/// The runtime a run used, by name: what [`compare_by_runtime`] groups by.
pub fn runtime_key(r: &RunReport) -> String {
    r.config
        .runtime
        .as_ref()
        .map_or_else(|| "unregistered".to_owned(), |rt| rt.name.clone())
}

/// Compare runs grouped by the runtime they used (for example upstream VODKA
/// against VODKA-RAGEFLOW) instead of by label. `baseline` names a runtime.
/// Otherwise the same rules as [`compare`].
pub fn compare_by_runtime(runs: &[RunReport], baseline: &str) -> Result<Comparison> {
    let relabelled: Vec<RunReport> = runs
        .iter()
        .map(|r| {
            let mut r = r.clone();
            r.label = runtime_key(&r);
            r
        })
        .collect();
    let mut c = compare(&relabelled, baseline)?;
    let labels: std::collections::BTreeSet<&str> = runs.iter().map(|r| r.label.as_str()).collect();
    c.notes.insert(
        0,
        format!(
            "groups are runtimes, not labels (labels in these runs: {})",
            labels.into_iter().collect::<Vec<_>>().join(", ")
        ),
    );
    Ok(c)
}

/// Compare runs grouped by `label`. `baseline` names the reference group.
pub fn compare(runs: &[RunReport], baseline: &str) -> Result<Comparison> {
    let mut groups: BTreeMap<&str, Vec<&RunReport>> = BTreeMap::new();
    for r in runs {
        groups.entry(r.label.as_str()).or_default().push(r);
    }
    let Some(base_runs) = groups.get(baseline) else {
        bail!(
            "no runs labelled {baseline:?}; labels found: {:?}",
            groups.keys().collect::<Vec<_>>()
        );
    };
    let scenarios: std::collections::BTreeSet<&str> = runs.iter().map(|r| r.scenario.as_str()).collect();
    if scenarios.len() > 1 {
        bail!("runs come from different scenarios {scenarios:?}; compare one scenario at a time");
    }
    let fg: std::collections::BTreeSet<String> = runs
        .iter()
        .filter(|r| r.validity.scored)
        .map(|r| r.config.frame_generation.clone().unwrap_or_default())
        .collect();
    if fg.len() > 1 {
        bail!("scored runs differ in frame generation {fg:?}; native and generated frames are never compared");
    }
    let mut notes = Vec::new();
    let baseline_summary = summarize(baseline, base_runs);
    let mixed = |g: &GroupSummary, notes: &mut Vec<String>| {
        if g.runtimes.len() > 1 {
            notes.push(format!(
                "{}: runs used different runtimes ({}); a group should hold one build",
                g.label,
                g.runtimes.join(", ")
            ));
        }
    };
    mixed(&baseline_summary, &mut notes);
    let mut candidates = Vec::new();
    for (label, rs) in &groups {
        if *label == baseline {
            continue;
        }
        let s = summarize(label, rs);
        mixed(&s, &mut notes);
        if s.runtimes != baseline_summary.runtimes {
            notes.push(format!(
                "{label} ran {} and {baseline} ran {}: this compares runtimes",
                s.runtimes.join(", "),
                baseline_summary.runtimes.join(", ")
            ));
        }
        if s.runs.len() < 3 || baseline_summary.runs.len() < 3 {
            notes.push(format!(
                "{label}: {} scored runs against {} baseline runs; at least 3 each are needed before calling a change",
                s.runs.len(),
                baseline_summary.runs.len()
            ));
        }
        let d = deltas(&baseline_summary, &s);
        candidates.push((s, d));
    }
    Ok(Comparison {
        schema: COMPARE_SCHEMA.into(),
        scenario: scenarios.into_iter().next().unwrap_or_default().to_owned(),
        baseline: baseline_summary,
        candidates,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ingest::vodka_log::ParsedLog;
    use crate::report::{Inputs, RunConfig, build};

    fn run(label: &str, id: &str, fps: f64, fg: &str) -> RunReport {
        let ms = 1000.0 / fps;
        let text = format!(
            "times between presents over 300 frames: shortest {ms:.1} ms, median {ms:.1}, 95th percentile {ms:.1}, 99th {ms:.1}, longest {ms:.1}; change from one to the next: median 0.0 ms, 95th percentile 0.0, largest 0.0; total interval {} us\n\
             {fps:.1} fps, {ms:.1} ms/frame (4.0 ms preparing: copies 0.4 ms 12.0 MB; 20.0 ms on the GPU; 0.2 ms copying back 1.0 MB), 8000 draws/frame; dropped per frame: 0 without a host pipeline (0 being made), 10 indirect executions",
            (300.0 * ms * 1000.0) as u64
        );
        let log = ParsedLog::parse(&text);
        build(Inputs {
            id: id.into(),
            label: label.into(),
            scenario: "city".into(),
            repeat: 1,
            started_utc: None,
            config: RunConfig {
                frame_generation: Some(fg.into()),
                ..Default::default()
            },
            hardware: None,
            log: &log,
            capture: None,
            system: None,
            vodka_version: None,
            warnings: Vec::new(),
            exit: None,
            exited_early: false,
        })
    }

    #[test]
    fn separated_improvement() {
        let runs = vec![
            run("A", "a1", 30.0, "off"),
            run("A", "a2", 30.5, "off"),
            run("A", "a3", 29.8, "off"),
            run("B", "b1", 32.0, "off"),
            run("B", "b2", 32.4, "off"),
            run("B", "b3", 31.9, "off"),
        ];
        let c = compare(&runs, "A").unwrap();
        assert!(c.notes.is_empty(), "{:?}", c.notes);
        let (_, d) = &c.candidates[0];
        let fps = d.iter().find(|d| d.metric == "avg_fps").unwrap();
        assert!(fps.separated);
        assert_eq!(fps.better, Some(true));
        assert!((fps.change_pct - (32.0 - 30.0) / 30.0 * 100.0).abs() < 0.2);
    }

    #[test]
    fn runtime_comparison_is_named_and_mixed_groups_noted() {
        let rt = |name: &str, build: &str| crate::runtime::RuntimeRef {
            name: name.into(),
            flavor: crate::runtime::Flavor::Upstream,
            version: Some("0.8.1".into()),
            build_id: Some(build.into()),
            ownership: crate::runtime::Ownership::Registered,
        };
        let mut runs = vec![
            run("A", "a1", 30.0, "off"),
            run("A", "a2", 30.5, "off"),
            run("A", "a3", 29.8, "off"),
            run("B", "b1", 32.0, "off"),
            run("B", "b2", 32.4, "off"),
            run("B", "b3", 31.9, "off"),
        ];
        for r in &mut runs[..3] {
            r.config.runtime = Some(rt("upstream", "aaa"));
        }
        for r in &mut runs[3..] {
            r.config.runtime = Some(rt("rageflow", "bbb"));
        }
        let c = compare(&runs, "A").unwrap();
        assert_eq!(c.baseline.runtimes, vec!["upstream 0.8.1 aaa"]);
        assert!(
            c.notes.iter().any(|n| n.contains("this compares runtimes")),
            "{:?}",
            c.notes
        );
        let mut same_label = runs.clone();
        for r in &mut same_label {
            r.label = "A".into();
        }
        let by = compare_by_runtime(&same_label, "upstream").unwrap();
        assert_eq!(by.baseline.label, "upstream");
        assert_eq!(by.candidates[0].0.label, "rageflow");
        assert!(
            by.candidates[0]
                .1
                .iter()
                .any(|d| d.metric == "avg_fps" && d.better == Some(true))
        );
        assert!(by.notes[0].contains("groups are runtimes"));
        assert!(compare_by_runtime(&same_label, "nope").is_err());

        runs[5].config.runtime = Some(rt("rageflow", "ccc"));
        let c = compare(&runs, "A").unwrap();
        assert!(
            c.notes.iter().any(|n| n.contains("B: runs used different runtimes")),
            "{:?}",
            c.notes
        );
    }

    #[test]
    fn overlap_is_not_separated_and_few_runs_are_noted() {
        let runs = vec![
            run("A", "a1", 30.0, "off"),
            run("A", "a2", 31.0, "off"),
            run("B", "b1", 30.5, "off"),
        ];
        let c = compare(&runs, "A").unwrap();
        assert_eq!(c.notes.len(), 1);
        let fps = c.candidates[0].1.iter().find(|d| d.metric == "avg_fps").unwrap();
        assert!(!fps.separated);
    }

    #[test]
    fn refuses_mixed_frame_generation_and_unknown_baseline() {
        let mut fg = run("B", "b1", 60.0, "off");
        fg.config.frame_generation = Some("2x".into());
        fg.validity.scored = true; // even if someone forces it
        let runs = vec![run("A", "a1", 30.0, "off"), fg];
        assert!(compare(&runs, "A").is_err());
        assert!(compare(&[run("A", "a1", 30.0, "off")], "Z").is_err());
    }

    #[test]
    fn unscored_runs_are_listed_as_skipped() {
        let runs = vec![run("A", "a1", 30.0, "off"), run("A", "a2", 30.0, "2x")];
        let c = compare(&runs, "A").unwrap();
        assert_eq!(c.baseline.runs, vec!["a1"]);
        assert_eq!(c.baseline.skipped.len(), 1);
    }
}
