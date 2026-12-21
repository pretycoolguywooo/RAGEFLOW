//! Benchmark sessions: one scenario's repeats on a background thread.
//!
//! The run itself is [`rageflow_core::runner::run_once_observed`]; this file
//! forwards what it sees to the window as `bench` events and keeps a snapshot
//! so a page opened mid-run can draw what came before.

use crate::monitor::Monitor;
use rageflow_core::ingest::vodka_log::FrameLine;
use rageflow_core::runner::{self, Observer, Status};
use rageflow_core::runtime::{self, Home, Level};
use rageflow_core::sysmon::SystemSample;
use rageflow_core::{hwinfo, session, store};
use serde::Serialize;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

const KEEP_FRAMES: usize = 900;
const KEEP_SAMPLES: usize = 900;
const KEEP_LOG: usize = 300;
const KEEP_TELEMETRY: usize = 900;

/// A finished run, as the session list shows it. Figures are the Core's.
#[derive(Debug, Clone, Serialize)]
pub struct RunBrief {
    pub id: String,
    pub dir: PathBuf,
    pub scored: bool,
    pub reasons: Vec<String>,
    pub avg_fps: Option<f64>,
    pub p99_ms: Option<f64>,
    pub low_1pct_fps: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Snapshot {
    pub running: bool,
    pub stop_requested: bool,
    pub scenario: Option<String>,
    pub label: Option<String>,
    pub runtime: Option<String>,
    pub profile: Option<String>,
    pub repeat: u32,
    pub repeats: u32,
    pub status: Option<Status>,
    pub frames: VecDeque<FrameLine>,
    pub samples: VecDeque<SystemSample>,
    /// VODKA-RAGEFLOW telemetry updates of the current run (none for stock VODKA).
    pub telemetry: VecDeque<rageflow_core::telemetry::Update>,
    pub log: VecDeque<String>,
    pub notes: Vec<String>,
    pub completed: Vec<RunBrief>,
    pub error: Option<String>,
    pub started_utc: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Event {
    Started {
        scenario: String,
        repeats: u32,
    },
    Repeat {
        repeat: u32,
        repeats: u32,
    },
    Status {
        status: Status,
    },
    Frame {
        frame: FrameLine,
    },
    System {
        sample: SystemSample,
    },
    Telemetry {
        update: Box<rageflow_core::telemetry::Update>,
    },
    Log {
        line: String,
    },
    RunDone {
        run: RunBrief,
    },
    Finished {
        error: Option<String>,
        stopped: bool,
    },
}

pub struct Bench {
    stop: Arc<AtomicBool>,
    snap: Arc<Mutex<Snapshot>>,
    monitor: Arc<Monitor>,
}

impl Bench {
    pub fn new(monitor: Arc<Monitor>) -> Bench {
        Bench {
            stop: Arc::new(AtomicBool::new(false)),
            snap: Arc::new(Mutex::new(Snapshot::default())),
            monitor,
        }
    }

    pub fn is_running(&self) -> bool {
        self.snap.lock().map(|s| s.running).unwrap_or(false)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snap.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(mut s) = self.snap.lock()
            && s.running
        {
            s.stop_requested = true;
        }
    }

    /// Start a session of `scenario` (a saved scenario's name). Refused while
    /// another session runs.
    pub fn start(
        &self,
        app: AppHandle,
        home: Home,
        scenario: String,
        game_override: Option<PathBuf>,
    ) -> Result<(), String> {
        let sc = store::load_scenario(&home, &scenario).map_err(|e| format!("{e:#}"))?;
        let mut sc = sc;
        if sc.runtime.is_none() && sc.vodka_exe.is_none() {
            let reg = runtime::Registry::load(&home).map_err(|e| format!("{e:#}"))?;
            let active = reg
                .active_entry()
                .ok_or("this scenario names no runtime and no runtime is selected; select one on the Runtimes page")?;
            sc.runtime = Some(active.name.clone());
        }
        {
            let mut s = self.snap.lock().map_err(|_| "the benchmark state is unreadable")?;
            if s.running {
                return Err("a benchmark is already running; stop it first".into());
            }
            *s = Snapshot {
                running: true,
                scenario: Some(sc.name.clone()),
                label: Some(sc.label.clone()),
                runtime: sc.runtime.clone(),
                profile: sc.profile.clone(),
                repeats: sc.repeats,
                started_utc: Some(rageflow_core::time::rfc3339(rageflow_core::time::now_secs())),
                ..Snapshot::default()
            };
        }
        self.stop.store(false, Ordering::SeqCst);
        self.monitor.pause();
        let (stop, snap, monitor) = (self.stop.clone(), self.snap.clone(), self.monitor.clone());
        let spawned = std::thread::Builder::new()
            .name("rageflow-benchmark".into())
            .spawn(move || {
                let mut fw = Forward {
                    app: app.clone(),
                    snap: snap.clone(),
                };
                let result = session_thread(&home, sc, game_override, &stop, &mut fw);
                let stopped = stop.load(Ordering::SeqCst);
                let error = result.err().map(|e| format!("{e:#}"));
                if let Ok(mut s) = snap.lock() {
                    s.running = false;
                    s.error = error.clone();
                }
                monitor.resume();
                let _ = app.emit("bench", Event::Finished { error, stopped });
            });
        if let Err(e) = spawned {
            if let Ok(mut s) = self.snap.lock() {
                s.running = false;
            }
            self.monitor.resume();
            return Err(format!("could not start the benchmark thread: {e}"));
        }
        Ok(())
    }
}

struct Forward {
    app: AppHandle,
    snap: Arc<Mutex<Snapshot>>,
}

impl Forward {
    fn with(&self, f: impl FnOnce(&mut Snapshot)) {
        if let Ok(mut s) = self.snap.lock() {
            f(&mut s);
        }
    }
    fn emit(&self, e: Event) {
        let _ = self.app.emit("bench", e);
    }
    fn log(&mut self, line: String) {
        self.with(|s| {
            if s.log.len() == KEEP_LOG {
                s.log.pop_front();
            }
            s.log.push_back(line.clone());
        });
        self.emit(Event::Log { line });
    }
}

impl Observer for Forward {
    fn progress(&mut self, message: &str) {
        self.log(message.to_owned());
    }
    fn status(&mut self, status: &Status) {
        self.with(|s| s.status = Some(status.clone()));
        self.emit(Event::Status { status: status.clone() });
    }
    fn frame(&mut self, frame: &FrameLine) {
        self.with(|s| {
            if s.frames.len() == KEEP_FRAMES {
                s.frames.pop_front();
            }
            s.frames.push_back(frame.clone());
        });
        self.emit(Event::Frame { frame: frame.clone() });
    }
    fn system(&mut self, sample: &SystemSample) {
        self.with(|s| {
            if s.samples.len() == KEEP_SAMPLES {
                s.samples.pop_front();
            }
            s.samples.push_back(sample.clone());
        });
        self.emit(Event::System { sample: sample.clone() });
    }
    fn telemetry(&mut self, update: &rageflow_core::telemetry::Update) {
        self.with(|s| {
            if s.telemetry.len() == KEEP_TELEMETRY {
                s.telemetry.pop_front();
            }
            s.telemetry.push_back(update.clone());
        });
        self.emit(Event::Telemetry {
            update: Box::new(update.clone()),
        });
    }
}

fn session_thread(
    home: &Home,
    sc: rageflow_core::scenario::Scenario,
    game_override: Option<PathBuf>,
    stop: &AtomicBool,
    fw: &mut Forward,
) -> anyhow::Result<()> {
    fw.log("checking the runtime's files and the scenario".into());
    let name = sc.name.clone();
    let hw = hwinfo::detect();
    let mut prepared = session::prepare(home, sc, game_override, &store::runs_dir(home), &hw)?;
    prepared.plan.hide_console = true;
    fw.with(|s| s.notes = prepared.notes.clone());
    for n in &prepared.notes {
        fw.log(format!("note: {n}"));
    }
    for c in runner::check(&prepared.plan)? {
        if c.level == Level::Warn {
            fw.log(format!("warning: {}", c.text));
        }
    }
    fw.emit(Event::Started {
        scenario: name,
        repeats: prepared.repeats,
    });
    for r in 1..=prepared.repeats {
        if stop.load(Ordering::SeqCst) {
            fw.log("stopped before the next repeat".into());
            break;
        }
        fw.with(|s| {
            s.repeat = r;
            s.frames.clear();
            s.samples.clear();
            s.telemetry.clear();
        });
        fw.emit(Event::Repeat {
            repeat: r,
            repeats: prepared.repeats,
        });
        let out = runner::run_once_observed(&prepared.plan, r, fw, stop)?;
        let rep = &out.report;
        let brief = RunBrief {
            id: rep.id.clone(),
            dir: out.dir.clone(),
            scored: rep.validity.scored,
            reasons: rep.validity.reasons.clone(),
            avg_fps: rep.avg_fps(),
            p99_ms: rep.native.as_ref().map(|n| n.p99_ms),
            low_1pct_fps: rep.native.as_ref().and_then(|n| n.low_1pct_fps),
        };
        fw.with(|s| s.completed.push(brief.clone()));
        fw.emit(Event::RunDone { run: brief });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rageflow_core::runner::Phase;

    /// The web UI switches on these names (`ui/js/app.js`).
    #[test]
    fn events_keep_the_names_the_ui_reads() {
        let v = |e: Event| serde_json::to_value(e).unwrap();
        assert_eq!(
            v(Event::Started {
                scenario: "x".into(),
                repeats: 3
            })["kind"],
            "started"
        );
        let s = v(Event::Status {
            status: Status {
                phase: Phase::WarmingUp,
                elapsed_s: 1.0,
                phase_elapsed_s: 0.5,
                phase_total_s: Some(60.0),
            },
        });
        assert_eq!(s["kind"], "status");
        assert_eq!(s["status"]["phase"], "warming-up");
        assert_eq!(
            v(Event::Finished {
                error: None,
                stopped: true
            })["kind"],
            "finished"
        );
        let done = v(Event::RunDone {
            run: RunBrief {
                id: "r".into(),
                dir: PathBuf::from("d"),
                scored: false,
                reasons: vec![],
                avg_fps: None,
                p99_ms: None,
                low_1pct_fps: None,
            },
        });
        assert_eq!(done["kind"], "run-done");
        assert!(done["run"]["avg_fps"].is_null(), "unavailable stays null, never 0");
    }
}
