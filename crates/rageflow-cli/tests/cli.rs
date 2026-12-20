//! The `rageflow` binary, driven as a user would, on synthetic fixtures.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_rageflow"));
    c.env_remove("RAGEFLOW_VODKA");
    // Never the real RAGEFLOW folder of the machine running the tests.
    c.env(
        "RAGEFLOW_HOME",
        std::env::temp_dir().join(format!("rageflow-cli-home-{}", std::process::id())),
    );
    c
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../rageflow-core/tests/fixtures")
        .join(name)
}

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rageflow-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

#[test]
fn hwinfo_json_is_valid() {
    let o = bin().args(["hwinfo", "--json"]).output().unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["schema"], "rageflow.hardware.v1");
    assert!(v["gpus"].get("value").is_some() || v["gpus"].get("unavailable").is_some());
}

#[test]
fn hwinfo_text_names_every_item() {
    let o = bin().arg("hwinfo").output().unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let t = text(&o);
    for item in ["OS", "CPU", "RAM", "GPU"] {
        assert!(t.contains(item), "{item} missing: {t}");
    }
}

#[test]
fn missing_vodka_installation_is_explained() {
    let d = scratch("missing");
    let o = bin()
        .arg("detect")
        .env("LOCALAPPDATA", &d)
        .env("APPDATA", &d)
        .output()
        .unwrap();
    if cfg!(windows) && text(&o).contains("vodka.exe ") && o.status.success() {
        return; // a real installation registered on this machine
    }
    assert!(!o.status.success());
    assert!(text(&o).contains("no VODKA installation found"), "{}", text(&o));
    let o = bin()
        .args(["detect", "--vodka"])
        .arg(d.join("vodka.exe"))
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(text(&o).contains("does not exist"), "{}", text(&o));
}

#[test]
fn init_scenario_then_run_without_vodka_fails_cleanly() {
    let d = scratch("scenario");
    let o = bin().arg("init-scenario").output().unwrap();
    assert!(o.status.success());
    let sc = d.join("s.toml");
    std::fs::write(&sc, &o.stdout).unwrap();
    let o = bin()
        .arg("run")
        .arg(&sc)
        .arg("--vodka")
        .arg(d.join("nope/vodka.exe"))
        .arg("--out")
        .arg(d.join("runs"))
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(text(&o).contains("does not exist"), "{}", text(&o));
    assert!(!d.join("runs").exists(), "nothing is written when the run cannot start");
    let o = bin().arg("run").arg(d.join("missing.toml")).output().unwrap();
    assert!(!o.status.success());
}

#[test]
fn analyze_and_compare_fixtures() {
    let d = scratch("analyze");
    for (label, log, pm) in [
        ("A", "vodka-city-warm.log", Some("presentmon-city-warm-v2.csv")),
        ("B", "vodka-city-candidate.log", None),
    ] {
        let mut c = bin();
        c.args([
            "analyze",
            "--warmup",
            "10",
            "--measure",
            "120",
            "--scenario",
            "city",
            "--label",
            label,
            "--log",
        ])
        .arg(fixture(log))
        .arg("--out")
        .arg(d.join(label));
        if let Some(p) = pm {
            c.arg("--presentmon").arg(fixture(p));
        }
        let o = c.output().unwrap();
        assert!(o.status.success(), "{}", text(&o));
        let t = text(&o);
        assert!(t.contains("SCORED"), "{t}");
        if pm.is_none() {
            assert!(t.contains("1% / 0.1% low unavailable"), "{t}");
        }
        for f in ["run.json", "timeline.csv", "intervals.csv", "hitches.csv"] {
            assert!(d.join(label).join(f).is_file(), "{f}");
        }
    }
    assert!(d.join("A/frames.csv").is_file());
    let o = bin()
        .arg("compare")
        .arg(&d)
        .args(["--baseline", "A", "--out"])
        .arg(d.join("cmp"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    assert!(
        text(&o).contains("at least 3 each"),
        "one run per side is flagged: {}",
        text(&o)
    );
    assert!(d.join("cmp/compare.json").is_file() && d.join("cmp/compare.csv").is_file());

    let o = bin()
        .args(["analyze", "--log"])
        .arg(fixture("vodka-malformed.log"))
        .arg("--out")
        .arg(d.join("bad"))
        .output()
        .unwrap();
    assert!(o.status.success(), "a bad log is reported, not a crash: {}", text(&o));
    assert!(text(&o).contains("NOT SCORED"));
}

/// Layout only: these bytes are not a working vodka.exe and are never started.
fn fake_runtime(root: &Path) {
    std::fs::create_dir_all(root.join("D3D12")).unwrap();
    std::fs::create_dir_all(root.join("shader-replace")).unwrap();
    std::fs::write(root.join("vodka.exe"), b"MZ VODKA-BUILD-ID:dev; VODKA-CPU:x86-64-v3;").unwrap();
    std::fs::write(root.join("D3D12/D3D12Core.dll"), b"agility").unwrap();
    std::fs::write(root.join("shader-replace/0123456789abcdef.pixel.dxil"), b"dxil").unwrap();
}

#[test]
fn runtime_manager_round_trip() {
    let d = scratch("runtime");
    let home = d.join("home");
    let rt = d.join("upstream");
    fake_runtime(&rt);
    let run = |args: &[&str]| bin().env("RAGEFLOW_HOME", &home).args(args).output().unwrap();
    let rts = rt.to_str().unwrap();
    let o = run(&["runtime", "inspect", rts]);
    assert!(o.status.success() && text(&o).contains("agility"), "{}", text(&o));
    let o = run(&["runtime", "add", "up", rts, "--version", "0.8.1"]);
    assert!(o.status.success(), "{}", text(&o));
    let o = run(&["runtime", "list", "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["runtimes"][0]["name"], "up");
    assert_eq!(v["runtimes"][0]["version"], "0.8.1");
    assert!(run(&["runtime", "verify", "up"]).status.success());

    // A run needs the game; RAGEFLOW reads no launcher's settings to find it.
    let sc = d.join("s.toml");
    std::fs::write(&sc, "name = 'x'\nruntime = 'up'\n").unwrap();
    let o = run(&["run", sc.to_str().unwrap(), "--out", d.join("runs").to_str().unwrap()]);
    assert!(!o.status.success() && text(&o).contains("game_exe"), "{}", text(&o));

    std::fs::remove_file(rt.join("D3D12/D3D12Core.dll")).unwrap();
    let o = run(&["runtime", "verify", "up"]);
    assert!(!o.status.success() && text(&o).contains("CHANGED"), "{}", text(&o));
    std::fs::write(
        &sc,
        "name = 'x'\nruntime = 'up'\ngame_exe = 'C:/nowhere/game_scarlett_master.exe'\n",
    )
    .unwrap();
    let o = run(&["run", sc.to_str().unwrap(), "--out", d.join("runs").to_str().unwrap()]);
    assert!(!o.status.success() && text(&o).contains("has changed"), "{}", text(&o));
    assert!(!d.join("runs").exists());

    let o = run(&["runtime", "remove", "up", "--delete-files"]);
    assert!(
        o.status.success() && text(&o).contains("no files were deleted"),
        "{}",
        text(&o)
    );
    assert!(rt.join("vodka.exe").is_file(), "a registered folder is never deleted");
    let o = run(&[
        "runtime",
        "add",
        "launcher",
        d.join("upstream/vodka-launcher.exe").to_str().unwrap(),
    ]);
    assert!(!o.status.success());
}
