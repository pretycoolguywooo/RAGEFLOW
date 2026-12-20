//! Turning a scenario into a ready-to-run [`Plan`]: which runtime, which game
//! folder, which profile, which shader cache. The command line and the GUI
//! both start runs through [`prepare`], so they pick the same things.

use crate::hwinfo::{self, HardwareInfo};
use crate::install;
use crate::profile;
use crate::runner::{self, Plan, Target};
use crate::runtime::{self, Home};
use crate::scenario::Scenario;
use anyhow::{Context, Result, bail, ensure};
use std::path::{Path, PathBuf};

/// A plan, plus notes worth showing before it starts.
#[derive(Debug)]
pub struct Prepared {
    pub plan: Plan,
    pub repeats: u32,
    /// Things the user should know (an unregistered runtime, differences from
    /// the target PC). Not errors.
    pub notes: Vec<String>,
}

/// Resolve a scenario into a plan.
///
/// - A scenario that names a `runtime` uses that registered runtime, which must
///   still match the files recorded when it was added.
/// - Otherwise `vodka_exe`, or the installation [`install::find`] detects.
/// - `game_exe` comes from `game_override`, else the scenario, else (only for
///   a detected installation) VODKA's own settings.
/// - With a `profile`, the profile's data folder is the source, and the
///   variables saved on the profile ([`crate::optimize`]) are added under the
///   scenario's own `[env]`, which wins.
pub fn prepare(
    home: &Home,
    mut sc: Scenario,
    game_override: Option<PathBuf>,
    out: &Path,
    hw: &HardwareInfo,
) -> Result<Prepared> {
    if let Some(p) = sc.profile.clone() {
        for (k, v) in crate::optimize::profile_env(home, &p)? {
            sc.env.entry(k).or_insert(v);
        }
    }
    sc.validate()?;
    let mut notes = Vec::new();
    let game_exe = game_override.or(sc.game_exe.clone());
    let (target, legacy_data) = if let Some(name) = &sc.runtime {
        let reg = runtime::Registry::load(home)?;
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
        let game_exe = game_exe
            .context("set game_exe in the scenario or pass --game: RAGEFLOW does not read other launchers' settings")?;
        let game_dir = game_exe.parent().context("game_exe needs a folder")?.to_path_buf();
        let cache = sc.cache_dir.clone().unwrap_or_else(|| home.cache_dir(&e.name));
        (Target::from_entry(e, game_dir, cache), None)
    } else {
        let inst = install::find(sc.vodka_exe.as_deref(), &install::system_env())?;
        notes.push(format!(
            "{} is not a registered runtime; `rageflow runtime add` records its files and version",
            inst.exe.display()
        ));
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
        (Target::from_install(&inst, game_dir, cache), data)
    };
    let source = match &sc.profile {
        Some(p) => {
            let d = profile::profile_data_dir(home, p);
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
    notes.extend(hwinfo::check_target(hw, &hwinfo::RTX3060_7800X3D));
    let repeats = sc.repeats;
    let plan = runner::plan(sc, &target, source, bindings, out, Some(serde_json::to_value(hw)?))?;
    Ok(Prepared { plan, repeats, notes })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{Scratch, fake_runtime};

    #[test]
    fn a_registered_runtime_and_profile_make_a_plan_with_profile_env() {
        let s = Scratch::new("session");
        let home = Home::at(s.0.join("home"));
        let root = fake_runtime(&s.0.join("upstream"), "dev");
        runtime::add(&home, "upstream", &root, None).unwrap();
        let game = s.0.join("game");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join(install::TITLE_EXE), b"title").unwrap();
        profile::import(&home, "main", None, None).unwrap();
        crate::optimize::apply(
            &home,
            "main",
            &[crate::optimize::Change {
                key: "LARP_CARD_TIMES".into(),
                value: Some("1".into()),
            }],
            false,
        )
        .unwrap();
        let sc = Scenario::parse("name = 'city'\nruntime = 'upstream'\nprofile = 'main'\n[env]\nLARP_HITCH_MS = '40'")
            .unwrap();
        let p = prepare(
            &home,
            sc,
            Some(game.join(install::TITLE_EXE)),
            &s.0.join("runs"),
            &hwinfo::detect(),
        )
        .unwrap();
        assert_eq!(p.plan.scenario.env["LARP_CARD_TIMES"], "1", "profile env added");
        assert_eq!(p.plan.scenario.env["LARP_HITCH_MS"], "40", "scenario env kept");
        assert_eq!(p.plan.runtime.as_ref().unwrap().name, "upstream");
        assert_eq!(p.plan.cache_dir.as_deref(), Some(home.cache_dir("upstream").as_path()));
        assert_eq!(p.plan.source_data_dir, Some(profile::profile_data_dir(&home, "main")));

        let changed = Scenario::parse("name = 'city'\nruntime = 'upstream'").unwrap();
        std::fs::write(root.join("SDL3.dll"), b"new").unwrap();
        let err = prepare(
            &home,
            changed,
            Some(game.join(install::TITLE_EXE)),
            &s.0,
            &hwinfo::detect(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("has changed"), "{err}");
    }
}
