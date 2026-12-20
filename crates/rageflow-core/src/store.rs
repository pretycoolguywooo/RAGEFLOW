//! What the GUI keeps under RAGEFLOW's home, and how it reads run folders back.
//!
//! - `<home>/scenarios/<name>.toml`: saved benchmark scenarios (the same files
//!   `rageflow run` takes).
//! - `<home>/runs/<scenario>/<run id>/`: run folders ([`crate::export`]).
//!
//! Reading is all from files RAGEFLOW wrote. Figures shown in the GUI come from
//! `run.json` and the run's CSV files as written by the Core: nothing is
//! recomputed here except picking out columns for a graph.

use crate::compare::Comparison;
use crate::report::RunReport;
use crate::runtime::Home;
use crate::scenario::Scenario;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

pub fn scenarios_dir(home: &Home) -> PathBuf {
    home.root.join("scenarios")
}

pub fn runs_dir(home: &Home) -> PathBuf {
    home.root.join("runs")
}

fn scenario_path(home: &Home, name: &str) -> Result<PathBuf> {
    ensure!(
        !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "{name:?} is not a scenario name"
    );
    Ok(scenarios_dir(home).join(format!("{name}.toml")))
}

/// A saved scenario, or why its file could not be read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedScenario {
    pub name: String,
    pub path: PathBuf,
    pub scenario: Option<Scenario>,
    pub error: Option<String>,
}

pub fn list_scenarios(home: &Home) -> Result<Vec<SavedScenario>> {
    let dir = scenarios_dir(home);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for e in fs::read_dir(&dir)?.filter_map(|e| e.ok()) {
        let path = e.path();
        if path.extension().is_none_or(|x| x != "toml") {
            continue;
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let (scenario, error) = match Scenario::load(&path) {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        };
        out.push(SavedScenario {
            name,
            path,
            scenario,
            error,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Save a scenario as `<home>/scenarios/<name>.toml`, after checking it.
pub fn save_scenario(home: &Home, sc: &Scenario) -> Result<PathBuf> {
    sc.validate()?;
    let path = scenario_path(home, &sc.name)?;
    fs::create_dir_all(scenarios_dir(home))?;
    let text = toml::to_string_pretty(sc).context("writing the scenario")?;
    // Read it back before replacing anything, so a file is never saved that
    // `rageflow run` would refuse.
    Scenario::parse(&text)?;
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, format!("# RAGEFLOW scenario, saved by the RAGEFLOW app\n{text}"))?;
    fs::rename(&tmp, &path).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}

pub fn load_scenario(home: &Home, name: &str) -> Result<Scenario> {
    Scenario::load(&scenario_path(home, name)?)
}

pub fn delete_scenario(home: &Home, name: &str) -> Result<()> {
    let p = scenario_path(home, name)?;
    fs::remove_file(&p).with_context(|| format!("deleting {}", p.display()))
}

/// One completed run, for lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunSummary {
    pub dir: PathBuf,
    /// [`RunReport::avg_fps`]: PresentMon's native average, else VODKA's.
    pub avg_fps: Option<f64>,
    pub report: RunReport,
}

/// Run folders that could not be read, with the reason.
pub type Unreadable = Vec<(PathBuf, String)>;

/// Every readable run under `root`, newest first. Unreadable folders are
/// returned separately with the reason.
pub fn list_runs(root: &Path) -> Result<(Vec<RunSummary>, Unreadable)> {
    if !root.is_dir() {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut ok = Vec::new();
    let mut bad = Vec::new();
    for dir in crate::export::find_runs(root)? {
        match crate::export::read_run(&dir) {
            Ok(report) => ok.push(RunSummary {
                dir,
                avg_fps: report.avg_fps(),
                report,
            }),
            Err(e) => bad.push((dir, format!("{e:#}"))),
        }
    }
    ok.sort_by(|a, b| {
        b.report
            .started_utc
            .cmp(&a.report.started_utc)
            .then(b.report.id.cmp(&a.report.id))
    });
    Ok((ok, bad))
}

/// A run folder under `root`, refusing paths that lead elsewhere.
pub fn run_dir(root: &Path, dir: &Path) -> Result<PathBuf> {
    let (r, d) = (
        fs::canonicalize(root).with_context(|| format!("{} does not exist", root.display()))?,
        fs::canonicalize(dir).with_context(|| format!("{} does not exist", dir.display()))?,
    );
    ensure!(d.starts_with(&r), "{} is not a run folder of RAGEFLOW's", dir.display());
    ensure!(d.join("run.json").is_file(), "{} has no run.json", dir.display());
    Ok(d)
}

/// Frame times of one run for a graph: one point per present from PresentMon
/// when the run has `frames.csv`, else VODKA's once-a-second frame lines.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Series {
    /// `presentmon` or `vodka-log`; empty when the run has neither.
    pub source: String,
    pub t_s: Vec<f64>,
    pub frame_ms: Vec<f64>,
    /// VODKA's per-second fps (only from `timeline.csv`).
    pub fps_t_s: Vec<f64>,
    pub fps: Vec<f64>,
    /// System samples in the window: field name to (t, value) pairs.
    pub system: Vec<(String, Vec<(f64, f64)>)>,
}

fn csv_columns(text: &str, wanted: &[&str]) -> Vec<Vec<Option<f64>>> {
    let mut lines = text.lines();
    let header: Vec<&str> = lines.next().unwrap_or("").split(',').collect();
    let idx: Vec<Option<usize>> = wanted.iter().map(|w| header.iter().position(|h| h == w)).collect();
    let mut cols = vec![Vec::new(); wanted.len()];
    for l in lines {
        let cells: Vec<&str> = l.split(',').collect();
        for (c, i) in idx.iter().enumerate() {
            cols[c].push(
                i.and_then(|i| cells.get(i))
                    .and_then(|v| v.parse::<f64>().ok())
                    .filter(|v| v.is_finite()),
            );
        }
    }
    cols
}

/// Points to plot, at most `max_points` per line (evenly thinned, keeping the
/// slowest frame of each bucket so spikes stay visible).
pub fn read_series(dir: &Path, max_points: usize) -> Result<Series> {
    let max_points = max_points.max(10);
    let mut s = Series::default();
    let read = |name: &str| fs::read_to_string(dir.join(name)).ok();
    if let Some(t) = read("frames.csv") {
        let c = csv_columns(&t, &["t_s", "frame_ms", "generated"]);
        let pts: Vec<(f64, f64)> = c[0]
            .iter()
            .zip(&c[1])
            .zip(&c[2])
            .filter(|(_, g)| g.unwrap_or(0.0) == 0.0)
            .filter_map(|((t, f), _)| Some((((*t)?), (*f)?)))
            .collect();
        if !pts.is_empty() {
            s.source = "presentmon".into();
            let bucket = pts.len().div_ceil(max_points);
            for chunk in pts.chunks(bucket) {
                let worst = chunk
                    .iter()
                    .copied()
                    .fold((chunk[0].0, f64::MIN), |a, p| if p.1 > a.1 { p } else { a });
                s.t_s.push(worst.0);
                s.frame_ms.push(worst.1);
            }
        }
    }
    if let Some(t) = read("timeline.csv") {
        let c = csv_columns(&t, &["t_s", "fps", "ms_per_frame"]);
        for ((t, f), ms) in c[0].iter().zip(&c[1]).zip(&c[2]) {
            if let (Some(t), Some(f)) = (*t, *f) {
                s.fps_t_s.push(t);
                s.fps.push(f);
                if s.source != "presentmon"
                    && let Some(ms) = *ms
                {
                    s.t_s.push(t);
                    s.frame_ms.push(ms);
                }
            }
        }
        if s.source.is_empty() && !s.t_s.is_empty() {
            s.source = "vodka-log".into();
        }
    }
    if let Some(t) = read("system.csv") {
        let fields = crate::sysmon::FIELDS;
        let mut wanted = vec!["t_s"];
        wanted.extend_from_slice(fields);
        let c = csv_columns(&t, &wanted);
        for (k, f) in fields.iter().enumerate() {
            let pts: Vec<(f64, f64)> = c[0]
                .iter()
                .zip(&c[k + 1])
                .filter_map(|(t, v)| Some(((*t)?, (*v)?)))
                .collect();
            if !pts.is_empty() {
                s.system.push(((*f).to_owned(), pts));
            }
        }
    }
    Ok(s)
}

fn fmt(v: f64) -> String {
    if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}

/// A readable report of a comparison, as Markdown.
pub fn comparison_markdown(c: &Comparison, runs: &[RunReport]) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# RAGEFLOW comparison: {}\n", c.scenario);
    let _ = writeln!(
        s,
        "Written by RAGEFLOW {} on {}. Only scored runs count; each figure is the median over a group's runs.\n",
        env!("CARGO_PKG_VERSION"),
        crate::time::rfc3339(crate::time::now_secs())
    );
    let group = |s: &mut String, g: &crate::compare::GroupSummary, role: &str| {
        let _ = writeln!(
            s,
            "- **{}** ({role}): {} scored runs; runtimes: {}",
            g.label,
            g.runs.len(),
            if g.runtimes.is_empty() {
                "none".into()
            } else {
                g.runtimes.join(", ")
            }
        );
        for sk in &g.skipped {
            let _ = writeln!(s, "  - not scored: {sk}");
        }
    };
    let _ = writeln!(s, "## Groups\n");
    group(&mut s, &c.baseline, "baseline");
    for (g, _) in &c.candidates {
        group(&mut s, g, "candidate");
    }
    for (g, deltas) in &c.candidates {
        let _ = writeln!(s, "\n## {} vs {}\n", g.label, c.baseline.label);
        let _ = writeln!(s, "| Metric | {} | {} | Change | Verdict |", c.baseline.label, g.label);
        let _ = writeln!(s, "| --- | ---: | ---: | ---: | --- |");
        for d in deltas {
            let verdict = match (d.better, d.separated) {
                (Some(true), true) => "better, ranges separate",
                (Some(true), false) => "better, ranges overlap",
                (Some(false), true) => "worse, ranges separate",
                (Some(false), false) => "worse, ranges overlap",
                (None, _) => "same",
            };
            let _ = writeln!(
                s,
                "| {} | {} | {} | {:+.2}% | {verdict} |",
                d.metric,
                fmt(d.baseline),
                fmt(d.candidate),
                d.change_pct
            );
        }
    }
    if !c.notes.is_empty() {
        let _ = writeln!(s, "\n## Notes\n");
        for n in &c.notes {
            let _ = writeln!(s, "- {n}");
        }
    }
    let _ = writeln!(s, "\n## Runs\n");
    let _ = writeln!(s, "| Run | Group | Runtime | Scored | Avg fps | p99 ms | 1% low |");
    let _ = writeln!(s, "| --- | --- | --- | --- | ---: | ---: | ---: |");
    for r in runs {
        let o = |v: Option<f64>| v.map_or("unavailable".to_owned(), fmt);
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} | {} |",
            r.id,
            r.label,
            crate::compare::runtime_key(r),
            if r.validity.scored { "yes" } else { "no" },
            o(r.avg_fps()),
            o(r.native.as_ref().map(|n| n.p99_ms)),
            o(r.native.as_ref().and_then(|n| n.low_1pct_fps)),
        );
    }
    s
}

/// Write `compare.json`, `compare.csv` and `report.md` into `out`.
pub fn export_comparison(out: &Path, c: &Comparison, runs: &[RunReport]) -> Result<Vec<PathBuf>> {
    crate::export::write_compare(out, c)?;
    let md = out.join("report.md");
    fs::write(&md, comparison_markdown(c, runs)).with_context(|| format!("writing {}", md.display()))?;
    Ok(vec![out.join("compare.json"), out.join("compare.csv"), md])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    #[test]
    fn scenarios_round_trip() {
        let s = Scratch::new("store-scen");
        let home = Home::at(s.0.join("home"));
        let mut sc = Scenario::parse("name = 'city'\nruntime = 'upstream'\n[settings]\ntaa = '0'").unwrap();
        sc.repeats = 5;
        save_scenario(&home, &sc).unwrap();
        assert_eq!(load_scenario(&home, "city").unwrap(), sc);
        fs::write(scenarios_dir(&home).join("broken.toml"), "name = 1").unwrap();
        let list = list_scenarios(&home).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].error.is_some(), "broken listed with its error");
        assert_eq!(list[1].scenario.as_ref(), Some(&sc));
        assert!(load_scenario(&home, "../x").is_err());
        let mut bad = sc.clone();
        bad.repeats = 0;
        assert!(save_scenario(&home, &bad).is_err());
        delete_scenario(&home, "city").unwrap();
        assert!(load_scenario(&home, "city").is_err());
    }

    #[test]
    fn series_reads_presentmon_or_vodka_lines() {
        let s = Scratch::new("store-series");
        let d = s.0.join("run");
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join("timeline.csv"),
            "t_s,fps,ms_per_frame,prep_ms\n0,25,40,4\n1,26,38.5,4\n2,,,\n",
        )
        .unwrap();
        let v = read_series(&d, 100).unwrap();
        assert_eq!(v.source, "vodka-log");
        assert_eq!(v.frame_ms, vec![40.0, 38.5]);
        assert_eq!(v.fps, vec![25.0, 26.0]);
        let mut frames = String::from("t_s,frame_ms,generated,dropped\n");
        for i in 0..1000 {
            let ms = if i == 500 { 120.0 } else { 33.0 };
            let _ = writeln!(frames, "{},{ms},{},0", f64::from(i) * 0.033, u8::from(i == 10));
        }
        fs::write(d.join("frames.csv"), frames).unwrap();
        fs::write(
            d.join("system.csv"),
            "t_s,cpu_total_pct,vram_adapter_mib\n0,10,\n1,12,\n",
        )
        .unwrap();
        let v = read_series(&d, 100).unwrap();
        assert_eq!(v.source, "presentmon");
        assert!(v.frame_ms.len() <= 100);
        assert!(v.frame_ms.contains(&120.0), "the spike survives thinning");
        assert_eq!(
            v.system,
            vec![("cpu_total_pct".to_owned(), vec![(0.0, 10.0), (1.0, 12.0)])]
        );
    }

    #[test]
    fn run_dir_refuses_other_places() {
        let s = Scratch::new("store-rundir");
        let root = s.0.join("runs");
        let inside = root.join("city/run1");
        fs::create_dir_all(&inside).unwrap();
        fs::write(inside.join("run.json"), "{}").unwrap();
        let outside = s.0.join("elsewhere");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("run.json"), "{}").unwrap();
        assert!(run_dir(&root, &inside).is_ok());
        assert!(run_dir(&root, &outside).is_err());
        assert!(run_dir(&root, &root.join("city/run1/../../../elsewhere")).is_err());
    }
}
