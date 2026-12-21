//! Telemetry from a VODKA-RAGEFLOW game RAGEFLOW did not start (or started before the
//! app was opened): every second, look for running `vodka.exe` processes and follow the
//! first that has a telemetry channel. While a benchmark runs, its own reader is used
//! instead and this one only watches other processes.
//!
//! Disconnects and restarts: a stale heartbeat or a vanished process drops the reader;
//! a new `vodka.exe` (a new pid, so a new section) is picked up on the next look, and the
//! app being restarted simply attaches again.

use rageflow_core::telemetry::{self, Follower, LiveReader, Update};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const KEEP: usize = 900;

#[derive(Debug, Clone, Default, Serialize)]
pub struct AttachState {
    /// The process being followed, with what its header says.
    pub pid: Option<u32>,
    pub runtime_version: Option<String>,
    pub fork_version: Option<String>,
    pub build_id: Option<String>,
    /// Why nothing is attached, or what went wrong last.
    pub note: Option<String>,
    pub history: VecDeque<Update>,
}

#[derive(Default)]
pub struct Attach {
    exit: AtomicBool,
    state: Mutex<AttachState>,
}

impl Attach {
    pub fn shutdown(&self) {
        self.exit.store(true, Ordering::SeqCst);
    }

    pub fn state(&self) -> AttachState {
        self.state.lock().map(|s| s.clone()).unwrap_or_default()
    }

    fn set(&self, f: impl FnOnce(&mut AttachState)) {
        if let Ok(mut s) = self.state.lock() {
            f(&mut s);
        }
    }
}

pub fn start(app: AppHandle, a: Arc<Attach>, bench_running: impl Fn() -> bool + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("rageflow-telemetry-attach".into())
        .spawn(move || {
            let t0 = Instant::now();
            let mut current: Option<(u32, LiveReader, Follower)> = None;
            let mut last_look = Instant::now() - Duration::from_secs(10);
            while !a.exit.load(Ordering::SeqCst) {
                let busy = bench_running();
                if let Some((pid, r, follower)) = current.as_mut() {
                    let p = r.poll(100_000);
                    let health = r.health(telemetry::now_qpc());
                    for u in follower.push(r, &p, t0.elapsed().as_secs_f64(), health) {
                        a.set(|s| {
                            if s.history.len() == KEEP {
                                s.history.pop_front();
                            }
                            s.history.push_back(u.clone());
                        });
                        let _ = app.emit("telemetry", &u);
                    }
                    let gone = !telemetry::vodka_processes().contains(pid);
                    if gone || health.stale || busy {
                        let why = if gone {
                            format!("vodka.exe {pid} exited")
                        } else if health.stale {
                            format!("vodka.exe {pid} stopped sending telemetry")
                        } else {
                            "a benchmark started; it reads its own runtime".into()
                        };
                        a.set(|s| {
                            s.pid = None;
                            s.note = Some(why);
                        });
                        current = None;
                    }
                } else if busy {
                    a.set(|s| {
                        s.note = Some("a benchmark is running; its own telemetry is on the Benchmark page".into())
                    });
                } else if last_look.elapsed() >= Duration::from_secs(1) {
                    last_look = Instant::now();
                    let pids = telemetry::vodka_processes();
                    let mut note = if pids.is_empty() {
                        "no vodka.exe is running".to_string()
                    } else {
                        "vodka.exe is running without a telemetry channel (stock VODKA, or LARP_RF_TELEMETRY is not 1)"
                            .to_string()
                    };
                    for pid in pids {
                        match telemetry::open(pid) {
                            Ok(r) => {
                                let h = r.header.clone();
                                a.set(|s| {
                                    s.pid = Some(pid);
                                    s.runtime_version = Some(h.runtime_version.clone());
                                    s.fork_version = Some(h.fork_version.clone());
                                    s.build_id = Some(h.build_id.clone());
                                    s.note = None;
                                    s.history.clear();
                                });
                                current = Some((pid, r, Follower::new()));
                                break;
                            }
                            Err(telemetry::OpenError::NotFound) => {}
                            Err(e) => note = format!("vodka.exe {pid}: {e}"),
                        }
                    }
                    if current.is_none() {
                        a.set(|s| s.note = Some(note));
                    }
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        });
    if let Err(e) = spawned {
        eprintln!("the telemetry watcher could not start: {e}");
    }
}
