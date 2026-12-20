//! Writing and reading run folders.
//!
//! A run folder holds:
//! - `run.json`: the [`RunReport`]
//! - `frames.csv`: PresentMon presents in the measurement window (if captured)
//! - `timeline.csv`: VODKA's per-second frame lines in the window
//! - `intervals.csv`: VODKA's 5-second present-interval summaries in the window
//! - `hitches.csv`: VODKA's hitch reports in the window
//! - `system.csv`: system counter samples in the window
//! - the raw inputs (`vodka.log`, `stdout.log`, `stderr.log`, `presentmon.csv`)
//!   and the run's isolated `data` folder
//!
//! Empty values in CSV mean "unavailable", never zero.

use crate::compare::Comparison;
use crate::ingest::presentmon::Capture;
use crate::ingest::vodka_log::ParsedLog;
use crate::report::RunReport;
use crate::sysmon::{FIELDS, SystemLog};
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

fn num(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x}"),
        _ => String::new(),
    }
}

fn opt_t(v: Option<f64>, origin: Option<f64>) -> String {
    num(v.zip(origin).map(|(t, o)| t - o).or(v))
}

/// Everything recorded for one run, already cut to the measurement window.
pub struct RunData<'a> {
    pub log: &'a ParsedLog,
    pub capture: Option<&'a Capture>,
    pub system: Option<&'a SystemLog>,
}

pub fn write_run(dir: &Path, report: &RunReport, data: &RunData) -> Result<()> {
    fs::create_dir_all(dir)?;
    let write = |name: &str, text: String| fs::write(dir.join(name), text).with_context(|| format!("writing {name}"));
    write("run.json", serde_json::to_string_pretty(report)? + "\n")?;

    let origin = data.log.frames.first().and_then(|f| f.t_s);
    let mut s = String::from(
        "t_s,fps,ms_per_frame,prep_ms,copies_ms,copies_mb,gpu_wait_ms,copyback_ms,copyback_mb,draws,dropped,making,indirect\n",
    );
    for f in &data.log.frames {
        let _ = writeln!(
            s,
            "{},{},{},{},{},{},{},{},{},{},{},{},{}",
            opt_t(f.t_s, origin),
            f.fps,
            f.ms_per_frame,
            f.prep_ms,
            f.copies_ms,
            f.copies_mb,
            f.gpu_wait_ms,
            f.copyback_ms,
            f.copyback_mb,
            f.draws,
            f.dropped,
            f.making,
            f.indirect
        );
    }
    write("timeline.csv", s)?;

    let mut s = String::from(
        "t_s,frames,shortest_ms,median_ms,p95_ms,p99_ms,longest_ms,step_median_ms,step_p95_ms,step_largest_ms,total_us\n",
    );
    for i in &data.log.intervals {
        let _ = writeln!(
            s,
            "{},{},{},{},{},{},{},{},{},{},{}",
            opt_t(i.t_s, origin),
            i.frames,
            i.shortest_ms,
            i.median_ms,
            i.p95_ms,
            i.p99_ms,
            i.longest_ms,
            i.step_median_ms,
            i.step_p95_ms,
            i.step_largest_ms,
            i.total_us
        );
    }
    write("intervals.csv", s)?;

    let keys: BTreeSet<&str> = data
        .log
        .hitches
        .iter()
        .flat_map(|h| h.fields.keys().map(String::as_str))
        .collect();
    let mut s = String::from("t_s");
    for k in &keys {
        s.push(',');
        s.push_str(k);
    }
    s.push('\n');
    for h in &data.log.hitches {
        s.push_str(&opt_t(h.t_s, origin));
        for k in &keys {
            s.push(',');
            s.push_str(&num(h.fields.get(*k).copied()));
        }
        s.push('\n');
    }
    write("hitches.csv", s)?;

    if let Some(c) = data.capture {
        let mut s = String::from("t_s,frame_ms,generated,dropped\n");
        for p in &c.presents {
            let _ = writeln!(
                s,
                "{},{},{},{}",
                p.t_s,
                p.frame_ms,
                u8::from(p.generated),
                u8::from(p.dropped)
            );
        }
        write("frames.csv", s)?;
    }

    if let Some(sys) = data.system {
        let mut s = String::from("t_s");
        for f in FIELDS {
            s.push(',');
            s.push_str(f);
        }
        s.push('\n');
        for sample in &sys.samples {
            s.push_str(&num(Some(sample.t_s)));
            for f in FIELDS {
                s.push(',');
                s.push_str(&num(sample.field(f)));
            }
            s.push('\n');
        }
        write("system.csv", s)?;
    }
    Ok(())
}

pub fn read_run(dir: &Path) -> Result<RunReport> {
    let path = if dir.is_file() {
        dir.to_path_buf()
    } else {
        dir.join("run.json")
    };
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let report: RunReport = serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    anyhow::ensure!(
        report.schema == crate::report::RUN_SCHEMA,
        "{} has schema {:?}, expected {}",
        path.display(),
        report.schema,
        crate::report::RUN_SCHEMA
    );
    Ok(report)
}

/// Find every `run.json` under `root` (one level of scenario folders and one of runs, or deeper).
pub fn find_runs(root: &Path) -> Result<Vec<std::path::PathBuf>> {
    let mut out = Vec::new();
    fn walk(dir: &Path, depth: u32, out: &mut Vec<std::path::PathBuf>) -> Result<()> {
        if dir.join("run.json").is_file() {
            out.push(dir.to_path_buf());
            return Ok(());
        }
        if depth == 0 {
            return Ok(());
        }
        let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != "data" {
                walk(&e.path(), depth - 1, out)?;
            }
        }
        Ok(())
    }
    walk(root, 3, &mut out)?;
    Ok(out)
}

pub fn write_compare(out: &Path, c: &Comparison) -> Result<()> {
    fs::create_dir_all(out)?;
    fs::write(out.join("compare.json"), serde_json::to_string_pretty(c)? + "\n")?;
    let mut s = String::from("candidate,metric,baseline_median,candidate_median,change,change_pct,separated,better\n");
    for (g, deltas) in &c.candidates {
        for d in deltas {
            let _ = writeln!(
                s,
                "{},{},{},{},{},{:.2},{},{}",
                g.label,
                d.metric,
                d.baseline,
                d.candidate,
                d.change,
                d.change_pct,
                d.separated,
                d.better.map_or(String::new(), |b| b.to_string())
            );
        }
    }
    fs::write(out.join("compare.csv"), s)?;
    Ok(())
}
