//! Tauri commands: thin, checked wrappers over RAGEFLOW Core.
//!
//! Each command returns the Core's own types (as JSON) or an error as text.
//! Work that reads many files or starts a process runs on a blocking thread so
//! the window stays responsive. Nothing here writes outside what the Core
//! allows: RAGEFLOW's home, run folders, and folders the user picked for an
//! export.

use crate::bench::Snapshot;
use crate::state::AppState;
use rageflow_core::compare::{self, Comparison};
use rageflow_core::hwinfo::{self, HardwareInfo};
use rageflow_core::optimize::{self, Applied, Change, OptionState};
use rageflow_core::report::RunReport;
use rageflow_core::runtime::{self, Home, Inspection, Registry, RuntimeEntry, VerifyReport};
use rageflow_core::scenario::Scenario;
use rageflow_core::store::{self, RunSummary, SavedScenario, Series};
use rageflow_core::sysmon::{self, SystemSample};
use rageflow_core::{Measured, install, profile};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use tauri::{AppHandle, State};

type Res<T> = Result<T, String>;

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// Run `f` off the window's thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| format!("the task failed: {e}"))?
}

#[derive(Serialize)]
pub struct AppInfo {
    pub version: &'static str,
    pub home: Option<PathBuf>,
    pub home_error: Option<String>,
    pub runs_dir: Option<PathBuf>,
    pub windows: bool,
    /// Counters the dashboard cannot read on this PC, and why.
    pub monitor_unavailable: BTreeMap<String, String>,
}

#[tauri::command]
pub async fn app_info(state: State<'_, AppState>) -> Res<AppInfo> {
    let home = state.home.clone();
    let unavailable = blocking(|| Ok(sysmon::unavailable_now(None))).await?;
    Ok(AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        home: home.as_ref().ok().map(|h| h.root.clone()),
        home_error: home.as_ref().err().cloned(),
        runs_dir: home.as_ref().ok().map(store::runs_dir),
        windows: cfg!(windows),
        monitor_unavailable: unavailable,
    })
}

#[derive(Serialize)]
pub struct Hardware {
    pub info: HardwareInfo,
    /// How this PC differs from the RTX 3060 / 7800X3D / 32 GB target.
    pub target_notes: Vec<String>,
}

#[tauri::command]
pub async fn hardware(state: State<'_, AppState>, refresh: bool) -> Res<Hardware> {
    let cached = state.hardware.lock().ok().and_then(|h| h.clone());
    let info = match cached {
        Some(h) if !refresh => h,
        _ => {
            let h = blocking(|| Ok(hwinfo::detect())).await?;
            if let Ok(mut slot) = state.hardware.lock() {
                *slot = Some(h.clone());
            }
            h
        }
    };
    let target_notes = hwinfo::check_target(&info, &hwinfo::RTX3060_7800X3D);
    Ok(Hardware { info, target_notes })
}

#[derive(Serialize)]
pub struct MonitorHistory {
    pub paused: bool,
    pub samples: Vec<SystemSample>,
}

#[tauri::command]
pub fn monitor_history(state: State<'_, AppState>) -> MonitorHistory {
    MonitorHistory {
        paused: state.monitor.is_paused(),
        samples: state.monitor.history(),
    }
}

// ---------------------------------------------------------------- runtimes

#[tauri::command]
pub async fn runtimes(state: State<'_, AppState>) -> Res<Registry> {
    let home = state.home()?;
    blocking(move || Registry::load(&home).map_err(text)).await
}

#[tauri::command]
pub async fn inspect_runtime(path: PathBuf) -> Res<Inspection> {
    blocking(move || runtime::inspect(&path).map_err(text)).await
}

fn version_or_probe(given: Option<String>, root: &std::path::Path) -> Option<String> {
    given
        .filter(|v| !v.trim().is_empty())
        .or_else(|| match runtime::probe_version(&root.join(runtime::EXE)) {
            Measured::Value(v) => Some(v),
            Measured::Unavailable(_) => None,
        })
}

/// Register a folder (`copy = false`, RAGEFLOW only reads it) or copy it into
/// RAGEFLOW's own folder (`copy = true`).
#[tauri::command]
pub async fn add_runtime(
    state: State<'_, AppState>,
    name: String,
    path: PathBuf,
    version: Option<String>,
    copy: bool,
) -> Res<RuntimeEntry> {
    let home = state.home()?;
    blocking(move || {
        let root = runtime::inspect(&path).map_err(text)?.root;
        let v = version_or_probe(version, &root);
        if copy {
            runtime::install(&home, &name, &path, v)
        } else {
            runtime::add(&home, &name, &path, v)
        }
        .map_err(text)
    })
    .await
}

#[tauri::command]
pub async fn update_runtime(
    state: State<'_, AppState>,
    name: String,
    from: PathBuf,
    version: Option<String>,
) -> Res<RuntimeEntry> {
    let home = state.home()?;
    bench_idle(&state)?;
    blocking(move || {
        let root = runtime::inspect(&from).map_err(text)?.root;
        runtime::update(&home, &name, &from, version_or_probe(version, &root)).map_err(text)
    })
    .await
}

#[tauri::command]
pub async fn rollback_runtime(state: State<'_, AppState>, name: String) -> Res<RuntimeEntry> {
    let home = state.home()?;
    bench_idle(&state)?;
    blocking(move || runtime::rollback(&home, &name).map_err(text)).await
}

#[tauri::command]
pub async fn remove_runtime(state: State<'_, AppState>, name: String, delete_files: bool) -> Res<runtime::Removed> {
    let home = state.home()?;
    bench_idle(&state)?;
    blocking(move || runtime::remove(&home, &name, delete_files).map_err(text)).await
}

/// Check one runtime's files, or all of them with `name = None`.
#[tauri::command]
pub async fn verify_runtime(state: State<'_, AppState>, name: Option<String>) -> Res<Vec<VerifyReport>> {
    let home = state.home()?;
    blocking(move || {
        let reg = Registry::load(&home).map_err(text)?;
        let list: Vec<&RuntimeEntry> = match &name {
            Some(n) => vec![reg.require(n).map_err(text)?],
            None => reg.runtimes.iter().collect(),
        };
        list.into_iter().map(|e| runtime::verify(e).map_err(text)).collect()
    })
    .await
}

#[tauri::command]
pub async fn set_active_runtime(state: State<'_, AppState>, name: Option<String>) -> Res<Registry> {
    let home = state.home()?;
    blocking(move || runtime::set_active(&home, name.as_deref()).map_err(text)).await
}

fn bench_idle(state: &AppState) -> Res<()> {
    if state.bench.snapshot().running {
        Err("a benchmark is running; stop it first".into())
    } else {
        Ok(())
    }
}

// ---------------------------------------------------------------- profiles

#[tauri::command]
pub async fn profiles(state: State<'_, AppState>) -> Res<Vec<String>> {
    let home = state.home()?;
    blocking(move || profile::list(&home).map_err(text)).await
}

#[derive(Serialize)]
pub struct Candidate {
    pub path: PathBuf,
    pub found_under: String,
}

#[tauri::command]
pub async fn profile_candidates() -> Res<Vec<Candidate>> {
    blocking(|| {
        Ok(install::data_candidates(&install::system_env())
            .into_iter()
            .map(|c| Candidate {
                path: c.path,
                found_under: c.found_under,
            })
            .collect())
    })
    .await
}

/// Copy settings, bindings and saves from a VODKA data folder into a new
/// RAGEFLOW profile. The source is only read.
#[tauri::command]
pub async fn import_profile(
    state: State<'_, AppState>,
    name: String,
    from: Option<PathBuf>,
    bindings: Option<PathBuf>,
) -> Res<profile::NamedProfile> {
    let home = state.home()?;
    blocking(move || profile::import(&home, &name, from.as_deref(), bindings.as_deref()).map_err(text)).await
}

// ---------------------------------------------------------------- scenarios

#[tauri::command]
pub async fn scenarios(state: State<'_, AppState>) -> Res<Vec<SavedScenario>> {
    let home = state.home()?;
    blocking(move || store::list_scenarios(&home).map_err(text)).await
}

/// A scenario with RAGEFLOW's defaults, to fill in.
#[tauri::command]
pub fn new_scenario() -> Res<Scenario> {
    Scenario::parse("name = 'new-scenario'").map_err(text)
}

#[tauri::command]
pub async fn save_scenario(state: State<'_, AppState>, scenario: Scenario) -> Res<PathBuf> {
    let home = state.home()?;
    blocking(move || store::save_scenario(&home, &scenario).map_err(text)).await
}

#[tauri::command]
pub async fn delete_scenario(state: State<'_, AppState>, name: String) -> Res<()> {
    let home = state.home()?;
    blocking(move || store::delete_scenario(&home, &name).map_err(text)).await
}

// ---------------------------------------------------------------- benchmark

#[tauri::command]
pub fn start_benchmark(
    app: AppHandle,
    state: State<'_, AppState>,
    scenario: String,
    game_exe: Option<PathBuf>,
) -> Res<Snapshot> {
    let home = state.home()?;
    state.bench.start(app, home, scenario, game_exe)?;
    Ok(state.bench.snapshot())
}

#[tauri::command]
pub fn stop_benchmark(state: State<'_, AppState>) -> Snapshot {
    state.bench.request_stop();
    state.bench.snapshot()
}

#[tauri::command]
pub fn benchmark_state(state: State<'_, AppState>) -> Snapshot {
    state.bench.snapshot()
}

#[derive(Serialize)]
pub struct Runs {
    pub runs: Vec<RunSummary>,
    pub unreadable: Vec<(PathBuf, String)>,
}

#[tauri::command]
pub async fn runs(state: State<'_, AppState>) -> Res<Runs> {
    let home = state.home()?;
    blocking(move || {
        let (runs, unreadable) = store::list_runs(&store::runs_dir(&home)).map_err(text)?;
        Ok(Runs { runs, unreadable })
    })
    .await
}

fn run_dirs(home: &Home, dirs: &[PathBuf]) -> Res<Vec<PathBuf>> {
    let root = store::runs_dir(home);
    dirs.iter().map(|d| store::run_dir(&root, d).map_err(text)).collect()
}

#[tauri::command]
pub async fn run_series(state: State<'_, AppState>, dir: PathBuf) -> Res<Series> {
    let home = state.home()?;
    blocking(move || {
        let d = run_dirs(&home, &[dir])?.remove(0);
        store::read_series(&d, 1500).map_err(text)
    })
    .await
}

fn load_reports(home: &Home, dirs: &[PathBuf]) -> Res<Vec<RunReport>> {
    run_dirs(home, dirs)?
        .iter()
        .map(|d| rageflow_core::export::read_run(d).map_err(text))
        .collect()
}

fn do_compare(reports: &[RunReport], by_runtime: bool, baseline: &str) -> Res<Comparison> {
    if by_runtime {
        compare::compare_by_runtime(reports, baseline)
    } else {
        compare::compare(reports, baseline)
    }
    .map_err(text)
}

/// Compare chosen runs, grouped by label or by runtime.
#[tauri::command]
pub async fn compare_runs(
    state: State<'_, AppState>,
    dirs: Vec<PathBuf>,
    by_runtime: bool,
    baseline: String,
) -> Res<Comparison> {
    let home = state.home()?;
    blocking(move || do_compare(&load_reports(&home, &dirs)?, by_runtime, &baseline)).await
}

/// Write compare.json, compare.csv and report.md to a folder the user picked.
#[tauri::command]
pub async fn export_comparison(
    state: State<'_, AppState>,
    dirs: Vec<PathBuf>,
    by_runtime: bool,
    baseline: String,
    out: PathBuf,
) -> Res<Vec<PathBuf>> {
    let home = state.home()?;
    blocking(move || {
        let reports = load_reports(&home, &dirs)?;
        let c = do_compare(&reports, by_runtime, &baseline)?;
        store::export_comparison(&out, &c, &reports).map_err(text)
    })
    .await
}

// ---------------------------------------------------------------- optimization

#[tauri::command]
pub async fn options(state: State<'_, AppState>, profile: String) -> Res<Vec<OptionState>> {
    let home = state.home()?;
    blocking(move || optimize::current(&home, &profile).map_err(text)).await
}

/// Change options on a profile. Experimental options are only set when the
/// user confirmed them in the window (`confirm_experimental`); nothing is
/// ever applied without a request from the window.
#[tauri::command]
pub async fn apply_options(
    state: State<'_, AppState>,
    profile: String,
    changes: Vec<Change>,
    confirm_experimental: bool,
) -> Res<Applied> {
    let home = state.home()?;
    bench_idle(&state)?;
    blocking(move || optimize::apply(&home, &profile, &changes, confirm_experimental).map_err(text)).await
}

#[tauri::command]
pub async fn option_backups(state: State<'_, AppState>, profile: String) -> Res<Vec<String>> {
    let home = state.home()?;
    blocking(move || optimize::backups(&home, &profile).map_err(text)).await
}

#[tauri::command]
pub async fn restore_options(state: State<'_, AppState>, profile: String, backup: String) -> Res<String> {
    let home = state.home()?;
    bench_idle(&state)?;
    blocking(move || optimize::restore(&home, &profile, &backup).map_err(text)).await
}

/// Telemetry from a VODKA-RAGEFLOW game the app is following outside a benchmark.
#[tauri::command]
pub fn telemetry_state(state: State<'_, AppState>) -> crate::attach::AttachState {
    state.attach.state()
}

/// A finished run's telemetry, one entry per status record (at most 1500, evenly thinned).
#[derive(Serialize)]
pub struct RunTelemetry {
    pub available: bool,
    pub note: Option<String>,
    pub summary: Option<serde_json::Value>,
    pub updates: Vec<rageflow_core::telemetry::Update>,
}

#[tauri::command]
pub async fn run_telemetry(state: State<'_, AppState>, dir: PathBuf) -> Res<RunTelemetry> {
    let home = state.home()?;
    blocking(move || {
        let d = run_dirs(&home, &[dir])?.remove(0);
        let summary = std::fs::read(d.join(rageflow_core::telemetry::SUMMARY_JSON))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        if !d.join(rageflow_core::telemetry::STATUS_CSV).is_file() {
            return Ok(RunTelemetry {
                available: false,
                note: Some(if summary.is_some() {
                    "telemetry was asked for, but the runtime opened no channel".into()
                } else {
                    "this run has no VODKA-RAGEFLOW telemetry (stock VODKA, or telemetry was off)".into()
                }),
                summary,
                updates: Vec::new(),
            });
        }
        let mut updates = rageflow_core::telemetry::run_views(&d).map_err(text)?;
        if updates.len() > 1500 {
            let step = updates.len().div_ceil(1500);
            updates = updates.into_iter().step_by(step).collect();
        }
        Ok(RunTelemetry {
            available: true,
            note: None,
            summary,
            updates,
        })
    })
    .await
}

/// `vodka.exe rageflow-info` for a registered runtime.
#[tauri::command]
pub async fn rageflow_info(state: State<'_, AppState>, name: String) -> Res<Measured<runtime::RageflowInfo>> {
    let home = state.home()?;
    blocking(move || {
        let reg = Registry::load(&home).map_err(text)?;
        let entry = reg
            .runtimes
            .iter()
            .find(|r| r.name == name)
            .ok_or_else(|| format!("no runtime named {name}"))?;
        Ok(runtime::probe_rageflow_info(&entry.exe()))
    })
    .await
}
