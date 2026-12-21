//! What the app keeps between commands.

use crate::attach::Attach;
use crate::bench::Bench;
use crate::monitor::Monitor;
use rageflow_core::hwinfo::HardwareInfo;
use rageflow_core::runtime::Home;
use std::sync::{Arc, Mutex};

pub struct AppState {
    /// RAGEFLOW's home folder, or why it could not be found.
    pub home: Result<Home, String>,
    pub hardware: Mutex<Option<HardwareInfo>>,
    pub monitor: Arc<Monitor>,
    pub bench: Arc<Bench>,
    pub attach: Arc<Attach>,
}

impl AppState {
    pub fn new() -> AppState {
        let monitor = Arc::new(Monitor::default());
        AppState {
            home: Home::from_system().map_err(|e| format!("{e:#}")),
            hardware: Mutex::new(None),
            bench: Arc::new(Bench::new(monitor.clone())),
            attach: Arc::new(Attach::default()),
            monitor,
        }
    }

    pub fn home(&self) -> Result<Home, String> {
        self.home.clone()
    }
}
