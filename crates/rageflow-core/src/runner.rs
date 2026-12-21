//! Running VODKA for a benchmark, and analysing what it wrote.
//!
//! One run:
//! 1. Make a new run folder and an isolated data folder in it
//!    ([`crate::profile`]). The player's installation, data and saves are only read.
//! 2. Start `vodka.exe run <title> --execute --console <c>` from VODKA's own
//!    folder, as a separate process, with the launcher's runtime paths, the
//!    isolated `LARP_DATA_DIR`, logging to the run folder and frame generation
//!    off (unless the scenario allows it). Inherited `LARP_*` and `VKD3D_*`
//!    variables are cleared first so nothing leaks in.
//! 3. Read its output live, sample system counters, and optionally run PresentMon.
//! 4. Warm up from the first frame line, measure, then ask VODKA to close
//!    (WM_CLOSE to its windows on Windows) and end it if it does not.
//! 5. Cut everything to the measurement window, build the [`RunReport`] and
//!    write the run folder ([`crate::export`]).

use crate::export::{RunData, write_run};
use crate::ingest::presentmon::{self, Capture, ProcessFilter};
use crate::ingest::vodka_log::FrameLine;
use crate::ingest::vodka_log::ParsedLog;
use crate::install::VodkaInstall;
use crate::profile;
use crate::report::{self, RunConfig, RunReport};
use crate::runtime::{Check, Level, RuntimeEntry, RuntimeRef};
use crate::scenario::Scenario;
use crate::sysmon::{Sampler, SystemLog, SystemSample};
use crate::time;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Everything needed to start runs of one scenario.
#[derive(Debug, Clone)]
pub struct Plan {
    pub scenario: Scenario,
    pub program: PathBuf,
    /// Arguments before any per-run additions.
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    /// Environment for the child on top of the cleaned inherited one.
    pub env: BTreeMap<String, String>,
    pub source_data_dir: Option<PathBuf>,
    /// A bindings file to copy into each run (see [`profile`]).
    pub bindings_source: Option<PathBuf>,
    /// The shader cache given as `LARP_CACHE_DIR`; its `shaders` folder is
    /// created before each run, as VODKA's launcher does.
    pub cache_dir: Option<PathBuf>,
    /// The title executable, for the checks before each run. `None` skips them.
    pub title_exe: Option<PathBuf>,
    pub out_root: PathBuf,
    pub hardware: Option<serde_json::Value>,
    pub sample_every: Duration,
    pub vodka_exe: Option<PathBuf>,
    pub runtime: Option<RuntimeRef>,
    /// On Windows, start `vodka.exe` and PresentMon without a console window
    /// (`CREATE_NO_WINDOW`). The desktop app sets it, because a windowed app
    /// has no console for them to share; the command line leaves it off.
    pub hide_console: bool,
}

/// What RAGEFLOW starts: one runtime folder and the game it runs.
#[derive(Debug, Clone)]
pub struct Target {
    /// The runtime folder holding `vodka.exe`.
    pub root: PathBuf,
    pub game_dir: PathBuf,
    /// The shader cache for this runtime (RAGEFLOW's own unless the scenario names another).
    pub cache_dir: PathBuf,
    /// `None` uses `<root>/shader-replace`.
    pub shader_replace: Option<PathBuf>,
    pub runtime: Option<RuntimeRef>,
}

impl Target {
    pub fn exe(&self) -> PathBuf {
        self.root.join(crate::runtime::EXE)
    }

    pub fn from_entry(e: &RuntimeEntry, game_dir: PathBuf, cache_dir: PathBuf) -> Target {
        Target {
            root: e.root.clone(),
            game_dir,
            cache_dir,
            shader_replace: None,
            runtime: Some(e.reference()),
        }
    }

    /// A `vodka.exe` found by [`crate::install`], not registered as a runtime.
    pub fn from_install(install: &VodkaInstall, game_dir: PathBuf, cache_dir: PathBuf) -> Target {
        Target {
            root: install.dir.clone(),
            game_dir,
            cache_dir,
            shader_replace: install.shader_replace.clone(),
            runtime: None,
        }
    }
}

/// The environment VODKA's own launcher gives `vodka.exe` for Play with its
/// default settings (launcher `process/environment.rs`, v0.8.1), for one
/// runtime folder: runtime libraries beside `vodka.exe` (or in the game's
/// `bin` folder), the game, cache and replacement-shader folders, and the
/// launcher's fixed defaults. Settings the launcher passes only as
/// variables are given their default values, so a run starts the way Play
/// does; a scenario's `[env]` changes them for an experiment.
pub fn launch_env(t: &Target) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    let s = |p: &Path| p.display().to_string();
    let runtime = |name: &str, marker: &str| -> Option<PathBuf> {
        [t.root.join(name), t.game_dir.join("bin").join(name)]
            .into_iter()
            .find(|d| d.join(marker).is_file())
    };
    env.insert(
        "LARP_DLSS_PATH".into(),
        s(&runtime("dlss", "nvngx_dlss.dll").unwrap_or(t.root.join("dlss"))),
    );
    env.insert(
        "LARP_FSR_PATH".into(),
        s(&runtime("fsr", "amd_fidelityfx_loader_dx12.dll").unwrap_or(t.root.join("fsr"))),
    );
    env.insert(
        "LARP_XESS_PATH".into(),
        s(&runtime("xess", "libxess.dll")
            .or_else(|| runtime("xess", "libxess_fg.dll"))
            .unwrap_or(t.root.join("xess"))),
    );
    if let Some(d) = runtime("streamline", "sl.interposer.dll") {
        env.insert("LARP_STREAMLINE_DIR".into(), s(&d));
    }
    env.insert(
        "LARP_SHADER_REPLACE".into(),
        s(t.shader_replace.as_deref().unwrap_or(&t.root.join("shader-replace"))),
    );
    env.insert("LARP_GAME_DIR".into(), s(&t.game_dir));
    env.insert("LARP_CACHE_DIR".into(), s(&t.cache_dir));
    // The launcher's fixed values and defaults for variable-only settings.
    for (k, v) in [
        ("LARP_RT", "hardware"),
        ("LARP_ULTRAWIDE", "0"),
        ("LARP_LAZY_PIPELINES", "0"),
        ("LARP_PERF_OVERLAY", "0"),
    ] {
        env.insert(k.into(), v.into());
    }
    env
}

/// Variables RAGEFLOW sets for every run, on top of `base`, then the scenario's own.
pub fn run_env(
    base: &BTreeMap<String, String>,
    scenario: &Scenario,
    data_dir: &Path,
    bindings: &Path,
    log_file: &Path,
    telemetry: bool,
) -> BTreeMap<String, String> {
    let mut env = base.clone();
    env.insert("LARP_LOG".into(), "info".into());
    env.insert("NO_COLOR".into(), "1".into());
    env.insert("LARP_MEM_LOG".into(), "1".into());
    env.insert("LARP_HITCH_MS".into(), scenario.hitch_ms.to_string());
    if !scenario.allow_frame_generation {
        env.insert("LARP_FRAME_GENERATION".into(), "off".into());
    }
    if let Some(script) = &scenario.input_script {
        env.insert("LARP_INPUT_SCRIPT".into(), script.display().to_string());
    }
    // VODKA-RAGEFLOW's channel (stock VODKA ignores these variables).
    env.insert("LARP_RF_TELEMETRY".into(), if telemetry { "1" } else { "0" }.into());
    if telemetry && let Some(n) = scenario.telemetry_frame_every {
        env.insert("LARP_RF_TELEMETRY_FRAME_EVERY".into(), n.clamp(1, 1000).to_string());
    }
    for (k, v) in &scenario.env {
        env.insert(k.clone(), v.clone());
    }
    // Last, so nothing can redirect them.
    env.insert("LARP_DATA_DIR".into(), data_dir.display().to_string());
    env.insert("LARP_MNK_BINDINGS".into(), bindings.display().to_string());
    env.insert("LARP_LOG_FILE".into(), log_file.display().to_string());
    env
}

/// The `vodka.exe` arguments for Play, as VODKA's launcher builds them.
pub fn play_args(scenario: &Scenario, title_exe: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "run".into(),
        title_exe.as_os_str().to_owned(),
        "--execute".into(),
        "--console".into(),
        scenario.console.clone().into(),
    ];
    for (flag, v) in [
        ("--stream-budget", scenario.stream_budget_mb),
        ("--card-budget", scenario.card_budget_mb),
    ] {
        if let Some(v) = v {
            args.push(flag.into());
            args.push(v.to_string().into());
        }
    }
    args.push("--".into());
    if scenario.skip_intro {
        args.push("-skipToIIS".into());
    }
    args
}

/// Build a plan for one runtime and game.
pub fn plan(
    scenario: Scenario,
    target: &Target,
    source_data_dir: Option<PathBuf>,
    bindings_source: Option<PathBuf>,
    out_root: &Path,
    hardware: Option<serde_json::Value>,
) -> Result<Plan> {
    let title = target.game_dir.join(crate::install::TITLE_EXE);
    if !title.is_file() {
        bail!("the title executable {} does not exist", title.display());
    }
    let exe = target.exe();
    Ok(Plan {
        program: exe.clone(),
        args: play_args(&scenario, &title),
        cwd: target.root.clone(),
        env: launch_env(target),
        source_data_dir: if scenario.copy_player_data {
            source_data_dir
        } else {
            None
        },
        bindings_source: if scenario.copy_player_data {
            bindings_source
        } else {
            None
        },
        cache_dir: Some(target.cache_dir.clone()),
        title_exe: Some(title),
        out_root: out_root.to_path_buf(),
        hardware,
        sample_every: Duration::from_secs(1),
        vodka_exe: Some(exe),
        runtime: target.runtime.clone(),
        hide_console: false,
        scenario,
    })
}

impl Plan {
    /// Whether this run asks the runtime for its telemetry channel: the scenario's
    /// `telemetry` if set, otherwise on for a VODKA-RAGEFLOW runtime only.
    pub fn telemetry_wanted(&self) -> bool {
        self.scenario.telemetry.unwrap_or_else(|| {
            self.runtime
                .as_ref()
                .is_some_and(|r| r.flavor == crate::runtime::Flavor::VodkaRageflow)
        })
    }
}

/// Run the plan's checks; an error names every fatal one.
pub fn check(plan: &Plan) -> Result<Vec<Check>> {
    let Some(title) = &plan.title_exe else {
        return Ok(Vec::new());
    };
    let cache = plan.cache_dir.clone().unwrap_or_else(|| plan.out_root.clone());
    let checks = crate::runtime::preflight(&plan.cwd, title, &cache);
    let fatal: Vec<&str> = checks
        .iter()
        .filter(|c| c.level == Level::Fatal)
        .map(|c| c.text.as_str())
        .collect();
    if !fatal.is_empty() {
        bail!("vodka.exe was not started:\n- {}", fatal.join("\n- "));
    }
    Ok(checks)
}

#[derive(Debug)]
pub struct RunOutcome {
    pub dir: PathBuf,
    pub report: RunReport,
}

enum Line {
    Out(String, f64),
    Err(String, f64),
}

fn spawn_reader(r: impl std::io::Read + Send + 'static, tx: mpsc::Sender<Line>, t0: Instant, err: bool) {
    std::thread::spawn(move || {
        let mut r = BufReader::new(r);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match r.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf).trim_end_matches(['\r', '\n']).to_owned();
                    let t = t0.elapsed().as_secs_f64();
                    if tx
                        .send(if err { Line::Err(line, t) } else { Line::Out(line, t) })
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
    });
}

#[cfg(windows)]
fn ask_to_close(pid: u32) -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};
    use windows::core::BOOL;
    struct Ctx {
        pid: u32,
        posted: bool,
    }
    unsafe extern "system" fn each(hwnd: HWND, l: LPARAM) -> BOOL {
        // SAFETY: `l` is the address of the Ctx below, alive for the whole enumeration.
        let ctx = unsafe { &mut *(l.0 as *mut Ctx) };
        let mut owner = 0u32;
        // SAFETY: a window handle from EnumWindows.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        if owner == ctx.pid {
            // SAFETY: posting a close request to that process's own window.
            ctx.posted |= unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok();
        }
        BOOL(1)
    }
    let mut ctx = Ctx { pid, posted: false };
    // SAFETY: the callback only touches `ctx` during the call.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut ctx as *mut Ctx as isize)) };
    ctx.posted
}

#[cfg(not(windows))]
fn ask_to_close(_pid: u32) -> bool {
    false
}

/// Ask the child to close, wait up to `grace`, then end it. Returns how it ended.
fn stop(child: &mut Child, grace: Duration) -> String {
    if let Ok(Some(status)) = child.try_wait() {
        return format!("vodka.exe had already exited ({status})");
    }
    if ask_to_close(child.id()) {
        let until = Instant::now() + grace;
        while Instant::now() < until {
            if let Ok(Some(status)) = child.try_wait() {
                return format!("closed by RAGEFLOW's close request ({status})");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    let _ = child.kill();
    match child.wait() {
        Ok(status) => format!("ended by RAGEFLOW after the measurement ({status})"),
        Err(e) => format!("could not be waited for: {e}"),
    }
}

/// `CREATE_NO_WINDOW`, for [`Plan::hide_console`].
#[cfg(windows)]
fn no_window(c: &mut Command, hide: bool) {
    use std::os::windows::process::CommandExt;
    if hide {
        c.creation_flags(0x0800_0000);
    }
}

#[cfg(not(windows))]
fn no_window(_: &mut Command, _: bool) {}

fn spawn_presentmon(pm: &Path, pid: u32, out: &Path, extra: &[String], hide: bool) -> Result<Child> {
    let mut c = Command::new(pm);
    no_window(&mut c, hide);
    c.args(["--process_id", &pid.to_string(), "--output_file"])
        .arg(out)
        .args([
            "--terminate_on_proc_exit",
            "--stop_existing_session",
            "--session_name",
            &format!("RAGEFLOW_{pid}"),
        ])
        .args(extra)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    c.spawn()
        .with_context(|| format!("starting PresentMon at {}", pm.display()))
}

/// What a run collected, before analysis.
pub struct Collected {
    pub log: ParsedLog,
    pub system: SystemLog,
    pub capture: Option<std::result::Result<Capture, String>>,
    /// Runner-clock time of the first frame line.
    pub first_frame_at: Option<f64>,
    pub exit: String,
    pub exited_early: bool,
    pub warnings: Vec<String>,
}

/// Cut to the window and build the report. Shared by live runs and `analyze`.
pub struct Analysis {
    pub report: RunReport,
    pub log: ParsedLog,
    pub capture: Option<Capture>,
    pub system: Option<SystemLog>,
}

pub struct Meta {
    pub id: String,
    pub label: String,
    pub scenario: String,
    pub repeat: u32,
    pub started_utc: Option<String>,
    pub config: RunConfig,
    pub hardware: Option<serde_json::Value>,
}

pub fn analyze(c: Collected, meta: Meta) -> Analysis {
    let (warmup, measure) = (meta.config.warmup_s, meta.config.measure_s);
    let log = c.log.window(warmup, warmup + measure);
    let mut warnings = c.warnings;
    let fg_anywhere = c
        .log
        .count(&crate::ingest::vodka_log::MarkerKind::FrameGenerationRunning)
        > 0;
    let capture = match c.capture {
        Some(Ok(cap)) => Some(cap.window(warmup, warmup + measure)),
        Some(Err(e)) => {
            warnings.push(format!("PresentMon capture unusable: {e}"));
            None
        }
        None => None,
    };
    let system = c
        .first_frame_at
        .map(|t| c.system.window(t + warmup, t + warmup + measure));
    let mut report = report::build(report::Inputs {
        id: meta.id,
        label: meta.label,
        scenario: meta.scenario,
        repeat: meta.repeat,
        started_utc: meta.started_utc,
        config: meta.config,
        hardware: meta.hardware,
        log: &log,
        capture: capture.as_ref(),
        system: system.as_ref().map(SystemLog::summary),
        vodka_version: c.log.version().map(str::to_owned),
        exit: Some(c.exit),
        exited_early: c.exited_early,
        warnings,
    });
    // Frame generation reported at any point of the run (VODKA repeats the
    // line every 10 s, but the first one can fall before the window).
    if fg_anywhere && !report.vodka.frame_generation_seen {
        report.vodka.frame_generation_seen = true;
        report
            .validity
            .reasons
            .push("VODKA reported frame generation running during the run: not a native-frame run".into());
        report.validity.scored = false;
    }
    // Coverage: VODKA prints a frame line about once a second.
    let lines = log.frames.len() as f64;
    if !report
        .validity
        .reasons
        .iter()
        .any(|r| r.contains("no VODKA frame lines"))
        && lines < measure * 0.8
    {
        report.validity.reasons.push(format!(
            "only {lines:.0} frame lines in a {measure:.0} s window: the run did not cover the measurement"
        ));
        report.validity.scored = false;
    }
    Analysis {
        report,
        log,
        capture,
        system,
    }
}

fn frame_generation_setting(env: &BTreeMap<String, String>, settings: &BTreeMap<String, String>) -> Option<String> {
    env.get("LARP_FRAME_GENERATION")
        .or_else(|| settings.get("frame_generation"))
        .cloned()
}

/// Where a live run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// `vodka.exe` started; waiting for its first frame line.
    Starting,
    WarmingUp,
    Measuring,
    /// Closing `vodka.exe` and analysing.
    Finishing,
}

/// Where a live run is, about twice a second.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Status {
    pub phase: Phase,
    /// Seconds since `vodka.exe` started.
    pub elapsed_s: f64,
    /// Seconds into the current phase, and its length (`None` while starting,
    /// because the first frame can take minutes on a cold cache).
    pub phase_elapsed_s: f64,
    pub phase_total_s: Option<f64>,
}

/// Receives what a run sees while it goes. Every method has a default that
/// ignores it, so a caller implements only what it shows.
pub trait Observer {
    /// A line of plain progress text.
    fn progress(&mut self, _message: &str) {}
    fn status(&mut self, _status: &Status) {}
    /// A VODKA-RAGEFLOW telemetry update, one per status record (about once a second).
    fn telemetry(&mut self, _update: &crate::telemetry::Update) {}
    /// VODKA's once-a-second frame line, as parsed (times are seconds since start).
    fn frame(&mut self, _frame: &FrameLine) {}
    /// A system counter sample, as taken (about once a second).
    fn system(&mut self, _sample: &SystemSample) {}
}

struct ProgressOnly<'a>(&'a mut dyn FnMut(&str));

impl Observer for ProgressOnly<'_> {
    fn progress(&mut self, message: &str) {
        (self.0)(message)
    }
}

/// Run the scenario once and write its run folder.
pub fn run_once(plan: &Plan, repeat: u32, progress: &mut dyn FnMut(&str)) -> Result<RunOutcome> {
    run_once_observed(plan, repeat, &mut ProgressOnly(progress), &AtomicBool::new(false))
}

/// [`run_once`] with a live view and a stop request. Setting `stop` ends the
/// run early: `vodka.exe` is closed as usual, the run folder is still
/// written, and the run is never scored.
pub fn run_once_observed(
    plan: &Plan,
    repeat: u32,
    obs: &mut dyn Observer,
    stop_req: &AtomicBool,
) -> Result<RunOutcome> {
    let sc = &plan.scenario;
    let started = time::now_secs();
    let id = format!("{}-{}-{}-r{repeat}", sc.name, sc.label, time::compact(started));
    let dir = plan.out_root.join(&sc.name).join(&id);
    let checks = check(plan)?;
    // Held for the whole run when the folder has VODKA's own launcher lock.
    let _lease = crate::runtime::lease(&plan.cwd)?;
    if let Some(cache) = &plan.cache_dir {
        let shaders = cache.join("shaders");
        std::fs::create_dir_all(&shaders)
            .with_context(|| format!("creating the shader cache {}", shaders.display()))?;
    }
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let prof = profile::prepare(
        &dir,
        plan.source_data_dir.as_deref(),
        plan.bindings_source.as_deref(),
        &sc.settings,
    )?;
    let mut warnings: Vec<String> = checks
        .iter()
        .filter(|c| c.level == Level::Warn)
        .map(|c| c.text.clone())
        .collect();
    if plan.source_data_dir.is_none() {
        warnings.push("no source data folder: the run started from VODKA's default settings and no save".into());
    }
    let log_file = dir.join("vodka.log");
    let telemetry = plan.telemetry_wanted();
    let env = run_env(&plan.env, sc, &prof.data_dir, &prof.bindings_file, &log_file, telemetry);

    let mut cmd = Command::new(&plan.program);
    no_window(&mut cmd, plan.hide_console);
    cmd.args(&plan.args)
        .current_dir(&plan.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, _) in std::env::vars_os() {
        let upper = k.to_string_lossy().to_ascii_uppercase();
        if upper.starts_with("LARP_") || upper.starts_with("VKD3D_") || upper.starts_with("DARNER_") {
            cmd.env_remove(&k);
        }
    }
    cmd.envs(&env);
    std::fs::write(
        dir.join("launch.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "program": plan.program, "args": plan.args.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>(),
            "cwd": plan.cwd, "env": env, "profile": prof, "runtime": plan.runtime, "checks": checks,
        }))? + "\n",
    )?;

    obs.progress(&format!("starting {} (run {repeat})", plan.program.display()));
    let t0 = Instant::now();
    let mut child = cmd
        .spawn()
        .with_context(|| format!("starting {}", plan.program.display()))?;
    let pid = child.id();
    let (tx, rx) = mpsc::channel();
    spawn_reader(child.stdout.take().unwrap(), tx.clone(), t0, false);
    spawn_reader(child.stderr.take().unwrap(), tx, t0, true);
    let (live_tx, live_rx) = mpsc::channel();
    let sampler = Sampler::start_live(Some(pid), t0, plan.sample_every, Some(live_tx));
    let (tele_tx, tele_rx) = mpsc::channel();
    let collector = telemetry.then(|| crate::telemetry::Collector::start(pid, dir.clone(), t0, Some(tele_tx)));
    let pm_path = dir.join("presentmon.csv");
    let mut pm = match &sc.presentmon {
        Some(p) => match spawn_presentmon(p, pid, &pm_path, &sc.presentmon_args, plan.hide_console) {
            Ok(c) => Some(c),
            Err(e) => {
                warnings.push(format!("{e:#}"));
                None
            }
        },
        None => None,
    };
    if sc.presentmon.is_none() {
        warnings.push("no PresentMon: frame times come from VODKA's 5-second summaries; 1%/0.1% lows and exact percentiles are unavailable".into());
    }

    let mut out_log = std::fs::File::create(dir.join("stdout.log"))?;
    let mut err_log = std::fs::File::create(dir.join("stderr.log"))?;
    let mut log = ParsedLog::default();
    let mut first_frame_at: Option<f64> = None;
    let end_after = sc.warmup_s + sc.measure_s + 1.5;
    let mut exited_early = false;
    let mut exit: Option<String> = None;
    let mut announced = false;
    let mut stopped_by_user = false;
    let mut last_status = f64::NEG_INFINITY;
    loop {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                let (l, t, f) = match line {
                    Line::Out(l, t) => (l, t, &mut out_log),
                    Line::Err(l, t) => (l, t, &mut err_log),
                };
                let _ = writeln!(f, "{l}");
                let frames_before = log.frames.len();
                log.push_line_at(&l, t);
                if log.frames.len() > frames_before
                    && let Some(f) = log.frames.last()
                {
                    obs.frame(f);
                }
                if first_frame_at.is_none() && log.frames.len() > frames_before {
                    first_frame_at = Some(t);
                    obs.progress(&format!(
                        "first frame after {t:.0} s; warming up for {:.0} s",
                        sc.warmup_s
                    ));
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                // Both pipes closed: the child is ending.
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        while let Ok(sample) = live_rx.try_recv() {
            obs.system(&sample);
        }
        while let Ok(update) = tele_rx.try_recv() {
            obs.telemetry(&update);
        }
        let now = t0.elapsed().as_secs_f64();
        if now - last_status >= 0.5 {
            last_status = now;
            obs.status(&match first_frame_at {
                None => Status {
                    phase: Phase::Starting,
                    elapsed_s: now,
                    phase_elapsed_s: now,
                    phase_total_s: None,
                },
                Some(f) if now < f + sc.warmup_s => Status {
                    phase: Phase::WarmingUp,
                    elapsed_s: now,
                    phase_elapsed_s: now - f,
                    phase_total_s: Some(sc.warmup_s),
                },
                Some(f) => Status {
                    phase: Phase::Measuring,
                    elapsed_s: now,
                    phase_elapsed_s: (now - f - sc.warmup_s).min(sc.measure_s),
                    phase_total_s: Some(sc.measure_s),
                },
            });
        }
        if stop_req.load(Ordering::Relaxed) {
            stopped_by_user = true;
            exit = Some("stopped from RAGEFLOW before the measurement finished".into());
            break;
        }
        if let Some(f) = first_frame_at {
            if !announced && now >= f + sc.warmup_s {
                announced = true;
                obs.progress(&format!("measuring for {:.0} s", sc.measure_s));
            }
            if now >= f + end_after {
                break;
            }
        } else if now >= sc.startup_timeout_s {
            exit = Some(format!("no frame line within {:.0} s; stopped", sc.startup_timeout_s));
            break;
        }
        if let Ok(Some(status)) = child.try_wait() {
            // Drain what is left in the pipes.
            while let Ok(line) = rx.recv_timeout(Duration::from_millis(300)) {
                let (Line::Out(l, t) | Line::Err(l, t)) = line;
                log.push_line_at(&l, t);
            }
            exited_early = true;
            exit = Some(format!("vodka.exe exited by itself ({status})"));
            break;
        }
    }
    obs.status(&Status {
        phase: Phase::Finishing,
        elapsed_s: t0.elapsed().as_secs_f64(),
        phase_elapsed_s: 0.0,
        phase_total_s: None,
    });
    obs.progress("closing vodka.exe");
    let stopped = stop(&mut child, Duration::from_secs_f64(sc.stop_grace_s));
    let exit = exit.map_or(stopped.clone(), |e| format!("{e}; {stopped}"));
    while let Ok(line) = rx.recv_timeout(Duration::from_millis(300)) {
        let (Line::Out(l, t) | Line::Err(l, t)) = line;
        log.push_line_at(&l, t);
    }
    let system = sampler.stop();
    if let Some(c) = collector {
        let t = c.finish();
        while let Ok(update) = tele_rx.try_recv() {
            obs.telemetry(&update);
        }
        if !t.attached {
            warnings.push(format!(
                "telemetry was asked for but no VODKA-RAGEFLOW channel appeared ({}); this runtime may be stock VODKA",
                t.error.as_deref().unwrap_or("unknown reason")
            ));
        } else if t.lost_frames > 0 || t.lost_statuses > 0 {
            warnings.push(format!(
                "telemetry lost {} frame and {} status records (the reader fell behind)",
                t.lost_frames, t.lost_statuses
            ));
        }
    }
    let capture = if let Some(mut p) = pm.take() {
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until && matches!(p.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = p.kill();
        let _ = p.wait();
        Some(
            std::fs::read(&pm_path)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .map_err(|e| format!("no PresentMon output ({e})"))
                .and_then(|t| presentmon::parse(&t, &ProcessFilter::Pid(pid)).map_err(|e| e.to_string())),
        )
    } else {
        None
    };
    if log.is_empty() {
        warnings.push("vodka.exe printed nothing RAGEFLOW recognises; see stdout.log and stderr.log".into());
    }

    let config = RunConfig {
        vodka_exe: plan.vodka_exe.as_ref().map(|p| p.display().to_string()),
        runtime: plan.runtime.clone(),
        console: Some(sc.console.clone()),
        env: sc.env.clone(),
        settings_overrides: sc.settings.clone(),
        settings_id: Some(prof.settings_id.clone()),
        frame_generation: frame_generation_setting(&env, &prof.settings),
        upscaler: env
            .get("LARP_UPSCALER")
            .or_else(|| prof.settings.get("upscaler"))
            .cloned(),
        warmup_s: sc.warmup_s,
        measure_s: sc.measure_s,
    };
    let collected = Collected {
        log,
        system,
        capture,
        first_frame_at,
        exit,
        exited_early,
        warnings,
    };
    let mut a = analyze(
        collected,
        Meta {
            id,
            label: sc.label.clone(),
            scenario: sc.name.clone(),
            repeat,
            started_utc: Some(time::rfc3339(started)),
            config,
            hardware: plan.hardware.clone(),
        },
    );
    if stopped_by_user {
        a.report.validity.scored = false;
        a.report
            .validity
            .reasons
            .insert(0, "stopped before the measurement finished".into());
    }
    write_run(
        &dir,
        &a.report,
        &RunData {
            log: &a.log,
            capture: a.capture.as_ref(),
            system: a.system.as_ref(),
        },
    )?;
    Ok(RunOutcome { dir, report: a.report })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    /// When this variable is set, the test below acts as a fake vodka.exe.
    const FAKE: &str = "RAGEFLOW_FAKE_VODKA";

    #[test]
    fn fake_vodka_child() {
        let Ok(mode) = std::env::var(FAKE) else {
            return;
        };
        let mut out = std::io::stdout();
        let data = std::env::var("LARP_DATA_DIR").unwrap_or_default();
        let fg = std::env::var("LARP_FRAME_GENERATION").unwrap_or_default();
        let leaked = std::env::var("LARP_SHOULD_NOT_LEAK").is_ok();
        println!("vodka build version=9.9.9 build=test");
        println!("fake: data={data} fg={fg} leaked={leaked}");
        if mode == "crash" {
            std::process::exit(3);
        }
        for sec in 0..60 {
            println!(
                "25.0 fps, 40.0 ms/frame (4.0 ms preparing: copies 0.4 ms 10.0 MB; 33.0 ms on the GPU; 0.1 ms copying back 0.5 MB), 9000 draws/frame; dropped per frame: 0 without a host pipeline (0 being made), 10 indirect executions"
            );
            if sec % 2 == 1 {
                println!(
                    "times between presents over 50 frames: shortest 38.0 ms, median 40.0, 95th percentile 44.0, 99th 50.0, longest 60.0; change from one to the next: median 1.0 ms, 95th percentile 3.0, largest 8.0; total interval 2000000 us"
                );
            }
            eprintln!(
                " WARN larp_gpu::host: hitch: frame interval exceeded threshold dt_ms=66.0 present_ms=0.1 prep_ms=5.0 gpu_wait_ms=50.0 draws=9000 making=0"
            );
            let _ = out.flush();
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn fake_plan(root: &Path, mode: &str, warmup: f64, measure: f64) -> Plan {
        let exe = std::env::current_exe().unwrap();
        let mut sc = Scenario::parse("name = 'fake'\nlabel = 'A'").unwrap();
        sc.warmup_s = warmup;
        sc.measure_s = measure;
        sc.startup_timeout_s = 20.0;
        sc.stop_grace_s = 0.0;
        sc.settings.insert("taa".into(), "0".into());
        let mut env = BTreeMap::new();
        env.insert(FAKE.into(), mode.into());
        Plan {
            scenario: sc,
            program: exe,
            args: vec![
                "--exact".into(),
                "runner::tests::fake_vodka_child".into(),
                "--nocapture".into(),
                "--test-threads=1".into(),
            ],
            cwd: root.to_path_buf(),
            env,
            source_data_dir: None,
            bindings_source: None,
            cache_dir: None,
            title_exe: None,
            out_root: root.join("runs"),
            hardware: None,
            sample_every: Duration::from_millis(200),
            vodka_exe: None,
            runtime: None,
            hide_console: true,
        }
    }

    #[test]
    fn telemetry_is_on_for_vodka_rageflow_runtimes_only_unless_set() {
        use crate::runtime::{Flavor, Ownership, RuntimeRef};
        let root = std::env::temp_dir();
        let mut p = fake_plan(&root, "ok", 0.0, 0.0);
        assert!(!p.telemetry_wanted(), "no runtime: off");
        let rt = |flavor| RuntimeRef {
            name: "x".into(),
            flavor,
            version: None,
            build_id: None,
            ownership: Ownership::Registered,
        };
        p.runtime = Some(rt(Flavor::Upstream));
        assert!(!p.telemetry_wanted());
        p.runtime = Some(rt(Flavor::VodkaRageflow));
        assert!(p.telemetry_wanted());
        p.scenario.telemetry = Some(false);
        assert!(!p.telemetry_wanted(), "the scenario's off wins");
        p.runtime = Some(rt(Flavor::Upstream));
        p.scenario.telemetry = Some(true);
        assert!(p.telemetry_wanted());
        let mut sc = Scenario::parse("name = 'x'\ntelemetry_frame_every = 5000").unwrap();
        let on = run_env(
            &BTreeMap::new(),
            &sc,
            Path::new("d"),
            Path::new("b"),
            Path::new("l"),
            true,
        );
        assert_eq!(
            (
                on["LARP_RF_TELEMETRY"].as_str(),
                on["LARP_RF_TELEMETRY_FRAME_EVERY"].as_str()
            ),
            ("1", "1000")
        );
        sc.telemetry_frame_every = None;
        let off = run_env(
            &BTreeMap::new(),
            &sc,
            Path::new("d"),
            Path::new("b"),
            Path::new("l"),
            false,
        );
        assert_eq!(off["LARP_RF_TELEMETRY"], "0");
        assert!(!off.contains_key("LARP_RF_TELEMETRY_FRAME_EVERY"));
    }

    #[test]
    fn env_is_isolated_and_native_by_default() {
        let sc = Scenario::parse("name = 'x'\n[env]\nLARP_RT_SCOPED_BARRIERS = '1'").unwrap();
        let base = BTreeMap::from([("LARP_CACHE_DIR".to_owned(), "C:/cache".to_owned())]);
        let env = run_env(
            &base,
            &sc,
            Path::new("D:/run/data"),
            Path::new("D:/run/data/bindings.ini"),
            Path::new("D:/run/vodka.log"),
            false,
        );
        assert_eq!(env["LARP_DATA_DIR"], "D:/run/data");
        assert_eq!(env["LARP_MNK_BINDINGS"], "D:/run/data/bindings.ini");
        assert_eq!(env["LARP_FRAME_GENERATION"], "off");
        assert_eq!(env["LARP_RT_SCOPED_BARRIERS"], "1");
        assert_eq!(env["LARP_CACHE_DIR"], "C:/cache");
        assert_eq!(env["LARP_HITCH_MS"], "50");
        assert!(
            !env.contains_key("LARP_EVIDENCE_TELEMETRY"),
            "needs a release inventory; never on by default"
        );
    }

    #[test]
    fn runs_a_fake_vodka_end_to_end() {
        let s = Scratch::new("runner");
        // SAFETY: tests in this module that read this variable run the child separately.
        unsafe { std::env::set_var("LARP_SHOULD_NOT_LEAK", "1") };
        let plan = fake_plan(&s.0, "run", 1.0, 3.0);
        let out = run_once(&plan, 1, &mut |_| {}).unwrap();
        let r = &out.report;
        let stdout = std::fs::read_to_string(out.dir.join("stdout.log")).unwrap();
        assert!(stdout.contains("fg=off"), "{stdout}");
        assert!(
            stdout.contains("leaked=false"),
            "inherited LARP_* must be cleared: {stdout}"
        );
        assert!(stdout.contains(&out.dir.join("data").display().to_string()));
        assert_eq!(r.vodka_version.as_deref(), Some("9.9.9"));
        assert_eq!(r.config.settings_overrides["taa"], "0");
        assert!(r.vodka.frame_lines > 0);
        assert!(r.vodka.hitches > 0);
        assert_eq!(r.bound.bound, crate::report::Bound::Gpu);
        for f in [
            "run.json",
            "timeline.csv",
            "intervals.csv",
            "hitches.csv",
            "system.csv",
            "launch.json",
            "stderr.log",
        ] {
            assert!(out.dir.join(f).is_file(), "{f} missing");
        }
        let back = crate::export::read_run(&out.dir).unwrap();
        assert_eq!(&back, r);
        assert!(r.exit.as_deref().unwrap().contains("RAGEFLOW"), "{:?}", r.exit);
    }

    #[test]
    fn a_crashing_vodka_is_reported_not_scored() {
        let s = Scratch::new("runner-crash");
        let plan = fake_plan(&s.0, "crash", 1.0, 10.0);
        let out = run_once(&plan, 1, &mut |_| {}).unwrap();
        assert!(!out.report.validity.scored);
        assert!(
            out.report
                .validity
                .reasons
                .iter()
                .any(|r| r.contains("no frame data") || r.contains("ended before"))
        );
        assert!(out.report.exit.as_deref().unwrap().contains("exited by itself"));
    }

    #[test]
    fn a_stopped_run_is_written_and_not_scored_and_live_data_arrives() {
        #[derive(Default)]
        struct Seen {
            frames: usize,
            statuses: Vec<Phase>,
        }
        impl Observer for Seen {
            fn frame(&mut self, f: &FrameLine) {
                assert!(f.fps > 0.0);
                self.frames += 1;
            }
            fn status(&mut self, s: &Status) {
                self.statuses.push(s.phase);
            }
        }
        let s = Scratch::new("runner-stop");
        let plan = fake_plan(&s.0, "run", 1.0, 30.0);
        let stop = AtomicBool::new(false);
        let mut seen = Seen::default();
        // Ask to stop once frames are flowing, from inside the observer's thread.
        struct StopAfter<'a> {
            inner: &'a mut Seen,
            stop: &'a AtomicBool,
        }
        impl Observer for StopAfter<'_> {
            fn frame(&mut self, f: &FrameLine) {
                self.inner.frame(f);
                if self.inner.frames >= 5 {
                    self.stop.store(true, Ordering::Relaxed);
                }
            }
            fn status(&mut self, s: &Status) {
                self.inner.status(s);
            }
        }
        let out = run_once_observed(
            &plan,
            1,
            &mut StopAfter {
                inner: &mut seen,
                stop: &stop,
            },
            &stop,
        )
        .unwrap();
        assert!(seen.frames >= 5);
        assert_eq!(seen.statuses.last(), Some(&Phase::Finishing));
        assert!(!out.report.validity.scored);
        assert_eq!(
            out.report.validity.reasons[0],
            "stopped before the measurement finished"
        );
        assert!(out.dir.join("run.json").is_file());
    }

    #[test]
    fn missing_program_is_an_error() {
        let s = Scratch::new("runner-missing");
        let mut plan = fake_plan(&s.0, "run", 1.0, 10.0);
        plan.program = s.0.join("no-such-vodka.exe");
        assert!(run_once(&plan, 1, &mut |_| {}).is_err());
    }
}
