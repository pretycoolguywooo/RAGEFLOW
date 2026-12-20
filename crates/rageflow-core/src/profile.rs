//! Isolated run profiles.
//!
//! A benchmark run never uses the player's own data folder. RAGEFLOW copies the
//! few files a run needs (`settings.ini`, `bindings.ini` and the `saves`
//! folder of title `7952987A`) from the player's data folder into the run's own
//! folder, applies any setting overrides **to the copy**, and points
//! `vodka.exe` at it with `LARP_DATA_DIR`. The source folder is only read.
//!
//! VODKA's layout, from v0.8.1: `<data>/7952987A/settings.ini` and
//! `<data>/7952987A/saves/`. The mouse and keyboard bindings are a separate
//! `bindings.ini`: the launcher keeps it in the game folder, or in the data
//! folder when the game folder has none (launcher `bindings.rs`
//! `default_path`), and passes it as `LARP_MNK_BINDINGS`. Without that
//! variable the runtime looks beside `vodka.exe` and in `%LOCALAPPDATA%\larp`
//! and may write a default file there (`larp-hle` `gameinput/mnk.rs`), so every
//! run gets its own copy at `<run>/data/bindings.ini` and the variable set.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const TITLE_DIR: &str = "7952987A";
const COPIED_FILES: &[&str] = &["settings.ini"];
/// The bindings file name, in the run's data folder root.
pub const BINDINGS: &str = "bindings.ini";
const COPIED_DIRS: &[&str] = &["saves"];
/// Refuse to copy a saves folder larger than this; a fixture should be small.
const MAX_COPY_BYTES: u64 = 2 << 30;

/// A minimal `key = value` editor that keeps every other line untouched.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ini {
    lines: Vec<String>,
}

fn split_kv(line: &str) -> Option<(&str, &str)> {
    let t = line.trim_start();
    if t.is_empty() || t.starts_with(';') || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    let (k, v) = t.split_once('=')?;
    Some((k.trim(), v.trim()))
}

impl Ini {
    pub fn parse(text: &str) -> Self {
        Self {
            lines: text.lines().map(str::to_owned).collect(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.lines
            .iter()
            .rev()
            .find_map(|l| split_kv(l).filter(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v))
    }

    /// Set `key`, replacing the last existing assignment or appending one.
    pub fn set(&mut self, key: &str, value: &str) {
        ensure_plain(key);
        let line = format!("{key} = {value}");
        if let Some(i) = self
            .lines
            .iter()
            .rposition(|l| split_kv(l).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)))
        {
            self.lines[i] = line;
        } else {
            self.lines.push(line);
        }
    }

    /// Remove every assignment of `key`; other lines stay as they are.
    pub fn remove(&mut self, key: &str) {
        self.lines
            .retain(|l| !split_kv(l).is_some_and(|(k, _)| k.eq_ignore_ascii_case(key)));
    }

    pub fn entries(&self) -> BTreeMap<String, String> {
        self.lines
            .iter()
            .filter_map(|l| split_kv(l))
            .map(|(k, v)| (k.to_ascii_lowercase(), v.to_owned()))
            .collect()
    }

    pub fn to_text(&self) -> String {
        let mut s = self.lines.join("\r\n");
        s.push_str("\r\n");
        s
    }
}

fn ensure_plain(key: &str) {
    assert!(
        !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
        "setting keys are plain identifiers"
    );
}

/// What a prepared profile contains.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreparedProfile {
    /// Pass this as `LARP_DATA_DIR`.
    pub data_dir: PathBuf,
    pub source_data_dir: Option<PathBuf>,
    /// Pass this as `LARP_MNK_BINDINGS`. It may not exist yet: the runtime
    /// then creates its defaults here, inside the run folder.
    pub bindings_file: PathBuf,
    /// Where the bindings were copied from, if anywhere.
    #[serde(default)]
    pub bindings_source: Option<PathBuf>,
    pub copied: Vec<String>,
    /// The effective `settings.ini` entries after overrides.
    pub settings: BTreeMap<String, String>,
    pub settings_overrides: BTreeMap<String, String>,
    /// FNV-1a 64 of the effective settings text, to match runs. Not a security hash.
    pub settings_id: String,
}

fn dir_size(path: &Path) -> Result<u64> {
    let mut total = 0;
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if meta.is_dir() {
            total += dir_size(&entry.path())?;
        } else {
            total += meta.len();
        }
    }
    Ok(total)
}

fn copy_dir(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dest = to.join(entry.file_name());
        if ty.is_dir() {
            copy_dir(&entry.path(), &dest)?;
        } else if ty.is_file() {
            fs::copy(entry.path(), &dest)?;
        } // symlinks are skipped on purpose
    }
    Ok(())
}

pub fn fnv1a64(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The canonical form of `p`, even when its last parts do not exist yet:
/// canonicalize the nearest existing ancestor and add the rest back. (On
/// Windows canonical paths carry a `\\?\` prefix, so a raw path and a
/// canonical one never compare equal.)
fn canonical_or_self(p: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut cur = p;
    loop {
        if let Ok(c) = fs::canonicalize(cur) {
            return rest.iter().rev().fold(c, |acc, part| acc.join(part));
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                cur = parent;
            }
            _ => return p.to_path_buf(),
        }
    }
}

/// Build the isolated data folder under `run_dir/data`.
///
/// `source` is the player's VODKA data folder (holding `7952987A`); `None`
/// starts from empty settings. `bindings` is an explicit bindings file to
/// copy (e.g. `<game>/bindings.ini`); without it `<source>/bindings.ini` is
/// used when present. `overrides` are written to the copy only.
pub fn prepare(
    run_dir: &Path,
    source: Option<&Path>,
    bindings: Option<&Path>,
    overrides: &BTreeMap<String, String>,
) -> Result<PreparedProfile> {
    let data_dir = run_dir.join("data");
    let title = data_dir.join(TITLE_DIR);
    if let Some(src) = source {
        let (a, b) = (canonical_or_self(src), canonical_or_self(run_dir));
        ensure!(
            !b.starts_with(&a),
            "the run folder must not be inside the source data folder {}",
            src.display()
        );
        ensure!(
            !a.starts_with(&b),
            "the source data folder must not be inside the run folder"
        );
    }
    ensure!(
        !data_dir.exists(),
        "run data folder already exists: {}",
        data_dir.display()
    );
    fs::create_dir_all(&title).with_context(|| format!("creating {}", title.display()))?;

    let mut copied = Vec::new();
    if let Some(src) = source {
        let src_title = src.join(TITLE_DIR);
        if !src_title.is_dir() {
            bail!(
                "{} has no {TITLE_DIR} folder; is this VODKA's data folder? (run `vodka.exe config`)",
                src.display()
            );
        }
        for name in COPIED_FILES {
            let from = src_title.join(name);
            if from.is_file() {
                fs::copy(&from, title.join(name)).with_context(|| format!("copying {}", from.display()))?;
                copied.push((*name).to_owned());
            }
        }
        for name in COPIED_DIRS {
            let from = src_title.join(name);
            if from.is_dir() {
                let size = dir_size(&from)?;
                ensure!(
                    size <= MAX_COPY_BYTES,
                    "{} is {} MB; use a smaller save fixture",
                    from.display(),
                    size >> 20
                );
                copy_dir(&from, &title.join(name))?;
                copied.push(format!("{name}/"));
            }
        }
    }

    let bindings_file = data_dir.join(BINDINGS);
    let bindings_source = bindings
        .map(Path::to_path_buf)
        .or_else(|| source.map(|s| s.join(BINDINGS)).filter(|p| p.is_file()))
        // Older RAGEFLOW profiles kept it in the title folder.
        .or_else(|| source.map(|s| s.join(TITLE_DIR).join(BINDINGS)).filter(|p| p.is_file()));
    if let Some(from) = &bindings_source {
        ensure!(from.is_file(), "the bindings file {} does not exist", from.display());
        fs::copy(from, &bindings_file).with_context(|| format!("copying {}", from.display()))?;
        copied.push(BINDINGS.to_owned());
    }

    let ini_path = title.join("settings.ini");
    let mut ini = match fs::read_to_string(&ini_path) {
        Ok(t) => Ini::parse(&t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ini::default(),
        Err(e) => return Err(e).context("reading the copied settings.ini"),
    };
    for (k, v) in overrides {
        ensure!(
            !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "setting key {k:?} is not a plain identifier"
        );
        ensure!(!v.contains(['\r', '\n']), "setting {k} has a line break in its value");
        ini.set(k, v);
    }
    let text = ini.to_text();
    fs::write(&ini_path, &text)?;
    Ok(PreparedProfile {
        data_dir,
        source_data_dir: source.map(Path::to_path_buf),
        bindings_file,
        bindings_source,
        copied,
        settings: ini.entries(),
        settings_overrides: overrides.clone(),
        settings_id: fnv1a64(text.as_bytes()),
    })
}

/// A named starting point for runs, kept under RAGEFLOW's home:
/// `<home>/profiles/<name>/data` holds `7952987A/settings.ini`, `saves/` and
/// `bindings.ini`, copied once from a VODKA data folder. Runs copy from the
/// profile in turn, so neither the source nor the profile changes during a run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NamedProfile {
    pub name: String,
    /// Use this as a run's source data folder.
    pub data_dir: PathBuf,
    pub imported: PreparedProfile,
}

pub fn profile_data_dir(home: &crate::runtime::Home, name: &str) -> PathBuf {
    home.profiles_dir().join(name).join("data")
}

/// Copy a VODKA data folder (and a bindings file) into a new named profile.
pub fn import(
    home: &crate::runtime::Home,
    name: &str,
    from: Option<&Path>,
    bindings: Option<&Path>,
) -> Result<NamedProfile> {
    ensure!(
        crate::runtime::valid_name(name),
        "profile name {name:?} must be 1-40 letters, digits, - or _"
    );
    let dir = home.profiles_dir().join(name);
    ensure!(
        !dir.exists(),
        "a profile named {name:?} already exists at {}",
        dir.display()
    );
    let imported = prepare(&dir, from, bindings, &BTreeMap::new())?;
    fs::write(
        dir.join("profile.json"),
        serde_json::to_string_pretty(&imported)? + "\n",
    )?;
    Ok(NamedProfile {
        name: name.into(),
        data_dir: imported.data_dir.clone(),
        imported,
    })
}

/// The named profiles, sorted.
pub fn list(home: &crate::runtime::Home) -> Result<Vec<String>> {
    let dir = home.profiles_dir();
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out: Vec<String> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("data").is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    #[test]
    fn ini_get_set_keeps_other_lines() {
        let mut ini = Ini::parse("; comment\nupscaler = dlss\nframe_generation=2x\n\n[x]\nupscaler = fsr\n");
        assert_eq!(ini.get("upscaler"), Some("fsr"));
        assert_eq!(ini.get("FRAME_GENERATION"), Some("2x"));
        ini.set("frame_generation", "off");
        ini.set("taa", "0");
        let text = ini.to_text();
        assert!(text.starts_with("; comment\r\nupscaler = dlss\r\nframe_generation = off\r\n"));
        assert!(text.ends_with("taa = 0\r\n"));
        assert_eq!(Ini::parse(&text).get("frame_generation"), Some("off"));
    }

    fn player_data(root: &Path) -> PathBuf {
        let src = root.join("player-data");
        let t = src.join(TITLE_DIR);
        fs::create_dir_all(t.join("saves/slot1")).unwrap();
        fs::write(t.join("settings.ini"), "upscaler = dlss\nframe_generation = 2x\n").unwrap();
        fs::write(src.join("bindings.ini"), "jump = space\n").unwrap();
        fs::write(t.join("saves/slot1/save.bin"), b"fixture").unwrap();
        fs::write(t.join("crashes.log"), "not copied").unwrap();
        src
    }

    #[test]
    fn copies_without_touching_the_source() {
        let s = Scratch::new("profile");
        let src = player_data(&s.0);
        let before = fs::read(src.join(TITLE_DIR).join("settings.ini")).unwrap();
        let run = s.0.join("runs/r1");
        let overrides = BTreeMap::from([("frame_generation".to_owned(), "off".to_owned())]);
        let p = prepare(&run, Some(&src), None, &overrides).unwrap();
        assert_eq!(p.copied, vec!["settings.ini", "saves/", "bindings.ini"]);
        assert_eq!(fs::read_to_string(&p.bindings_file).unwrap(), "jump = space\n");
        assert_eq!(p.bindings_file, p.data_dir.join(BINDINGS));
        assert_eq!(p.settings["frame_generation"], "off");
        assert_eq!(p.settings["upscaler"], "dlss");
        assert!(p.data_dir.join(TITLE_DIR).join("saves/slot1/save.bin").is_file());
        assert!(!p.data_dir.join(TITLE_DIR).join("crashes.log").exists());
        assert_eq!(
            fs::read(src.join(TITLE_DIR).join("settings.ini")).unwrap(),
            before,
            "source unchanged"
        );
        assert!(
            prepare(&run, Some(&src), None, &overrides).is_err(),
            "never reuses a run folder"
        );
    }

    #[test]
    fn game_folder_bindings_win() {
        let s = Scratch::new("profile-bind");
        let src = player_data(&s.0);
        let game = s.0.join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("bindings.ini"), "jump = enter\n").unwrap();
        let p = prepare(
            &s.0.join("r"),
            Some(&src),
            Some(&game.join("bindings.ini")),
            &BTreeMap::new(),
        )
        .unwrap();
        assert_eq!(fs::read_to_string(&p.bindings_file).unwrap(), "jump = enter\n");
        assert_eq!(fs::read_to_string(game.join("bindings.ini")).unwrap(), "jump = enter\n");
    }

    #[test]
    fn named_profiles() {
        let s = Scratch::new("profile-named");
        let home = crate::runtime::Home::at(s.0.join("home"));
        let src = player_data(&s.0);
        let p = import(&home, "main", Some(&src), None).unwrap();
        assert!(p.data_dir.join(TITLE_DIR).join("settings.ini").is_file());
        assert!(p.data_dir.join(BINDINGS).is_file());
        assert!(import(&home, "main", Some(&src), None).is_err());
        assert!(import(&home, "../x", Some(&src), None).is_err());
        assert_eq!(list(&home).unwrap(), vec!["main"]);
        let run = prepare(&s.0.join("run"), Some(&p.data_dir), None, &BTreeMap::new()).unwrap();
        assert_eq!(run.copied, vec!["settings.ini", "saves/", "bindings.ini"]);
    }

    #[test]
    fn refuses_bad_inputs() {
        let s = Scratch::new("profile-bad");
        let src = player_data(&s.0);
        assert!(prepare(&src.join("inside"), Some(&src), None, &BTreeMap::new()).is_err());
        assert!(prepare(&s.0.join("r2"), Some(&s.0.join("missing")), None, &BTreeMap::new()).is_err());
        assert!(
            prepare(
                &s.0.join("r5"),
                Some(&src),
                Some(&s.0.join("nope.ini")),
                &BTreeMap::new()
            )
            .is_err()
        );
        let bad = BTreeMap::from([("bad key".to_owned(), "1".to_owned())]);
        assert!(prepare(&s.0.join("r3"), Some(&src), None, &bad).is_err());
        let newline = BTreeMap::from([("taa".to_owned(), "0\nx = 1".to_owned())]);
        assert!(prepare(&s.0.join("r4"), Some(&src), None, &newline).is_err());
    }

    #[test]
    fn empty_profile_without_source() {
        let s = Scratch::new("profile-empty");
        let p = prepare(&s.0.join("r"), None, None, &BTreeMap::new()).unwrap();
        assert!(
            !p.bindings_file.exists(),
            "no source: the runtime makes its defaults in the run folder"
        );
        assert!(p.copied.is_empty());
        assert!(p.data_dir.join(TITLE_DIR).join("settings.ini").is_file());
    }

    #[test]
    fn fnv_is_stable() {
        assert_eq!(fnv1a64(b""), "cbf29ce484222325");
        assert_eq!(fnv1a64(b"a"), "af63dc4c8601ec8c");
    }
}
