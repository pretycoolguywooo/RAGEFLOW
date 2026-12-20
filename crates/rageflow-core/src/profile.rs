//! Isolated run profiles.
//!
//! A benchmark run never uses the player's own data folder. RAGEFLOW copies the
//! few files a run needs (`settings.ini`, `bindings.ini` and the `saves`
//! folder of title `7952987A`) from the player's data folder into the run's own
//! folder, applies any setting overrides **to the copy**, and points
//! `vodka.exe` at it with `LARP_DATA_DIR`. The source folder is only read.
//!
//! VODKA's layout, from v0.8.1: `<data>/7952987A/settings.ini`,
//! `<data>/7952987A/bindings.ini`, `<data>/7952987A/saves/`.

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const TITLE_DIR: &str = "7952987A";
const COPIED_FILES: &[&str] = &["settings.ini", "bindings.ini"];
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
/// starts from empty settings. `overrides` are written to the copy only.
pub fn prepare(run_dir: &Path, source: Option<&Path>, overrides: &BTreeMap<String, String>) -> Result<PreparedProfile> {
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
        copied,
        settings: ini.entries(),
        settings_overrides: overrides.clone(),
        settings_id: fnv1a64(text.as_bytes()),
    })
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
        fs::write(t.join("bindings.ini"), "jump = space\n").unwrap();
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
        let p = prepare(&run, Some(&src), &overrides).unwrap();
        assert_eq!(p.copied, vec!["settings.ini", "bindings.ini", "saves/"]);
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
            prepare(&run, Some(&src), &overrides).is_err(),
            "never reuses a run folder"
        );
    }

    #[test]
    fn refuses_bad_inputs() {
        let s = Scratch::new("profile-bad");
        let src = player_data(&s.0);
        assert!(prepare(&src.join("inside"), Some(&src), &BTreeMap::new()).is_err());
        assert!(prepare(&s.0.join("r2"), Some(&s.0.join("missing")), &BTreeMap::new()).is_err());
        let bad = BTreeMap::from([("bad key".to_owned(), "1".to_owned())]);
        assert!(prepare(&s.0.join("r3"), Some(&src), &bad).is_err());
        let newline = BTreeMap::from([("taa".to_owned(), "0\nx = 1".to_owned())]);
        assert!(prepare(&s.0.join("r4"), Some(&src), &newline).is_err());
    }

    #[test]
    fn empty_profile_without_source() {
        let s = Scratch::new("profile-empty");
        let p = prepare(&s.0.join("r"), None, &BTreeMap::new()).unwrap();
        assert!(p.copied.is_empty());
        assert!(p.data_dir.join(TITLE_DIR).join("settings.ini").is_file());
    }

    #[test]
    fn fnv_is_stable() {
        assert_eq!(fnv1a64(b""), "cbf29ce484222325");
        assert_eq!(fnv1a64(b"a"), "af63dc4c8601ec8c");
    }
}
