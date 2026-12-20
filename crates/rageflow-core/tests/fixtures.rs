//! End-to-end checks on the synthetic inputs in `tests/fixtures`
//! (written by `scripts/make_fixtures.py`; no real game data).

use rageflow_core::compare::compare;
use rageflow_core::export::{RunData, find_runs, read_run, write_run};
use rageflow_core::ingest::presentmon::{self, ProcessFilter};
use rageflow_core::ingest::vodka_log::ParsedLog;
use rageflow_core::report::{Bound, FrameSource, RunConfig, RunReport};
use rageflow_core::runner::{Collected, Meta, analyze};
use rageflow_core::sysmon::SystemLog;
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn read(name: &str) -> String {
    String::from_utf8_lossy(&std::fs::read(fixture(name)).unwrap()).into_owned()
}

fn run(log: &str, pm: Option<&str>, label: &str, fg: &str) -> RunReport {
    let capture =
        pm.map(|p| presentmon::parse(&read(p), &ProcessFilter::Name("vodka.exe".into())).map_err(|e| e.to_string()));
    analyze(
        Collected {
            log: ParsedLog::parse(&read(log)),
            system: SystemLog::default(),
            capture,
            first_frame_at: None,
            exit: "fixture".into(),
            exited_early: false,
            warnings: vec![],
        },
        Meta {
            id: format!("{log}-{label}"),
            label: label.into(),
            scenario: "city".into(),
            repeat: 1,
            started_utc: None,
            config: RunConfig {
                frame_generation: Some(fg.into()),
                warmup_s: 10.0,
                measure_s: 120.0,
                ..Default::default()
            },
            hardware: None,
        },
    )
    .report
}

#[test]
fn warm_city_with_presentmon_is_scored_with_lows() {
    let r = run("vodka-city-warm.log", Some("presentmon-city-warm-v2.csv"), "A", "off");
    assert!(r.validity.scored, "{:?}", r.validity.reasons);
    assert_eq!(r.frame_source, FrameSource::Presentmon);
    assert_eq!(r.vodka_version.as_deref(), Some("0.8.1"));
    let s = r.native.as_ref().unwrap();
    assert!(s.frames > 3000, "{}", s.frames);
    assert!((27.0..31.0).contains(&s.avg_fps), "{}", s.avg_fps);
    assert!(s.low_1pct_fps.unwrap() < s.avg_fps);
    assert!(s.low_01pct_fps.is_some(), "enough frames for a 0.1% low");
    assert!(s.p999_ms >= s.p99_ms && s.p99_ms >= s.p95_ms && s.p95_ms >= s.p50_ms);
    assert!(s.hitches_per_min_50ms > 0.0);
    assert_eq!(r.bound.bound, Bound::Gpu);
    assert!(r.vodka.over_budget_lines > 0 && r.vodka.memory_pressure_lines > 0);
    assert!(r.vodka.activity.iter().any(|a| a.contains("memory pressure: ")));
    assert!(r.vodka.activity.iter().any(|a| a.contains("none seen (warm cache)")));
}

#[test]
fn interval_only_run_reports_unavailable_lows() {
    let r = run("vodka-city-warm.log", None, "A", "off");
    assert!(r.validity.scored, "{:?}", r.validity.reasons);
    assert_eq!(r.frame_source, FrameSource::VodkaIntervals);
    assert!(
        r.native.is_none(),
        "no per-frame data, so no lows or percentiles are invented"
    );
    let w = r.vodka.windows.as_ref().unwrap();
    assert!((27.0..31.0).contains(&w.avg_fps));
}

#[test]
fn presentmon_v1_parses_the_same_way() {
    let c = presentmon::parse(&read("presentmon-city-warm-v1.csv"), &ProcessFilter::Pid(4242)).unwrap();
    assert_eq!(c.format, "1.x");
    assert_eq!(c.presents.len(), 1200);
}

#[test]
fn cold_cache_and_frame_generation_are_refused() {
    let cold = run("vodka-cold-cache.log", None, "A", "off");
    assert!(!cold.validity.scored);
    assert!(
        cold.validity
            .reasons
            .iter()
            .any(|r| r.contains("pipeline cache not warm")),
        "{:?}",
        cold.validity.reasons
    );

    let fg = run(
        "vodka-frame-generation.log",
        Some("presentmon-frame-generation-v2.csv"),
        "A",
        "off",
    );
    assert!(!fg.validity.scored);
    assert!(fg.generated_frames > 0);
    assert!(
        fg.validity
            .reasons
            .iter()
            .any(|r| r.contains("VODKA reported frame generation"))
    );
    assert!(fg.validity.reasons.iter().any(|r| r.contains("generated frames")));
    let native = fg.native.as_ref().unwrap();
    assert!(
        (25.0..33.0).contains(&native.avg_fps),
        "generated frames are excluded: {}",
        native.avg_fps
    );
}

#[test]
fn malformed_empty_and_wrong_inputs_never_panic_or_invent_numbers() {
    for log in ["vodka-malformed.log", "vodka-empty.log"] {
        let r = run(log, None, "A", "off");
        assert!(!r.validity.scored, "{log}");
        assert!(r.avg_fps().is_none(), "{log}: no number from nothing");
        assert!(r.native.is_none());
    }
    let r = run("vodka-city-warm.log", Some("presentmon-not-a-capture.csv"), "A", "off");
    assert!(r.warnings.iter().any(|w| w.contains("PresentMon capture unusable")));
    assert_eq!(
        r.frame_source,
        FrameSource::VodkaIntervals,
        "falls back to VODKA's own summaries"
    );
}

#[test]
fn run_folders_round_trip_and_compare() {
    let dir = std::env::temp_dir().join(format!("rageflow-fixture-compare-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (label, log) in [("A", "vodka-city-warm.log"), ("B", "vodka-city-candidate.log")] {
        for rep in 1..=3 {
            let mut r = run(log, None, label, "off");
            r.id = format!("{label}{rep}");
            let empty = ParsedLog::default();
            write_run(
                &dir.join("city").join(&r.id),
                &r,
                &RunData {
                    log: &empty,
                    capture: None,
                    system: None,
                },
            )
            .unwrap();
        }
    }
    let runs: Vec<RunReport> = find_runs(&dir).unwrap().iter().map(|d| read_run(d).unwrap()).collect();
    assert_eq!(runs.len(), 6);
    let c = compare(&runs, "A").unwrap();
    let (_, deltas) = &c.candidates[0];
    let fps = deltas.iter().find(|d| d.metric == "avg_fps").unwrap();
    assert!(fps.change > 0.0, "the candidate fixture is faster");
    assert_eq!(fps.better, Some(true));
    std::fs::remove_dir_all(&dir).unwrap();
}
