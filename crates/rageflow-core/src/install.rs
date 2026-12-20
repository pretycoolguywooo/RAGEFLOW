//! Finding and describing a VODKA installation. Read-only: nothing here
//! writes to the installation, the launcher's configuration or VODKA's data.
//!
//! Layout facts used, from VODKA v0.8.1:
//! - The installer puts VODKA in `%LOCALAPPDATA%\VODKA` and records it under
//!   `HKCU\Software\VODKA\InstallDir` (`scripts/vodka-setup.nsi`).
//! - Runtimes live beside `vodka.exe`: `dlss\`, `fsr\` (`amd_fidelityfx_loader_dx12.dll`),
//!   `xess\` (`libxess.dll`), `streamline\` (`sl.interposer.dll`), and the
//!   replacement shaders in `shader-replace\` (launcher `process/environment.rs`).
//! - The launcher keeps `launcher-config.json` beside itself when portable
//!   (`vodka-portable.txt` or the file is there), else in `%APPDATA%\app.skuza.vodka`.
//!   Its `paths` object names `gameDir`, `dataDir` and `cacheDir`.
//! - `vodka.exe` without `LARP_DATA_DIR` / `LARP_CACHE_DIR` uses `data` /
//!   `cache` beside itself when those folders exist, else
//!   `%LOCALAPPDATA%\larp\data` / `cache` (`crates/larp-core/src/config.rs`).

use crate::Measured;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const TITLE_EXE: &str = "game_scarlett_master.exe";

/// Where a path came from, so reports can say how sure they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    Given,
    Environment,
    LauncherConfig,
    Portable,
    Registry,
    DefaultLocation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Located {
    pub path: PathBuf,
    pub origin: Origin,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VodkaInstall {
    pub exe: PathBuf,
    pub dir: PathBuf,
    pub exe_origin: Origin,
    pub launcher_present: bool,
    pub portable: bool,
    pub shader_replace: Option<PathBuf>,
    /// Runtime folders found beside the executable, by name.
    pub runtimes: BTreeMap<String, PathBuf>,
    pub launcher_config: Option<PathBuf>,
    pub game_dir: Measured<Located>,
    pub data_dir: Measured<Located>,
    pub cache_dir: Measured<Located>,
    pub warnings: Vec<String>,
}

impl VodkaInstall {
    /// The title executable in the game folder, if it is there.
    pub fn title_exe(&self) -> Option<PathBuf> {
        let p = self.game_dir.value()?.path.join(TITLE_EXE);
        p.is_file().then_some(p)
    }
}

/// Lookups, injectable for tests.
pub struct Env<'a> {
    pub var: &'a dyn Fn(&str) -> Option<String>,
    pub registry_install_dir: &'a dyn Fn() -> Option<PathBuf>,
}

impl Env<'_> {
    fn path(&self, key: &str) -> Option<PathBuf> {
        (self.var)(key).filter(|v| !v.trim().is_empty()).map(PathBuf::from)
    }
}

/// The real environment of this process.
pub fn system_env() -> Env<'static> {
    Env {
        var: &|k| std::env::var(k).ok(),
        registry_install_dir: &registry_install_dir,
    }
}

#[cfg(windows)]
fn registry_install_dir() -> Option<PathBuf> {
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    use windows::core::w;
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: the buffer and its size in bytes are valid.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\VODKA"),
            w!("InstallDir"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = (size as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_owned();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

#[cfg(not(windows))]
fn registry_install_dir() -> Option<PathBuf> {
    None
}

/// A VODKA data folder found on this PC, for importing a profile from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataCandidate {
    pub path: PathBuf,
    /// The folder under `%LOCALAPPDATA%` it was found in.
    pub found_under: String,
}

/// VODKA data folders (holding `7952987A`) under `%LOCALAPPDATA%`, looked
/// for the way VODKA's own launcher does (`platform/windows/paths.rs`
/// `save_candidates`): `larp\data`, then `data` one or two levels inside any
/// folder whose name has `larp`, `americas`, `gta` or `vodka` in it. That
/// covers folders other launchers made (such as America's Launcher). Only
/// read, to offer as a source for `rageflow profile import`.
pub fn data_candidates(env: &Env) -> Vec<DataCandidate> {
    let mut out = Vec::new();
    let Some(local) = env.path("LOCALAPPDATA") else {
        return out;
    };
    let mut push = |p: PathBuf, under: String| {
        if p.join(crate::profile::TITLE_DIR).is_dir() && !out.iter().any(|c: &DataCandidate| c.path == p) {
            out.push(DataCandidate {
                path: p,
                found_under: under,
            });
        }
    };
    push(local.join("larp").join("data"), "larp".into());
    let Ok(entries) = std::fs::read_dir(&local) else {
        return out;
    };
    let mut entries: Vec<_> = entries.filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let lower = name.to_ascii_lowercase();
        if !["larp", "americas", "gta", "vodka"].iter().any(|k| lower.contains(k)) || !e.path().is_dir() {
            continue;
        }
        push(e.path().join("data"), name.clone());
        for sub in std::fs::read_dir(e.path()).into_iter().flatten().flatten() {
            push(sub.path().join("data"), name.clone());
            for deeper in std::fs::read_dir(sub.path()).into_iter().flatten().flatten() {
                push(deeper.path().join("data"), name.clone());
            }
        }
    }
    out
}

/// Candidate `vodka.exe` paths in the order they are tried.
pub fn candidates(env: &Env) -> Vec<Located> {
    let mut out = Vec::new();
    if let Some(p) = env.path("RAGEFLOW_VODKA") {
        out.push(Located {
            path: p,
            origin: Origin::Environment,
        });
    }
    if let Some(dir) = (env.registry_install_dir)() {
        out.push(Located {
            path: dir.join("vodka.exe"),
            origin: Origin::Registry,
        });
    }
    if let Some(local) = env.path("LOCALAPPDATA") {
        out.push(Located {
            path: local.join("VODKA").join("vodka.exe"),
            origin: Origin::DefaultLocation,
        });
    }
    out
}

/// Find the first existing candidate, or explain where it looked.
pub fn find(given: Option<&Path>, env: &Env) -> Result<VodkaInstall> {
    if let Some(p) = given {
        return inspect(p, Origin::Given, env);
    }
    let tried = candidates(env);
    for c in &tried {
        if c.path.is_file() {
            return inspect(&c.path, c.origin.clone(), env);
        }
    }
    let list: Vec<String> = tried.iter().map(|c| c.path.display().to_string()).collect();
    bail!(
        "no VODKA installation found (looked at: {}). Pass the path to vodka.exe with --vodka, or set RAGEFLOW_VODKA",
        if list.is_empty() {
            "nothing; LOCALAPPDATA is not set".to_owned()
        } else {
            list.join(", ")
        }
    )
}

fn launcher_config_path(dir: &Path, env: &Env) -> Option<PathBuf> {
    let beside = dir.join("launcher-config.json");
    if beside.is_file() {
        return Some(beside);
    }
    let roaming = env
        .path("APPDATA")?
        .join("app.skuza.vodka")
        .join("launcher-config.json");
    roaming.is_file().then_some(roaming)
}

#[derive(Debug, Default, Deserialize)]
struct LauncherPaths {
    #[serde(rename = "gameDir")]
    game_dir: Option<String>,
    #[serde(rename = "dataDir")]
    data_dir: Option<String>,
    #[serde(rename = "cacheDir")]
    cache_dir: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct LauncherConfig {
    #[serde(default)]
    paths: LauncherPaths,
}

fn absolute_dir(s: Option<String>) -> Option<PathBuf> {
    s.filter(|v| !v.trim().is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Describe the installation that holds `exe`.
pub fn inspect(exe: &Path, origin: Origin, env: &Env) -> Result<VodkaInstall> {
    let meta = std::fs::metadata(exe).with_context(|| format!("{} does not exist", exe.display()))?;
    if !meta.is_file() {
        bail!("{} is not a file", exe.display());
    }
    let dir = exe.parent().context("vodka.exe has no parent folder")?.to_path_buf();
    let mut warnings = Vec::new();
    if !exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("vodka.exe")) {
        warnings.push(format!("{} is not named vodka.exe", exe.display()));
    }
    let launcher_present = dir.join("vodka-launcher.exe").is_file();
    let portable = dir.join("vodka-portable.txt").is_file();
    let shader_replace = Some(dir.join("shader-replace")).filter(|p| p.is_dir());
    if shader_replace.is_none() {
        warnings.push("no shader-replace folder beside vodka.exe: VODKA expects it there".into());
    }
    let mut runtimes = BTreeMap::new();
    for (name, marker) in [
        ("dlss", "nvngx_dlss.dll"),
        ("fsr", "amd_fidelityfx_loader_dx12.dll"),
        ("xess", "libxess.dll"),
        ("streamline", "sl.interposer.dll"),
    ] {
        let d = dir.join(name);
        if d.join(marker).is_file() {
            runtimes.insert(name.to_owned(), d);
        }
    }

    let launcher_config = launcher_config_path(&dir, env);
    let mut lc = LauncherConfig::default();
    if let Some(p) = &launcher_config {
        match std::fs::read_to_string(p)
            .map_err(anyhow::Error::from)
            .and_then(|t| Ok(serde_json::from_str(&t)?))
        {
            Ok(c) => lc = c,
            Err(e) => warnings.push(format!("could not read {}: {e}", p.display())),
        }
    }

    let pick = |env_key: &str, from_launcher: Option<String>, name: &str| -> Measured<Located> {
        if let Some(p) = env.path(env_key) {
            return Measured::Value(Located {
                path: p,
                origin: Origin::Environment,
            });
        }
        if let Some(p) = absolute_dir(from_launcher) {
            return Measured::Value(Located {
                path: p,
                origin: Origin::LauncherConfig,
            });
        }
        let beside = dir.join(name);
        if beside.is_dir() {
            return Measured::Value(Located {
                path: beside,
                origin: Origin::Portable,
            });
        }
        match env.path("LOCALAPPDATA") {
            Some(l) => Measured::Value(Located {
                path: l.join("larp").join(name),
                origin: Origin::DefaultLocation,
            }),
            None => Measured::unavailable(format!("{env_key} and LOCALAPPDATA are not set")),
        }
    };
    let data_dir = pick("LARP_DATA_DIR", lc.paths.data_dir, "data");
    let cache_dir = pick("LARP_CACHE_DIR", lc.paths.cache_dir, "cache");
    let game_dir = if let Some(p) = env.path("LARP_GAME_DIR") {
        Measured::Value(Located {
            path: p,
            origin: Origin::Environment,
        })
    } else if let Some(p) = absolute_dir(lc.paths.game_dir) {
        Measured::Value(Located {
            path: p,
            origin: Origin::LauncherConfig,
        })
    } else {
        Measured::unavailable("no game folder in LARP_GAME_DIR or the launcher's configuration; pass --game")
    };
    if let Measured::Value(d) = &data_dir
        && !d.path.join(crate::profile::TITLE_DIR).is_dir()
    {
        warnings.push(format!(
            "{} has no {} folder yet (no saved settings or saves)",
            d.path.display(),
            crate::profile::TITLE_DIR
        ));
    }
    Ok(VodkaInstall {
        exe: exe.to_path_buf(),
        dir,
        exe_origin: origin,
        launcher_present,
        portable,
        shader_replace,
        runtimes,
        launcher_config,
        game_dir,
        data_dir,
        cache_dir,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;
    use std::collections::HashMap;
    use std::fs;

    type Lookups = (Box<dyn Fn(&str) -> Option<String>>, Box<dyn Fn() -> Option<PathBuf>>);

    fn env_of(vars: HashMap<&'static str, String>, reg: Option<PathBuf>) -> impl Fn() -> Lookups {
        move || {
            let v = vars.clone();
            let r = reg.clone();
            (Box::new(move |k: &str| v.get(k).cloned()), Box::new(move || r.clone()))
        }
    }

    fn install(root: &Path) -> PathBuf {
        let dir = root.join("VODKA");
        fs::create_dir_all(dir.join("shader-replace")).unwrap();
        fs::create_dir_all(dir.join("dlss")).unwrap();
        fs::write(dir.join("dlss/nvngx_dlss.dll"), b"").unwrap();
        fs::write(dir.join("vodka.exe"), b"").unwrap();
        fs::write(dir.join("vodka-launcher.exe"), b"").unwrap();
        dir.join("vodka.exe")
    }

    #[test]
    fn missing_installation_is_a_clear_error() {
        let s = Scratch::new("install-missing");
        let mk = env_of(HashMap::from([("LOCALAPPDATA", s.0.display().to_string())]), None);
        let (var, reg) = mk();
        let env = Env {
            var: &*var,
            registry_install_dir: &*reg,
        };
        let err = find(None, &env).unwrap_err().to_string();
        assert!(err.contains("no VODKA installation found"), "{err}");
        assert!(err.contains("--vodka"));
        assert!(find(Some(&s.0.join("nope.exe")), &env).is_err());
        assert!(find(Some(&s.0), &env).is_err(), "a folder is not an executable");
    }

    #[test]
    fn finds_default_install_and_launcher_paths() {
        let s = Scratch::new("install-found");
        let local = s.0.join("Local");
        let exe = install(&local);
        let appdata = s.0.join("Roaming");
        let game = s.0.join("Games/Title");
        let data = s.0.join("MyData");
        fs::create_dir_all(data.join("7952987A")).unwrap();
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(TITLE_EXE), b"").unwrap();
        fs::create_dir_all(appdata.join("app.skuza.vodka")).unwrap();
        fs::write(
            appdata.join("app.skuza.vodka/launcher-config.json"),
            serde_json::json!({"paths": {"gameDir": game, "dataDir": data, "cacheDir": ""}}).to_string(),
        )
        .unwrap();
        let mk = env_of(
            HashMap::from([
                ("LOCALAPPDATA", local.display().to_string()),
                ("APPDATA", appdata.display().to_string()),
            ]),
            None,
        );
        let (var, reg) = mk();
        let env = Env {
            var: &*var,
            registry_install_dir: &*reg,
        };
        let i = find(None, &env).unwrap();
        assert_eq!(i.exe, exe);
        assert_eq!(i.exe_origin, Origin::DefaultLocation);
        assert!(i.launcher_present);
        assert!(i.runtimes.contains_key("dlss"));
        assert_eq!(i.data_dir.value().unwrap().origin, Origin::LauncherConfig);
        assert_eq!(i.data_dir.value().unwrap().path, data);
        let cache = i.cache_dir.value().unwrap();
        assert_eq!(cache.origin, Origin::DefaultLocation, "empty cacheDir falls back");
        assert_eq!(cache.path, local.join("larp/cache"));
        assert_eq!(i.title_exe(), Some(game.join(TITLE_EXE)));
        assert!(i.warnings.is_empty(), "{:?}", i.warnings);
    }

    #[test]
    fn env_and_registry_win_and_portable_is_seen() {
        let s = Scratch::new("install-env");
        let exe = install(&s.0.join("Portable"));
        let dir = exe.parent().unwrap().to_path_buf();
        fs::create_dir_all(dir.join("data")).unwrap();
        fs::write(dir.join("vodka-portable.txt"), b"").unwrap();
        fs::write(dir.join("launcher-config.json"), "{ not json").unwrap();
        let mk = env_of(
            HashMap::from([("LARP_CACHE_DIR", "D:/cache".to_owned())]),
            Some(dir.clone()),
        );
        let (var, reg) = mk();
        let env = Env {
            var: &*var,
            registry_install_dir: &*reg,
        };
        let i = find(None, &env).unwrap();
        assert_eq!(i.exe_origin, Origin::Registry);
        assert!(i.portable);
        assert_eq!(i.data_dir.value().unwrap().origin, Origin::Portable);
        assert_eq!(i.cache_dir.value().unwrap().origin, Origin::Environment);
        assert!(matches!(i.game_dir, Measured::Unavailable(_)));
        assert!(
            i.warnings.iter().any(|w| w.contains("could not read")),
            "{:?}",
            i.warnings
        );
        assert!(i.warnings.iter().any(|w| w.contains("7952987A")));
    }

    #[test]
    fn data_candidates_cover_other_launchers() {
        let s = Scratch::new("install-candidates");
        let local = s.0.join("Local");
        for p in [
            "larp/data/7952987A",
            "AmericasLauncher/runners/vodka/data/7952987A",
            "AmericasLauncher/empty/data",
            "Unrelated/data/7952987A",
        ] {
            fs::create_dir_all(local.join(p)).unwrap();
        }
        let mk = env_of(HashMap::from([("LOCALAPPDATA", local.display().to_string())]), None);
        let (var, reg) = mk();
        let env = Env {
            var: &*var,
            registry_install_dir: &*reg,
        };
        let c = data_candidates(&env);
        let found: Vec<_> = c.iter().map(|c| c.found_under.as_str()).collect();
        assert_eq!(found, vec!["larp", "AmericasLauncher"], "{c:?}");
        assert!(c[1].path.ends_with("AmericasLauncher/runners/vodka/data"));
    }
}
