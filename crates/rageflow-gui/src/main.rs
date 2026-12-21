//! RAGEFLOW desktop app: a Tauri 2 window over RAGEFLOW Core.
//!
//! The Core is the source of truth. This crate only:
//! - exposes Core functions as Tauri commands ([`commands`]), checking their
//!   arguments and turning errors into text;
//! - runs benchmark sessions on a background thread and forwards what the
//!   Core's runner sees as events ([`bench`]);
//! - samples machine-wide counters for the dashboard while no benchmark runs
//!   ([`monitor`]);
//! - follows VODKA-RAGEFLOW telemetry of a game it did not start ([`attach`]).
//!
//! The web UI (`ui/`) draws what these return. It computes no statistics.

#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

mod attach;
mod bench;
mod commands;
mod monitor;
mod state;

use state::AppState;
use tauri::Manager;

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let state = AppState::new();
            monitor::start(app.handle().clone(), state.monitor.clone());
            let bench = state.bench.clone();
            attach::start(app.handle().clone(), state.attach.clone(), move || bench.is_running());
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::hardware,
            commands::monitor_history,
            commands::runtimes,
            commands::inspect_runtime,
            commands::add_runtime,
            commands::update_runtime,
            commands::rollback_runtime,
            commands::remove_runtime,
            commands::verify_runtime,
            commands::set_active_runtime,
            commands::profiles,
            commands::profile_candidates,
            commands::import_profile,
            commands::scenarios,
            commands::new_scenario,
            commands::save_scenario,
            commands::delete_scenario,
            commands::start_benchmark,
            commands::stop_benchmark,
            commands::benchmark_state,
            commands::runs,
            commands::run_series,
            commands::compare_runs,
            commands::export_comparison,
            commands::options,
            commands::apply_options,
            commands::option_backups,
            commands::restore_options,
            commands::telemetry_state,
            commands::run_telemetry,
            commands::rageflow_info,
        ])
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|handle, event| {
            if let tauri::RunEvent::Exit = event {
                let state = handle.state::<AppState>();
                state.monitor.shutdown();
                state.attach.shutdown();
                state.bench.request_stop();
            }
        }),
        Err(e) => {
            eprintln!("RAGEFLOW could not start its window: {e}");
            std::process::exit(1);
        }
    }
}
