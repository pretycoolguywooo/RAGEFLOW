//! Machine-wide counters for the dashboard while no benchmark runs.
//!
//! The samples come from [`rageflow_core::sysmon::monitor`], the same Windows
//! counters runs use. During a benchmark the monitor pauses, so the app adds
//! no sampling of its own to a measured run; the dashboard then shows the
//! run's own samples, which the benchmark forwards.

use rageflow_core::sysmon::{self, SystemSample};
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const HISTORY: usize = 180;

#[derive(Default)]
pub struct Monitor {
    paused: AtomicBool,
    exit: AtomicBool,
    /// Set while paused or exiting; `sysmon::monitor` returns when it is.
    halt: AtomicBool,
    history: Mutex<VecDeque<SystemSample>>,
}

/// One dashboard sample, stamped with wall-clock milliseconds so the UI can
/// join monitor and benchmark samples on one time axis.
#[derive(Debug, Clone, Serialize)]
pub struct Stamped {
    pub at_ms: u128,
    pub sample: SystemSample,
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

impl Monitor {
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        self.halt.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }

    pub fn shutdown(&self) {
        self.exit.store(true, Ordering::SeqCst);
        self.halt.store(true, Ordering::SeqCst);
    }

    pub fn history(&self) -> Vec<SystemSample> {
        self.history
            .lock()
            .map(|h| h.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    fn record(&self, s: &SystemSample) {
        if let Ok(mut h) = self.history.lock() {
            if h.len() == HISTORY {
                h.pop_front();
            }
            h.push_back(s.clone());
        }
    }
}

pub fn start(app: AppHandle, m: Arc<Monitor>) {
    let spawned = std::thread::Builder::new()
        .name("rageflow-dashboard-monitor".into())
        .spawn(move || {
            while !m.exit.load(Ordering::SeqCst) {
                if m.paused.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }
                m.halt.store(false, Ordering::SeqCst);
                sysmon::monitor(Duration::from_secs(1), &m.halt, &mut |s| {
                    m.record(&s);
                    let _ = app.emit(
                        "monitor-sample",
                        Stamped {
                            at_ms: now_ms(),
                            sample: s,
                        },
                    );
                    true
                });
                // Off Windows, `monitor` takes no samples and only returns
                // when halted; on Windows it returns when paused or exiting.
            }
        });
    if let Err(e) = spawned {
        eprintln!("the dashboard monitor could not start: {e}");
    }
}
