//! Benchmark scenarios: what to run, how long, and with which changes.
//!
//! A scenario is a small TOML file. Every path is optional: RAGEFLOW detects
//! the VODKA installation, the game folder and the player's data folder when
//! they are not given (see [`crate::install`]).

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Variables RAGEFLOW sets itself for every run. A scenario may not override
/// them, because they keep the run isolated and observable.
pub const RESERVED_ENV: &[&str] = &[
    "LARP_DATA_DIR",
    "LARP_LOG_FILE",
    "LARP_LOG",
    "NO_COLOR",
    "LARP_MNK_BINDINGS",
    "LARP_CACHE_DIR",
    "LARP_GAME_DIR",
    "LARP_SHADER_REPLACE",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// Short name, used for folders: letters, digits, `-` and `_`.
    pub name: String,
    /// Group label for comparisons, e.g. "A" for the baseline, "B" for a change.
    #[serde(default = "default_label")]
    pub label: String,
    /// A runtime registered with `rageflow runtime add` or `install`, by name.
    /// The usual way to pick what runs; `vodka_exe` is the other.
    pub runtime: Option<String>,
    /// A `vodka.exe` path, used without registering it.
    pub vodka_exe: Option<PathBuf>,
    /// The title executable (`game_scarlett_master.exe`); its folder is the game folder.
    pub game_exe: Option<PathBuf>,
    /// A RAGEFLOW profile (`rageflow profile import`) to copy settings,
    /// bindings and saves from. The other way is `source_data_dir`.
    pub profile: Option<String>,
    /// The shader cache to give vodka.exe. Default: RAGEFLOW's own cache for
    /// the runtime (`<home>/cache/<runtime>`), so VODKA's own cache is never written.
    pub cache_dir: Option<PathBuf>,
    /// Pass `-skipToIIS` to the title, as VODKA's launcher does by default.
    #[serde(default = "yes")]
    pub skip_intro: bool,
    /// `vodka.exe run --stream-budget` in MB.
    pub stream_budget_mb: Option<u64>,
    /// `vodka.exe run --card-budget` in MB.
    pub card_budget_mb: Option<u64>,
    /// `series-s` or `series-x`, passed to `vodka.exe run --console`.
    #[serde(default = "default_console")]
    pub console: String,
    /// A VODKA data folder (holding `7952987A`) to copy settings and saves from.
    pub source_data_dir: Option<PathBuf>,
    /// A `bindings.ini` to copy; default `<source_data_dir>/bindings.ini`.
    pub bindings: Option<PathBuf>,
    /// Use the player's settings and saves as the starting point (default true).
    #[serde(default = "yes")]
    pub copy_player_data: bool,
    /// Seconds after the first frame line before measuring.
    #[serde(default = "default_warmup")]
    pub warmup_s: f64,
    #[serde(default = "default_measure")]
    pub measure_s: f64,
    /// Seconds to wait for the first frame line before giving up.
    #[serde(default = "default_startup_timeout")]
    pub startup_timeout_s: f64,
    #[serde(default = "default_repeats")]
    pub repeats: u32,
    /// Seconds to let vodka.exe close by itself before it is ended.
    #[serde(default = "default_stop_grace")]
    pub stop_grace_s: f64,
    /// `LARP_HITCH_MS` for the run.
    #[serde(default = "default_hitch_ms")]
    pub hitch_ms: u32,
    /// Path to PresentMon.exe, for exact per-frame times.
    pub presentmon: Option<PathBuf>,
    /// Extra PresentMon arguments, after the ones RAGEFLOW passes.
    #[serde(default)]
    pub presentmon_args: Vec<String>,
    /// `LARP_INPUT_SCRIPT`: timed pad input for a repeatable route.
    pub input_script: Option<PathBuf>,
    /// Off by default: runs are native. When true, the run is labelled and never scored.
    #[serde(default)]
    pub allow_frame_generation: bool,
    /// VODKA-RAGEFLOW telemetry (`LARP_RF_TELEMETRY`). Unset: on for VODKA-RAGEFLOW
    /// runtimes, off for stock VODKA, which has no channel. `false` on a VODKA-RAGEFLOW
    /// runtime gives the telemetry-off half of an overhead A/B.
    #[serde(default)]
    pub telemetry: Option<bool>,
    /// Write one telemetry frame record every N presents (`LARP_RF_TELEMETRY_FRAME_EVERY`).
    #[serde(default)]
    pub telemetry_frame_every: Option<u32>,
    /// Extra environment for vodka.exe (e.g. `LARP_RT_SCOPED_BARRIERS = "1"`).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// settings.ini overrides, applied to the run's own copy only.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

fn default_label() -> String {
    "A".into()
}
fn default_console() -> String {
    "series-s".into()
}
fn yes() -> bool {
    true
}
fn default_warmup() -> f64 {
    60.0
}
fn default_measure() -> f64 {
    120.0
}
fn default_startup_timeout() -> f64 {
    900.0
}
fn default_repeats() -> u32 {
    3
}
fn default_stop_grace() -> f64 {
    20.0
}
fn default_hitch_ms() -> u32 {
    50
}

fn plain(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Scenario {
    pub fn parse(text: &str) -> Result<Scenario> {
        let s: Scenario = toml::from_str(text).context("reading the scenario")?;
        s.validate()?;
        Ok(s)
    }

    pub fn load(path: &Path) -> Result<Scenario> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&text).with_context(|| format!("in {}", path.display()))
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            plain(&self.name),
            "name {:?} must be 1-64 letters, digits, - or _",
            self.name
        );
        ensure!(
            plain(&self.label),
            "label {:?} must be 1-64 letters, digits, - or _",
            self.label
        );
        ensure!(
            matches!(self.console.as_str(), "series-s" | "series-x"),
            "console must be series-s or series-x, not {:?}",
            self.console
        );
        let finite = |v: f64| v.is_finite();
        ensure!(
            finite(self.warmup_s) && self.warmup_s >= 0.0,
            "warmup_s must be 0 or more"
        );
        ensure!(
            finite(self.measure_s) && self.measure_s >= 10.0,
            "measure_s must be at least 10 seconds"
        );
        ensure!(self.measure_s <= 3600.0, "measure_s must be at most an hour");
        ensure!(
            finite(self.startup_timeout_s) && self.startup_timeout_s >= 10.0,
            "startup_timeout_s must be at least 10"
        );
        ensure!(
            finite(self.stop_grace_s) && (0.0..=300.0).contains(&self.stop_grace_s),
            "stop_grace_s must be 0-300"
        );
        ensure!((1..=20).contains(&self.repeats), "repeats must be 1-20");
        ensure!(self.hitch_ms > 0, "hitch_ms must be above 0");
        ensure!(
            !(self.runtime.is_some() && self.vodka_exe.is_some()),
            "set runtime or vodka_exe, not both"
        );
        if let Some(r) = &self.runtime {
            ensure!(crate::runtime::valid_name(r), "runtime {r:?} is not a runtime name");
        }
        ensure!(
            !(self.profile.is_some() && self.source_data_dir.is_some()),
            "set profile or source_data_dir, not both"
        );
        if let Some(p) = &self.profile {
            ensure!(
                crate::runtime::valid_name(p),
                "profile {p:?} must be 1-40 letters, digits, - or _"
            );
        }
        for (name, v) in [
            ("stream_budget_mb", self.stream_budget_mb),
            ("card_budget_mb", self.card_budget_mb),
        ] {
            if let Some(v) = v {
                ensure!((256..=65_536).contains(&v), "{name} must be 256-65536 MB");
            }
        }
        for (k, v) in &self.env {
            ensure!(
                !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "environment name {k:?} is not a plain identifier"
            );
            if RESERVED_ENV.iter().any(|r| r.eq_ignore_ascii_case(k)) {
                bail!("{k} is set by RAGEFLOW for every run and cannot be overridden");
            }
            ensure!(!v.contains('\0'), "{k} has a NUL in its value");
            if k.eq_ignore_ascii_case("LARP_FRAME_GENERATION") && !self.allow_frame_generation {
                let off = matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "0");
                ensure!(
                    off,
                    "LARP_FRAME_GENERATION={v} needs allow_frame_generation = true (such runs are never scored)"
                );
            }
        }
        for (k, v) in &self.settings {
            ensure!(
                !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                "setting {k:?} is not a plain identifier"
            );
            ensure!(!v.contains(['\r', '\n']), "setting {k} has a line break");
        }
        Ok(())
    }

    /// A commented starting point for `rageflow init-scenario`.
    pub fn template() -> &'static str {
        TEMPLATE
    }
}

const TEMPLATE: &str = r#"# RAGEFLOW benchmark scenario.
# RAGEFLOW starts vodka.exe itself; no other launcher is used or read.

name = "city-walk"
label = "A"                 # "A" = baseline; use "B", "C"... for changed runs
console = "series-s"        # or "series-x"

# Which runtime: a name from `rageflow runtime list` (or vodka_exe = a path).
# runtime = "upstream-0.8.1"
# game_exe = 'D:\Games\Title\game_scarlett_master.exe'

# Settings, bindings and saves to start from: a profile from
# `rageflow profile import`, or a VODKA data folder (only ever copied).
# profile = "main"
# source_data_dir = 'C:\Users\you\AppData\Local\larp\data'

# skip_intro = true         # -skipToIIS, as VODKA's launcher does
# cache_dir = 'D:\RAGEFLOW\cache\upstream'   # default: RAGEFLOW's own per-runtime cache

warmup_s = 60               # after the first frame, before measuring
measure_s = 120
repeats = 3
startup_timeout_s = 900     # first start after an update can compile shaders for a long time

# Exact per-frame times need PresentMon (free, from Intel). Without it,
# averages come from VODKA's own 5-second summaries and 1%/0.1% lows are unavailable.
# presentmon = 'C:\Tools\PresentMon.exe'

# Timed pad input for a repeatable route (VODKA's LARP_INPUT_SCRIPT format).
# input_script = 'C:\RAGEFLOW\routes\city-walk.txt'

[env]
# One change per label. Example:
# LARP_RT_SCOPED_BARRIERS = "1"

[settings]
# Applied to this run's copy of settings.ini only. Example:
# taa = "0"
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_parses_with_defaults() {
        let s = Scenario::parse(Scenario::template()).unwrap();
        assert_eq!(s.name, "city-walk");
        assert_eq!(s.repeats, 3);
        assert_eq!(s.hitch_ms, 50);
        assert!(s.copy_player_data);
        assert!(!s.allow_frame_generation);
        assert!(s.env.is_empty());
        assert!(s.skip_intro);
        assert!(s.runtime.is_none() && s.cache_dir.is_none());
    }

    #[test]
    fn shipped_example_parses() {
        let s = Scenario::parse(include_str!("../../../docs/examples/city-idle.toml")).unwrap();
        assert_eq!(s.warmup_s, 120.0);
        let a = Scenario::parse(include_str!("../../../docs/examples/telemetry-overhead-a.toml")).unwrap();
        let b = Scenario::parse(include_str!("../../../docs/examples/telemetry-overhead-b.toml")).unwrap();
        assert_eq!((a.telemetry, b.telemetry), (Some(false), Some(true)));
        assert_eq!((a.label.as_str(), b.label.as_str()), ("A", "B"));
        assert_eq!(b.telemetry_frame_every, Some(1));
    }

    #[test]
    fn rejects_bad_scenarios() {
        let bad = [
            "name = 'a b'",
            "name = 'x'\nconsole = 'ps5'",
            "name = 'x'\nmeasure_s = 5",
            "name = 'x'\nrepeats = 0",
            "name = 'x'\nwarmup_s = -1",
            "name = 'x'\n[env]\nLARP_DATA_DIR = 'C:/x'",
            "name = 'x'\n[env]\nLARP_FRAME_GENERATION = '2x'",
            "name = 'x'\n[env]\n'bad key' = '1'",
            "name = 'x'\nunknown_field = 1",
            "name = 'x'\n[settings]\ntaa = \"0\\nx=1\"",
            "not toml at all [[[",
            "name = 'x'\nruntime = 'a'\nvodka_exe = 'C:/v/vodka.exe'",
            "name = 'x'\nprofile = 'p'\nsource_data_dir = 'C:/d'",
            "name = 'x'\nruntime = '../up'",
            "name = 'x'\ncard_budget_mb = 10",
            "name = 'x'\n[env]\nLARP_MNK_BINDINGS = 'C:/b.ini'",
            "name = 'x'\n[env]\nLARP_CACHE_DIR = 'C:/c'",
        ];
        for text in bad {
            assert!(Scenario::parse(text).is_err(), "accepted: {text}");
        }
        let fg = "name = 'x'\nallow_frame_generation = true\n[env]\nLARP_FRAME_GENERATION = '2x'";
        assert!(Scenario::parse(fg).is_ok());
    }
}
