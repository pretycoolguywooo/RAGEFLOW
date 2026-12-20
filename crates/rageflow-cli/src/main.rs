//! `rageflow`: the RAGEFLOW Core command line.

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use rageflow_core::export::{RunData, find_runs, read_run, write_compare, write_run};
use rageflow_core::hwinfo::{self, AdapterKind, HardwareInfo};
use rageflow_core::ingest::presentmon::{self, ProcessFilter};
use rageflow_core::ingest::vodka_log::ParsedLog;
use rageflow_core::report::{RunConfig, RunReport};
use rageflow_core::runner::{self, Collected, Meta};
use rageflow_core::scenario::Scenario;
use rageflow_core::sysmon::SystemLog;
use rageflow_core::{Measured, compare, time};
use rageflow_core::{install, profile, runtime};
use std::path::{Path, PathBuf};

#[derive(Parser)]
#[command(
    name = "rageflow",
    version,
    about = "RAGEFLOW Core: hardware checks, VODKA benchmarks and comparisons"
)]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show this PC's CPU, GPU, VRAM, budget, driver, RAM and Windows version.
    Hwinfo {
        /// Print JSON instead of text.
        #[arg(long)]
        json: bool,
    },
    /// Find the VODKA installation and show what a run would use. Changes nothing.
    Detect {
        /// Path to vodka.exe, if not found automatically.
        #[arg(long)]
        vodka: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Print a commented scenario file to start from.
    InitScenario,
    /// Run a scenario: launch VODKA with an isolated profile, measure, write run folders.
    Run {
        scenario: PathBuf,
        /// Override the scenario's label (e.g. A or B).
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        repeats: Option<u32>,
        /// Where run folders go.
        #[arg(long, default_value = "runs")]
        out: PathBuf,
        /// A registered runtime, by name (overrides the scenario's `runtime`).
        #[arg(long, conflicts_with = "vodka")]
        runtime: Option<String>,
        /// A vodka.exe to use without registering it.
        #[arg(long)]
        vodka: Option<PathBuf>,
        /// The title executable (overrides the scenario's `game_exe`).
        #[arg(long)]
        game: Option<PathBuf>,
    },
    /// Manage the vodka.exe builds RAGEFLOW can start (upstream VODKA, VODKA-RAGEFLOW).
    Runtime {
        #[command(subcommand)]
        cmd: RuntimeCmd,
    },
    /// Named settings, bindings and saves that runs start from.
    Profile {
        #[command(subcommand)]
        cmd: ProfileCmd,
    },
    /// Analyse an existing VODKA log (and optional PresentMon CSV) without running anything.
    Analyze {
        #[arg(long)]
        log: PathBuf,
        #[arg(long)]
        presentmon: Option<PathBuf>,
        #[arg(long, default_value_t = 60.0)]
        warmup: f64,
        #[arg(long, default_value_t = 120.0)]
        measure: f64,
        #[arg(long, default_value = "offline")]
        scenario: String,
        #[arg(long, default_value = "A")]
        label: String,
        /// Frame generation setting during the capture (it decides whether the run is native).
        #[arg(long, default_value = "off")]
        frame_generation: String,
        #[arg(long)]
        out: PathBuf,
    },
    /// Compare runs grouped by label; folders are searched for run.json files.
    Compare {
        #[arg(required = true)]
        runs: Vec<PathBuf>,
        #[arg(long, default_value = "A")]
        baseline: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum RuntimeCmd {
    /// List registered runtimes.
    List {
        #[arg(long)]
        json: bool,
    },
    /// Look at a runtime folder without registering it. Changes nothing.
    Inspect {
        path: PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Register an existing runtime folder. RAGEFLOW only reads it, never writes or deletes there.
    Add {
        name: String,
        /// The folder holding vodka.exe, or vodka.exe itself.
        path: PathBuf,
        /// The version, if `vodka.exe --version` should not be run to find it.
        #[arg(long)]
        version: Option<String>,
    },
    /// Copy a runtime build into RAGEFLOW's own folder and register it.
    Install {
        name: String,
        /// A build or extracted release folder holding vodka.exe.
        from: PathBuf,
        #[arg(long)]
        version: Option<String>,
    },
    /// Replace a runtime RAGEFLOW installed with a newer build, keeping the old one for a rollback.
    Update {
        name: String,
        from: PathBuf,
        #[arg(long)]
        version: Option<String>,
    },
    /// Go back to the build an update replaced.
    Rollback { name: String },
    /// Check runtime files against the hashes recorded when they were added.
    Verify {
        /// One runtime; all when left out.
        name: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Forget a runtime. Files are deleted only for runtimes RAGEFLOW installed, and only with --delete-files.
    Remove {
        name: String,
        #[arg(long)]
        delete_files: bool,
    },
}

#[derive(Subcommand)]
enum ProfileCmd {
    /// Copy settings, bindings and saves from a VODKA data folder into a new profile.
    Import {
        name: String,
        /// A VODKA data folder (holding 7952987A). See `rageflow profile candidates`.
        #[arg(long)]
        from: Option<PathBuf>,
        /// A bindings.ini to copy (VODKA keeps it in the game folder).
        #[arg(long)]
        bindings: Option<PathBuf>,
    },
    List,
    /// VODKA data folders found on this PC, including other launchers' folders. Read-only.
    Candidates,
}

fn print_runtime(e: &runtime::RuntimeEntry) {
    println!(
        "{:<20} {:?} {:?}  version {}  build {}",
        e.name,
        e.flavor,
        e.ownership,
        e.version.as_deref().unwrap_or("unknown"),
        e.build_id.as_deref().unwrap_or("none")
    );
    println!("{:<20} {} ({} files)", "", e.root.display(), e.files.len());
    if let Some(p) = &e.previous {
        println!(
            "{:<20} rollback: version {} build {}",
            "",
            p.version.as_deref().unwrap_or("unknown"),
            p.build_id.as_deref().unwrap_or("none")
        );
    }
}

fn print_inspection(i: &runtime::Inspection) {
    println!("vodka.exe      {}", i.exe.display());
    println!("flavor         {:?}", i.flavor);
    println!(
        "build ID       {}",
        if i.markers.build_ids.is_empty() {
            "none".into()
        } else {
            i.markers.build_ids.join(", ")
        }
    );
    println!(
        "x86-64-v3      {}",
        if i.markers.cpu_x86_64_v3 { "yes" } else { "no marker" }
    );
    for c in &i.components {
        println!(
            "{:<14} {:<8} {}{}",
            c.id,
            if c.present { "present" } else { "missing" },
            c.what,
            if c.need == runtime::Need::Required {
                " (required)"
            } else {
                ""
            }
        );
    }
    for w in &i.warnings {
        println!("warning        {w}");
    }
}

fn version_or_probe(given: Option<String>, root: &Path) -> Option<String> {
    given.or_else(|| match runtime::probe_version(&root.join(runtime::EXE)) {
        Measured::Value(v) => Some(v),
        Measured::Unavailable(r) => {
            eprintln!("note: version unknown ({r})");
            None
        }
    })
}

fn runtime_cmd(cmd: RuntimeCmd) -> Result<()> {
    let home = runtime::Home::from_system()?;
    match cmd {
        RuntimeCmd::List { json } => {
            let reg = runtime::Registry::load(&home)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&reg)?);
            } else if reg.runtimes.is_empty() {
                println!("No runtimes yet. Add one with `rageflow runtime add <name> <folder>`.");
            } else {
                reg.runtimes.iter().for_each(print_runtime);
            }
        }
        RuntimeCmd::Inspect { path, json } => {
            let i = runtime::inspect(&path)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&i)?);
            } else {
                print_inspection(&i);
            }
        }
        RuntimeCmd::Add { name, path, version } => {
            let root = runtime::inspect(&path)?.root;
            let e = runtime::add(&home, &name, &path, version_or_probe(version, &root))?;
            println!("Registered (read-only):");
            print_runtime(&e);
        }
        RuntimeCmd::Install { name, from, version } => {
            let root = runtime::inspect(&from)?.root;
            let e = runtime::install(&home, &name, &from, version_or_probe(version, &root))?;
            println!("Installed into RAGEFLOW's folder:");
            print_runtime(&e);
        }
        RuntimeCmd::Update { name, from, version } => {
            let root = runtime::inspect(&from)?.root;
            let e = runtime::update(&home, &name, &from, version_or_probe(version, &root))?;
            println!("Updated; the old build is kept for `rageflow runtime rollback {name}`:");
            print_runtime(&e);
        }
        RuntimeCmd::Rollback { name } => {
            let e = runtime::rollback(&home, &name)?;
            println!("Rolled back:");
            print_runtime(&e);
        }
        RuntimeCmd::Verify { name, json } => {
            let reg = runtime::Registry::load(&home)?;
            let list: Vec<&runtime::RuntimeEntry> = match &name {
                Some(n) => vec![reg.require(n)?],
                None => reg.runtimes.iter().collect(),
            };
            let reports = list.into_iter().map(runtime::verify).collect::<Result<Vec<_>>>()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&reports)?);
            } else {
                for r in &reports {
                    println!("{:<20} {}", r.name, if r.ok { "files unchanged" } else { "CHANGED" });
                    for (what, list) in [
                        ("missing (required)", &r.missing_required),
                        ("missing", &r.missing),
                        ("changed", &r.changed),
                        ("added", &r.added),
                    ] {
                        if !list.is_empty() {
                            println!("{:<20} {what}: {}", "", list.join(", "));
                        }
                    }
                }
            }
            if reports.iter().any(|r| !r.ok) {
                std::process::exit(1);
            }
        }
        RuntimeCmd::Remove { name, delete_files } => {
            let r = runtime::remove(&home, &name, delete_files)?;
            if r.deleted.is_empty() {
                println!("Forgot {name}; no files were deleted.");
            } else {
                for d in &r.deleted {
                    println!("Deleted {}", d.display());
                }
            }
        }
    }
    Ok(())
}

fn profile_cmd(cmd: ProfileCmd) -> Result<()> {
    let home = runtime::Home::from_system()?;
    match cmd {
        ProfileCmd::Import { name, from, bindings } => {
            let p = profile::import(&home, &name, from.as_deref(), bindings.as_deref())?;
            println!("Profile {} at {}", p.name, p.data_dir.display());
            println!(
                "copied: {}",
                if p.imported.copied.is_empty() {
                    "nothing (empty profile)".into()
                } else {
                    p.imported.copied.join(", ")
                }
            );
        }
        ProfileCmd::List => {
            for n in profile::list(&home)? {
                println!("{n}  {}", profile::profile_data_dir(&home, &n).display());
            }
        }
        ProfileCmd::Candidates => {
            let c = install::data_candidates(&install::system_env());
            if c.is_empty() {
                println!("No VODKA data folders found under %LOCALAPPDATA%.");
            }
            for d in c {
                println!("{}  (in {})", d.path.display(), d.found_under);
            }
        }
    }
    Ok(())
}

fn print_hw(h: &HardwareInfo) {
    println!(
        "OS        {}",
        match &h.os {
            Measured::Value(o) => format!(
                "{} {} (build {})",
                o.name,
                o.version.as_deref().unwrap_or(""),
                o.build.as_deref().unwrap_or("?")
            ),
            Measured::Unavailable(r) => format!("unavailable ({r})"),
        }
    );
    println!("CPU       {}", h.cpu.model.show());
    println!(
        "          {} logical, {} cores, largest L3 {} MiB ({} L3 domains)",
        h.cpu.logical_processors.show(),
        h.cpu.physical_cores.show(),
        h.cpu.l3_largest_mib.show(),
        h.cpu.l3_domains.show()
    );
    println!(
        "RAM       {}",
        match &h.ram {
            Measured::Value(r) => format!("{} MiB total, {} MiB available", r.total_mib, r.available_mib),
            Measured::Unavailable(r) => format!("unavailable ({r})"),
        }
    );
    match &h.gpus {
        Measured::Value(gpus) => {
            for g in gpus.iter().filter(|g| g.kind == AdapterKind::Hardware) {
                let primary = h.primary_gpu().is_some_and(|p| std::ptr::eq(p, g));
                println!(
                    "GPU       {}{}",
                    g.name,
                    if primary { "  <- used for checks" } else { "" }
                );
                println!(
                    "          {} MiB dedicated VRAM, budget {} MiB, in use {} MiB",
                    g.dedicated_vram_mib,
                    g.budget_mib.show(),
                    g.current_usage_mib.show()
                );
                println!(
                    "          driver {}{}",
                    g.driver_version.show(),
                    g.nvidia_driver
                        .as_deref()
                        .map(|n| format!(" (NVIDIA {n})"))
                        .unwrap_or_default()
                );
                println!(
                    "          PCI {:04x}:{:04x} subsystem {:08x} rev {:02x}, LUID {}{}",
                    g.vendor_id,
                    g.device_id,
                    g.subsys_id,
                    g.revision,
                    g.luid,
                    if g.high_performance {
                        ", Windows' high-performance GPU"
                    } else {
                        ""
                    }
                );
                if g.dxgi_entries > 1 {
                    let extra = if g.other_luids.is_empty() {
                        "the same LUID each time".to_owned()
                    } else {
                        format!("other LUIDs {}", g.other_luids.join(", "))
                    };
                    println!(
                        "          Windows listed this card {} times ({extra}); shown once",
                        g.dxgi_entries
                    );
                }
            }
            let others: Vec<_> = gpus.iter().filter(|g| g.kind != AdapterKind::Hardware).collect();
            if !others.is_empty() {
                let names: Vec<String> = others
                    .iter()
                    .map(|g| {
                        let kind = match g.kind {
                            AdapterKind::Software => "software",
                            AdapterKind::MicrosoftBasic => "Microsoft basic adapter",
                            AdapterKind::Remote => "remote session",
                            AdapterKind::Hardware => "hardware",
                        };
                        format!("{} ({kind})", g.name)
                    })
                    .collect();
                println!("Not GPUs  {} - never used for runs or checks", names.join(", "));
            }
        }
        Measured::Unavailable(r) => println!("GPU       unavailable ({r})"),
    }
    println!("HW GPU scheduling {}", h.hardware_gpu_scheduling.show());
    let notes = hwinfo::check_target(h, &hwinfo::RTX3060_7800X3D);
    if notes.is_empty() {
        println!("\nMatches the RAGEFLOW target (RTX 3060 12 GB, Ryzen 7 7800X3D, 32 GB).");
    } else {
        println!("\nDifferences from the RAGEFLOW target (RTX 3060 12 GB, Ryzen 7 7800X3D, 32 GB):");
        for n in notes {
            println!("  - {n}");
        }
    }
}

fn print_install(i: &install::VodkaInstall) {
    let loc = |m: &Measured<install::Located>| match m {
        Measured::Value(l) => format!("{} ({:?})", l.path.display(), l.origin),
        Measured::Unavailable(r) => format!("unavailable ({r})"),
    };
    println!("vodka.exe      {} ({:?})", i.exe.display(), i.exe_origin);
    println!(
        "launcher       {}",
        if i.launcher_present {
            "present"
        } else {
            "not beside vodka.exe"
        }
    );
    println!("portable       {}", i.portable);
    println!(
        "shader-replace {}",
        i.shader_replace
            .as_ref()
            .map_or("missing".into(), |p| p.display().to_string())
    );
    println!(
        "runtimes       {}",
        if i.runtimes.is_empty() {
            "none found".into()
        } else {
            i.runtimes.keys().cloned().collect::<Vec<_>>().join(", ")
        }
    );
    println!(
        "launcher cfg   {}",
        i.launcher_config
            .as_ref()
            .map_or("not found".into(), |p| p.display().to_string())
    );
    println!("game folder    {}", loc(&i.game_dir));
    println!(
        "title exe      {}",
        i.title_exe().map_or("not found".into(), |p| p.display().to_string())
    );
    println!(
        "data folder    {}  (copied into each run; never written)",
        loc(&i.data_dir)
    );
    println!(
        "shader cache   {}  (VODKA uses it during runs, as in normal play)",
        loc(&i.cache_dir)
    );
    for w in &i.warnings {
        println!("warning: {w}");
    }
}

fn print_report(r: &RunReport, dir: &Path) {
    let f = |v: Option<f64>, unit: &str| v.map_or("unavailable".to_owned(), |x| format!("{x:.1}{unit}"));
    println!(
        "\n{} — {}",
        r.id,
        if r.validity.scored { "SCORED" } else { "NOT SCORED" }
    );
    for reason in &r.validity.reasons {
        println!("  not scored: {reason}");
    }
    println!("  frames from   {:?}", r.frame_source);
    println!("  avg fps       {}", f(r.avg_fps(), ""));
    match &r.native {
        Some(s) => {
            println!(
                "  frame time    p50 {:.1} / p95 {:.1} / p99 {:.1} / p99.9 {:.1} / max {:.1} ms",
                s.p50_ms, s.p95_ms, s.p99_ms, s.p999_ms, s.max_ms
            );
            println!("  1% low        {}", f(s.low_1pct_fps, " fps"));
            println!(
                "  0.1% low      {}",
                s.low_01pct_fps
                    .map_or("unavailable (too few frames)".into(), |x| format!("{x:.1} fps"))
            );
            println!(
                "  hitches/min   {:.2} at >=50 ms, {:.2} at >=100 ms",
                s.hitches_per_min_50ms, s.hitches_per_min_100ms
            );
        }
        None => {
            println!("  frame time    per-frame times unavailable (needs PresentMon)");
            if let Some(w) = &r.vodka.windows {
                println!(
                    "                VODKA 5 s windows: median of window p99 {:.1} ms, worst window p99 {:.1} ms, longest {:.1} ms",
                    w.median_window_p99_ms, w.worst_window_p99_ms, w.longest_ms
                );
            }
            println!("  1% / 0.1% low unavailable (needs per-frame times)");
        }
    }
    println!(
        "  bound         {:?} (prep {} ms, GPU wait {} ms)",
        r.bound.bound,
        f(r.bound.median_prep_ms, ""),
        f(r.bound.median_gpu_wait_ms, "")
    );
    for a in &r.vodka.activity {
        println!("  {a}");
    }
    if let Some(sys) = &r.system {
        for (k, v) in &sys.fields {
            println!("  {k:<24} median {:.1}, max {:.1}", v.median, v.max);
        }
        for (k, why) in &sys.unavailable {
            println!("  {k:<24} unavailable ({why})");
        }
    }
    for w in &r.warnings {
        println!("  warning: {w}");
    }
    println!("  folder        {}", dir.display());
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Cmd::Hwinfo { json } => {
            let h = hwinfo::detect();
            if json {
                println!("{}", serde_json::to_string_pretty(&h)?);
            } else {
                print_hw(&h);
            }
        }
        Cmd::Detect { vodka, json } => {
            let i = install::find(vodka.as_deref(), &install::system_env())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&i)?);
            } else {
                print_install(&i);
            }
        }
        Cmd::InitScenario => print!("{}", Scenario::template()),
        Cmd::Runtime { cmd } => runtime_cmd(cmd)?,
        Cmd::Profile { cmd } => profile_cmd(cmd)?,
        Cmd::Run {
            scenario,
            label,
            repeats,
            out,
            runtime: runtime_flag,
            vodka,
            game,
        } => {
            let mut sc = Scenario::load(&scenario)?;
            if let Some(l) = label {
                sc.label = l;
            }
            if let Some(n) = repeats {
                sc.repeats = n;
            }
            if runtime_flag.is_some() || vodka.is_some() {
                sc.runtime = runtime_flag.clone();
                sc.vodka_exe = vodka.clone();
            }
            sc.validate()?;
            let home = runtime::Home::from_system()?;
            let game_exe = game.or(sc.game_exe.clone());
            let (target, legacy_data) = if let Some(name) = &sc.runtime {
                let reg = runtime::Registry::load(&home)?;
                let e = reg.require(name)?;
                let v = runtime::verify(e)?;
                if !v.ok {
                    bail!(
                        "runtime {name} has changed since it was added (missing {:?}, changed {:?}, added {:?}); run `rageflow runtime verify {name}`, then update or add it again",
                        v.missing,
                        v.changed,
                        v.added
                    );
                }
                let game_exe = game_exe.context(
                    "set game_exe in the scenario or pass --game: RAGEFLOW does not read other launchers' settings",
                )?;
                let game_dir = game_exe.parent().context("game_exe needs a folder")?.to_path_buf();
                let cache = sc.cache_dir.clone().unwrap_or_else(|| home.cache_dir(&e.name));
                (runner::Target::from_entry(e, game_dir, cache), None)
            } else {
                let inst = install::find(sc.vodka_exe.as_deref(), &install::system_env())?;
                eprintln!(
                    "note: {} is not a registered runtime; `rageflow runtime add` records its files and version",
                    inst.exe.display()
                );
                let game_exe = game_exe
                    .or_else(|| inst.title_exe())
                    .context("no title executable: pass --game or set game_exe in the scenario")?;
                let game_dir = game_exe.parent().context("game_exe needs a folder")?.to_path_buf();
                let id = profile::fnv1a64(inst.exe.display().to_string().as_bytes());
                let cache = sc
                    .cache_dir
                    .clone()
                    .unwrap_or_else(|| home.cache_dir(&format!("unregistered-{}", &id[..12])));
                let data = inst.data_dir.value().map(|d| d.path.clone());
                (runner::Target::from_install(&inst, game_dir, cache), data)
            };
            let source = match &sc.profile {
                Some(p) => {
                    let d = profile::profile_data_dir(&home, p);
                    ensure!(
                        d.is_dir(),
                        "no profile named {p:?}; make one with `rageflow profile import {p}`"
                    );
                    Some(d)
                }
                None => sc.source_data_dir.clone().or(legacy_data),
            };
            let bindings = sc.bindings.clone().or_else(|| {
                let b = target.game_dir.join(profile::BINDINGS);
                (sc.profile.is_none() && b.is_file()).then_some(b)
            });
            let hw = hwinfo::detect();
            for n in hwinfo::check_target(&hw, &hwinfo::RTX3060_7800X3D) {
                eprintln!("note: {n}");
            }
            let repeats = sc.repeats;
            let plan = runner::plan(sc, &target, source, bindings, &out, Some(serde_json::to_value(&hw)?))?;
            for c in runner::check(&plan)? {
                if c.level == runtime::Level::Warn {
                    eprintln!("warning: {}", c.text);
                }
            }
            let mut reports = Vec::new();
            for r in 1..=repeats {
                let outcome = runner::run_once(&plan, r, &mut |m| eprintln!("[run {r}/{repeats}] {m}"))?;
                print_report(&outcome.report, &outcome.dir);
                reports.push(outcome.report);
            }
            let scored = reports.iter().filter(|r| r.validity.scored).count();
            println!("\n{scored} of {} runs scored.", reports.len());
        }
        Cmd::Analyze {
            log,
            presentmon: pm,
            warmup,
            measure,
            scenario,
            label,
            frame_generation,
            out,
        } => {
            // Logs can hold bytes that are not UTF-8; keep the rest of the line.
            let bytes = std::fs::read(&log).with_context(|| format!("reading {}", log.display()))?;
            let text = String::from_utf8_lossy(&bytes);
            let parsed = ParsedLog::parse(&text);
            let mut warnings = Vec::new();
            if parsed.first_frame_t().is_none() {
                warnings.push("the log has no time-stamped frame lines, so the warm-up and window cannot be placed; all lines were used".into());
            }
            let capture = pm.map(|p| {
                std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| {
                    presentmon::parse(&t, &ProcessFilter::Name("vodka.exe".into())).map_err(|e| e.to_string())
                })
            });
            let started = time::now_secs();
            let a = runner::analyze(
                Collected {
                    log: parsed,
                    system: SystemLog::default(),
                    capture,
                    first_frame_at: None,
                    exit: "offline analysis".into(),
                    exited_early: false,
                    warnings,
                },
                Meta {
                    id: format!("{scenario}-{label}-{}-offline", time::compact(started)),
                    label,
                    scenario,
                    repeat: 1,
                    started_utc: Some(time::rfc3339(started)),
                    config: RunConfig {
                        frame_generation: Some(frame_generation),
                        warmup_s: warmup,
                        measure_s: measure,
                        ..Default::default()
                    },
                    hardware: None,
                },
            );
            write_run(
                &out,
                &a.report,
                &RunData {
                    log: &a.log,
                    capture: a.capture.as_ref(),
                    system: None,
                },
            )?;
            print_report(&a.report, &out);
        }
        Cmd::Compare { runs, baseline, out } => {
            let mut reports = Vec::new();
            for p in &runs {
                let dirs = if p.join("run.json").is_file() || p.is_file() {
                    vec![p.clone()]
                } else {
                    find_runs(p)?
                };
                if dirs.is_empty() {
                    bail!("no run.json under {}", p.display());
                }
                for d in dirs {
                    reports.push(read_run(&d)?);
                }
            }
            let c = compare::compare(&reports, &baseline)?;
            for n in &c.notes {
                println!("note: {n}");
            }
            println!(
                "baseline {}: {} scored runs, {} skipped",
                c.baseline.label,
                c.baseline.runs.len(),
                c.baseline.skipped.len()
            );
            for (g, deltas) in &c.candidates {
                println!("\n{} ({} scored runs) vs {}:", g.label, g.runs.len(), c.baseline.label);
                for d in deltas {
                    println!(
                        "  {:<22} {:>9.2} -> {:>9.2}  {:+7.2}%  {}{}",
                        d.metric,
                        d.baseline,
                        d.candidate,
                        d.change_pct,
                        match d.better {
                            Some(true) => "better",
                            Some(false) => "worse",
                            None => "same",
                        },
                        if d.separated {
                            ", ranges separate"
                        } else {
                            ", ranges overlap"
                        }
                    );
                }
            }
            if let Some(o) = out {
                write_compare(&o, &c)?;
                println!("\nwrote {}", o.join("compare.json").display());
            }
        }
    }
    Ok(())
}
