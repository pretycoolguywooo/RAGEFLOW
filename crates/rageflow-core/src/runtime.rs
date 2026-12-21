//! The runtime manager: which `vodka.exe` builds RAGEFLOW can start, where
//! they live, and whether their files are still the ones that were checked.
//!
//! A runtime is a folder with `vodka.exe` and the files it needs beside it.
//! RAGEFLOW knows two kinds:
//! - **registered**: a folder somewhere else (for example an upstream VODKA
//!   release you extracted yourself). RAGEFLOW only reads it, records a
//!   SHA-256 manifest of its runtime files, and never writes or deletes there.
//! - **managed**: a copy RAGEFLOW made under its own home folder
//!   (`<home>/runtimes/<name>`), from a build folder you give it. Only these
//!   can be updated or deleted by RAGEFLOW, and only inside that folder.
//!
//! The registry is `<home>/runtimes.json`. RAGEFLOW's home is `RAGEFLOW_HOME`,
//! else `%LOCALAPPDATA%\RAGEFLOW`. Nothing here reads or writes another
//! launcher's folders or settings.
//!
//! What a runtime folder needs, from VODKA v0.8.1 (`da4549a`):
//! - `vodka.exe`, built with `-C target-cpu=x86-64-v3` for releases
//!   (`scripts/build-release.ps1`); such a build carries the marker
//!   `VODKA-CPU:x86-64-v3;` and refuses CPUs without AVX2 and the rest
//!   (`launcher/src-tauri/src/cpu.rs`). Release builds also carry
//!   `VODKA-BUILD-ID:<commit12>-<utc>;`; other builds carry `VODKA-BUILD-ID:dev;`.
//! - `D3D12\D3D12Core.dll`: the Direct3D 12 Agility SDK 1.620.2 runtime.
//!   `vodka.exe` exports `D3D12SDKVersion = 620` and `D3D12SDKPath = .\D3D12\`,
//!   and with those exports and no such folder Windows makes no D3D12 device
//!   (`apps/larp/src/agility.rs`).
//! - `shader-replace\`: the replacement shaders compiled by `apps/larp/build.rs`
//!   for that same build.
//! - Optional: `SDL3.dll` (controllers), `dlss\`, `fsr\`, `xess\`,
//!   `streamline\`, `mfg\` (upscalers and frame generation), as fetched by
//!   VODKA's `scripts/get-runtimes.ps1` with pinned SHA-256 hashes.

use crate::Measured;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const REGISTRY_SCHEMA: &str = "rageflow.runtimes.v1";
pub const EXE: &str = "vodka.exe";
/// The lock VODKA's own launcher holds on an installation while it runs the
/// game or updates it (`launcher/src-tauri/src/instance/lease.rs`).
pub const INSTALL_LOCK: &str = ".vodka-install.lock";

const BUILD_ID_MARKER: &[u8] = b"VODKA-BUILD-ID:";
const CPU_V3_MARKER: &[u8] = b"VODKA-CPU:x86-64-v3;";
/// Planned marker for VODKA-RAGEFLOW builds (ARCHITECTURE.md B.3).
const RAGEFLOW_MARKER: &[u8] = b"VODKA-RAGEFLOW:";

/// RAGEFLOW's own folder for runtimes, profiles and shader caches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub root: PathBuf,
}

impl Home {
    pub fn at(root: impl Into<PathBuf>) -> Home {
        Home { root: root.into() }
    }

    /// `RAGEFLOW_HOME`, else `%LOCALAPPDATA%\RAGEFLOW`, else the XDG data folder.
    pub fn locate(var: &dyn Fn(&str) -> Option<String>) -> Result<Home> {
        let get = |k: &str| var(k).filter(|v| !v.trim().is_empty()).map(PathBuf::from);
        if let Some(p) = get("RAGEFLOW_HOME") {
            return Ok(Home::at(p));
        }
        if let Some(p) = get("LOCALAPPDATA") {
            return Ok(Home::at(p.join("RAGEFLOW")));
        }
        if let Some(p) = get("XDG_DATA_HOME") {
            return Ok(Home::at(p.join("rageflow")));
        }
        if let Some(p) = get("HOME") {
            return Ok(Home::at(p.join(".local/share/rageflow")));
        }
        bail!("cannot find a folder for RAGEFLOW's data; set RAGEFLOW_HOME")
    }

    pub fn from_system() -> Result<Home> {
        Home::locate(&|k| std::env::var(k).ok())
    }

    pub fn runtimes_dir(&self) -> PathBuf {
        self.root.join("runtimes")
    }
    pub fn profiles_dir(&self) -> PathBuf {
        self.root.join("profiles")
    }
    /// The shader cache RAGEFLOW gives `vodka.exe` for one runtime. Each
    /// runtime gets its own, so builds never share or overwrite translations.
    pub fn cache_dir(&self, runtime: &str) -> PathBuf {
        self.root.join("cache").join(runtime)
    }
    pub fn registry_path(&self) -> PathBuf {
        self.root.join("runtimes.json")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ownership {
    Registered,
    Managed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Flavor {
    /// Any VODKA build without the VODKA-RAGEFLOW marker.
    Upstream,
    VodkaRageflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Need {
    Required,
    Optional,
}

/// A file or folder a runtime folder can hold.
#[derive(Debug, Clone, Copy)]
pub struct Component {
    pub id: &'static str,
    /// Relative path of the file that shows it is there (a folder for shaders).
    pub marker: &'static str,
    pub need: Need,
    pub what: &'static str,
}

pub const COMPONENTS: &[Component] = &[
    Component {
        id: "vodka",
        marker: EXE,
        need: Need::Required,
        what: "the runtime",
    },
    Component {
        id: "agility",
        marker: "D3D12/D3D12Core.dll",
        need: Need::Required,
        what: "Direct3D 12 Agility SDK runtime; without it Windows makes no D3D12 device for vodka.exe",
    },
    Component {
        id: "shader-replace",
        marker: "shader-replace",
        need: Need::Required,
        what: "replacement shaders compiled with this vodka.exe",
    },
    Component {
        id: "sdl3",
        marker: "SDL3.dll",
        need: Need::Optional,
        what: "controllers through SDL3",
    },
    Component {
        id: "dlss",
        marker: "dlss/nvngx_dlss.dll",
        need: Need::Optional,
        what: "DLSS upscaling",
    },
    Component {
        id: "fsr",
        marker: "fsr/amd_fidelityfx_loader_dx12.dll",
        need: Need::Optional,
        what: "FSR upscaling",
    },
    Component {
        id: "xess",
        marker: "xess/libxess.dll",
        need: Need::Optional,
        what: "XeSS upscaling",
    },
    Component {
        id: "streamline",
        marker: "streamline/sl.interposer.dll",
        need: Need::Optional,
        what: "DLSS frame generation through Streamline",
    },
    Component {
        id: "mfg",
        marker: "mfg/MFGUnlocker.dll",
        need: Need::Optional,
        what: "multi-frame generation unlocker",
    },
];

/// Files and folders that make up a runtime: hashed into its manifest and
/// copied by `install`. Personal data (`data\`, `cache\`, logs, launcher
/// settings) and any launcher executable are never part of it.
const RUNTIME_FILES: &[&str] = &["vodka.exe", "SDL3.dll", "LICENSE", "README.md", "CHANGELOG.md"];
const RUNTIME_DIRS: &[&str] = &[
    "D3D12",
    "shader-replace",
    "dlss",
    "dlss-int8",
    "dlss-nr-compat",
    "fsr",
    "xess",
    "streamline",
    "mfg",
    "licenses",
];
/// A runtime folder with more files than this is not a runtime folder.
const MAX_FILES: usize = 50_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRecord {
    /// Relative path with `/` separators.
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// What `vodka.exe`'s own bytes say about it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Markers {
    pub build_ids: Vec<String>,
    pub cpu_x86_64_v3: bool,
    pub rageflow_version: Option<String>,
}

fn marker_values(bytes: &[u8], marker: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(i) = find(&bytes[at..], marker) {
        let start = at + i + marker.len();
        let tail = &bytes[start..bytes.len().min(start + 64)];
        if let Some(end) = tail.iter().position(|&b| b == b';') {
            let v = &tail[..end];
            if !v.is_empty() && v.iter().all(|b| b.is_ascii_alphanumeric() || b"-._+".contains(b)) {
                let s = String::from_utf8_lossy(v).into_owned();
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        at = start;
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

pub fn scan_markers(bytes: &[u8]) -> Markers {
    Markers {
        build_ids: marker_values(bytes, BUILD_ID_MARKER),
        cpu_x86_64_v3: find(bytes, CPU_V3_MARKER).is_some(),
        rageflow_version: marker_values(bytes, RAGEFLOW_MARKER).into_iter().next(),
    }
}

/// CPU features an x86-64-v3 build needs that this CPU lacks.
pub fn host_lacks_x86_64_v3() -> Vec<&'static str> {
    #[cfg(target_arch = "x86_64")]
    {
        macro_rules! check {
            ($($f:tt),+) => { [$(($f, std::is_x86_feature_detected!($f))),+] };
        }
        check!(
            "avx2", "avx", "bmi1", "bmi2", "f16c", "fma", "lzcnt", "movbe", "xsave", "sse4.2", "popcnt"
        )
        .into_iter()
        .filter_map(|(n, ok)| (!ok).then_some(n))
        .collect()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        Vec::new()
    }
}

fn sha256_file(path: &Path) -> Result<(u64, String)> {
    let mut f = fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut size = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        h.update(&buf[..n]);
    }
    let hex = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((size, hex))
}

fn walk(root: &Path, rel: &str, out: &mut Vec<String>) -> Result<()> {
    let dir = root.join(rel);
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .with_context(|| format!("listing {}", dir.display()))?
        .collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let ty = e.file_type()?;
        let name = e.file_name().to_string_lossy().into_owned();
        let child = format!("{rel}/{name}");
        if ty.is_dir() {
            walk(root, &child, out)?;
        } else if ty.is_file() {
            out.push(child);
            ensure!(
                out.len() <= MAX_FILES,
                "more than {MAX_FILES} files; is this a runtime folder?"
            );
        } // links are skipped: a runtime folder holds none
    }
    Ok(())
}

/// The relative paths of a runtime folder's own files, sorted.
pub fn runtime_paths(root: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for f in RUNTIME_FILES {
        if root.join(f).is_file() {
            out.push((*f).to_owned());
        }
    }
    for d in RUNTIME_DIRS {
        if root.join(d).is_dir() {
            walk(root, d, &mut out)?;
        }
    }
    out.sort();
    Ok(out)
}

/// SHA-256 of every runtime file in `root`.
pub fn manifest(root: &Path) -> Result<Vec<FileRecord>> {
    runtime_paths(root)?
        .into_iter()
        .map(|p| {
            let (size, sha256) = sha256_file(&root.join(&p))?;
            Ok(FileRecord { path: p, size, sha256 })
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentState {
    pub id: String,
    pub need: Need,
    pub present: bool,
    pub what: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Inspection {
    pub root: PathBuf,
    pub exe: PathBuf,
    pub components: Vec<ComponentState>,
    pub missing_required: Vec<String>,
    pub markers: Markers,
    pub flavor: Flavor,
    pub warnings: Vec<String>,
}

fn component_present(root: &Path, c: &Component) -> bool {
    let p = root.join(c.marker);
    if c.id == "shader-replace" {
        p.is_dir() && fs::read_dir(&p).map(|mut d| d.next().is_some()).unwrap_or(false)
    } else {
        p.is_file()
    }
}

/// Look at a runtime folder (or the `vodka.exe` in it) without changing it.
pub fn inspect(path: &Path) -> Result<Inspection> {
    let (root, exe) = if path.is_dir() {
        (path.to_path_buf(), path.join(EXE))
    } else {
        let root = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_path_buf();
        (root, path.to_path_buf())
    };
    let name = exe
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    ensure!(
        !matches!(name.as_str(), "vodka-launcher.exe" | "larp-launcher.exe"),
        "{} is a launcher, not the runtime; choose vodka.exe",
        exe.display()
    );
    ensure!(
        name != crate::install::TITLE_EXE,
        "{} is the game itself, not the runtime; choose vodka.exe",
        exe.display()
    );
    ensure!(exe.is_file(), "{} does not exist", exe.display());
    ensure!(
        name == EXE,
        "{} is not named vodka.exe; RAGEFLOW only starts runtimes named vodka.exe",
        exe.display()
    );
    let bytes = fs::read(&exe).with_context(|| format!("reading {}", exe.display()))?;
    let markers = scan_markers(&bytes);
    let components: Vec<ComponentState> = COMPONENTS
        .iter()
        .map(|c| ComponentState {
            id: c.id.into(),
            need: c.need,
            present: component_present(&root, c),
            what: c.what.into(),
        })
        .collect();
    let missing_required = components
        .iter()
        .filter(|c| c.need == Need::Required && !c.present)
        .map(|c| c.id.clone())
        .collect();
    let mut warnings = Vec::new();
    if markers.build_ids.is_empty() {
        warnings.push("vodka.exe carries no VODKA-BUILD-ID marker; it may be older than v0.8 or not VODKA".into());
    } else if markers.build_ids.len() > 1 {
        warnings.push(format!(
            "vodka.exe carries several build IDs: {}",
            markers.build_ids.join(", ")
        ));
    }
    if markers.cpu_x86_64_v3 {
        let lacks = host_lacks_x86_64_v3();
        if !lacks.is_empty() {
            warnings.push(format!(
                "this build needs an x86-64-v3 CPU and this one lacks {}",
                lacks.join(", ")
            ));
        }
    }
    Ok(Inspection {
        flavor: if markers.rageflow_version.is_some() {
            Flavor::VodkaRageflow
        } else {
            Flavor::Upstream
        },
        root,
        exe,
        components,
        missing_required,
        markers,
        warnings,
    })
}

/// `vodka.exe --version`, run from its own folder with no `LARP_*`
/// variables and no console window. It prints and exits before starting
/// anything (clap). Returns e.g. "0.8.1".
pub fn probe_version(exe: &Path) -> Measured<String> {
    match run_quick(exe, &["--version"]) {
        Ok(out) => parse_version(&out).map_or_else(
            || Measured::unavailable(format!("unexpected --version output: {:?}", out.trim())),
            Measured::Value,
        ),
        Err(e) => Measured::unavailable(e),
    }
}

/// What `vodka.exe rageflow-info` reports (VODKA-RAGEFLOW builds only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RageflowInfo {
    pub schema: String,
    pub fork_version: String,
    pub runtime_version: String,
    pub build_id: String,
    pub upstream: String,
    pub telemetry: RageflowTelemetryInfo,
    #[serde(default)]
    pub switches: Vec<RageflowSwitch>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RageflowTelemetryInfo {
    pub version: u32,
    pub transport: String,
    pub section: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RageflowSwitch {
    pub name: String,
    pub default: String,
    pub description: String,
    pub cache_impact: String,
}

impl RageflowInfo {
    pub fn parse(out: &str) -> Result<RageflowInfo> {
        let line = out
            .lines()
            .find(|l| l.trim_start().starts_with('{'))
            .context("no JSON in rageflow-info output")?;
        let info: RageflowInfo = serde_json::from_str(line.trim()).context("reading rageflow-info")?;
        if info.schema != "vodka-rageflow-info/1" {
            bail!("unknown rageflow-info schema {:?}", info.schema);
        }
        Ok(info)
    }

    /// Whether RAGEFLOW can read this build's telemetry.
    pub fn telemetry_supported(&self) -> bool {
        self.telemetry.version == crate::telemetry::VERSION && self.telemetry.transport == "shared-memory"
    }
}

/// `vodka.exe rageflow-info`, run like [`probe_version`]; stock VODKA has no such command.
pub fn probe_rageflow_info(exe: &Path) -> Measured<RageflowInfo> {
    match run_quick(exe, &["rageflow-info"]).and_then(|out| RageflowInfo::parse(&out).map_err(|e| format!("{e:#}"))) {
        Ok(i) => Measured::Value(i),
        Err(e) => Measured::unavailable(e),
    }
}

/// Runs `vodka.exe` with `args` from its folder, with no `LARP_*` variables and no
/// window, for at most 15 s; its stdout.
fn run_quick(exe: &Path, args: &[&str]) -> std::result::Result<String, String> {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    if let Some(dir) = exe.parent().filter(|d| !d.as_os_str().is_empty()) {
        cmd.current_dir(dir);
    }
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().to_ascii_uppercase().starts_with("LARP_") {
            cmd.env_remove(&k);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", exe.display()))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(50))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("vodka.exe {} did not finish in 15 s", args.join(" ")));
            }
        }
    }
    let mut out = String::new();
    if let Some(mut s) = child.stdout.take() {
        let _ = s.read_to_string(&mut out);
    }
    Ok(out)
}

/// "vodka 0.8.1" -> "0.8.1".
pub fn parse_version(out: &str) -> Option<String> {
    let line = out.lines().find(|l| !l.trim().is_empty())?.trim();
    let v = line.strip_prefix("vodka ")?.trim();
    (!v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || "-.+".contains(c))).then(|| v.to_owned())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Previous {
    pub root: PathBuf,
    pub version: Option<String>,
    pub build_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeEntry {
    pub name: String,
    pub ownership: Ownership,
    pub root: PathBuf,
    pub flavor: Flavor,
    pub version: Option<String>,
    pub build_id: Option<String>,
    pub cpu_x86_64_v3: bool,
    pub added_at: String,
    /// For a managed runtime: the folder it was copied from.
    pub source: Option<PathBuf>,
    /// For a managed runtime after an update: the copy kept for rollback.
    pub previous: Option<Previous>,
    pub files: Vec<FileRecord>,
}

impl RuntimeEntry {
    pub fn exe(&self) -> PathBuf {
        self.root.join(EXE)
    }
    /// The short form stored in run reports.
    pub fn reference(&self) -> RuntimeRef {
        RuntimeRef {
            name: self.name.clone(),
            flavor: self.flavor,
            version: self.version.clone(),
            build_id: self.build_id.clone(),
            ownership: self.ownership,
        }
    }
}

/// Which runtime a run used, as stored in `run.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuntimeRef {
    pub name: String,
    pub flavor: Flavor,
    pub version: Option<String>,
    pub build_id: Option<String>,
    pub ownership: Ownership,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    pub schema: String,
    pub runtimes: Vec<RuntimeEntry>,
    /// The runtime the GUI starts by default (`rageflow runtime use`). Older
    /// registries have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
}

impl Default for Registry {
    fn default() -> Self {
        Registry {
            schema: REGISTRY_SCHEMA.into(),
            runtimes: Vec::new(),
            active: None,
        }
    }
}

impl Registry {
    pub fn load(home: &Home) -> Result<Registry> {
        let p = home.registry_path();
        match fs::read_to_string(&p) {
            Ok(t) => {
                let r: Registry = serde_json::from_str(&t).with_context(|| format!("reading {}", p.display()))?;
                ensure!(
                    r.schema == REGISTRY_SCHEMA,
                    "{} has schema {:?}, expected {REGISTRY_SCHEMA}",
                    p.display(),
                    r.schema
                );
                Ok(r)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Registry::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", p.display())),
        }
    }

    /// Write through a temporary file and a rename, so a crash never leaves
    /// half a registry.
    pub fn save(&self, home: &Home) -> Result<()> {
        fs::create_dir_all(&home.root).with_context(|| format!("creating {}", home.root.display()))?;
        let p = home.registry_path();
        let tmp = home.root.join("runtimes.json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)? + "\n")?;
        fs::rename(&tmp, &p).with_context(|| format!("writing {}", p.display()))?;
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&RuntimeEntry> {
        self.runtimes.iter().find(|r| r.name == name)
    }

    /// The selected runtime, if it is still registered.
    pub fn active_entry(&self) -> Option<&RuntimeEntry> {
        self.active.as_deref().and_then(|n| self.get(n))
    }

    pub fn require(&self, name: &str) -> Result<&RuntimeEntry> {
        self.get(name).with_context(|| {
            let known: Vec<_> = self.runtimes.iter().map(|r| r.name.as_str()).collect();
            format!(
                "no runtime named {name:?} (known: {}); add one with `rageflow runtime add`",
                if known.is_empty() {
                    "none".to_owned()
                } else {
                    known.join(", ")
                }
            )
        })
    }
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && !name.starts_with(['.', '-'])
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn entry_from(
    name: &str,
    ownership: Ownership,
    root: &Path,
    source: Option<PathBuf>,
    version: Option<String>,
) -> Result<RuntimeEntry> {
    let ins = inspect(root)?;
    ensure!(
        ins.missing_required.is_empty(),
        "{} is not a complete runtime folder: missing {}. Build or extract the full runtime (vodka.exe, D3D12\\D3D12Core.dll, shader-replace\\)",
        root.display(),
        ins.missing_required.join(", ")
    );
    Ok(RuntimeEntry {
        name: name.into(),
        ownership,
        root: root.to_path_buf(),
        flavor: ins.flavor,
        version: version.or(ins.markers.rageflow_version.clone()),
        build_id: ins.markers.build_ids.first().cloned(),
        cpu_x86_64_v3: ins.markers.cpu_x86_64_v3,
        added_at: crate::time::rfc3339(crate::time::now_secs()),
        source,
        previous: None,
        files: manifest(root)?,
    })
}

fn check_new_name(reg: &Registry, name: &str) -> Result<()> {
    ensure!(
        valid_name(name),
        "runtime name {name:?} must be 1-40 letters, digits, - or _, not starting with - or ."
    );
    ensure!(reg.get(name).is_none(), "a runtime named {name:?} already exists");
    Ok(())
}

fn absolute(p: &Path) -> Result<PathBuf> {
    Ok(std::path::absolute(p)?)
}

/// Register an existing runtime folder. RAGEFLOW only reads it.
pub fn add(home: &Home, name: &str, path: &Path, version: Option<String>) -> Result<RuntimeEntry> {
    let mut reg = Registry::load(home)?;
    check_new_name(&reg, name)?;
    let ins = inspect(path)?;
    let root = absolute(&ins.root)?;
    let e = entry_from(name, Ownership::Registered, &root, None, version)?;
    reg.runtimes.push(e.clone());
    reg.save(home)?;
    Ok(e)
}

fn copy_runtime(from: &Path, to: &Path) -> Result<()> {
    for rel in runtime_paths(from)? {
        let dest = to.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(from.join(&rel), &dest).with_context(|| format!("copying {rel}"))?;
    }
    Ok(())
}

/// Copy a build folder into `<home>/runtimes/.staging-*`, check every hash,
/// and return the staging folder.
fn stage(home: &Home, name: &str, from: &Path) -> Result<(PathBuf, Vec<FileRecord>)> {
    let ins = inspect(from)?;
    ensure!(
        ins.missing_required.is_empty(),
        "{} is missing {}",
        ins.root.display(),
        ins.missing_required.join(", ")
    );
    let source = manifest(&ins.root)?;
    let dir = home.runtimes_dir();
    fs::create_dir_all(&dir)?;
    let staging = dir.join(format!(
        ".staging-{name}-{}",
        crate::time::compact(crate::time::now_secs())
    ));
    ensure!(!staging.exists(), "{} already exists", staging.display());
    let result = (|| {
        copy_runtime(&ins.root, &staging)?;
        let copied = manifest(&staging)?;
        ensure!(
            copied == source,
            "the copy differs from {}; nothing was installed",
            ins.root.display()
        );
        Ok(copied)
    })();
    match result {
        Ok(files) => Ok((staging, files)),
        Err(e) => {
            let _ = fs::remove_dir_all(&staging);
            Err(e)
        }
    }
}

/// Copy a runtime build into RAGEFLOW's own folder and register it.
pub fn install(home: &Home, name: &str, from: &Path, version: Option<String>) -> Result<RuntimeEntry> {
    let mut reg = Registry::load(home)?;
    check_new_name(&reg, name)?;
    let target = home.runtimes_dir().join(name);
    ensure!(!target.exists(), "{} already exists", target.display());
    let source = absolute(&inspect(from)?.root)?;
    let (staging, _) = stage(home, name, &source)?;
    fs::rename(&staging, &target).with_context(|| format!("moving the staged runtime to {}", target.display()))?;
    let e = entry_from(name, Ownership::Managed, &absolute(&target)?, Some(source), version)?;
    reg.runtimes.push(e.clone());
    reg.save(home)?;
    Ok(e)
}

/// Replace a managed runtime with a newer build, keeping the old one as
/// `<name>.previous` for a rollback (`rollback`).
pub fn update(home: &Home, name: &str, from: &Path, version: Option<String>) -> Result<RuntimeEntry> {
    let mut reg = Registry::load(home)?;
    let old = reg.require(name)?.clone();
    ensure!(
        old.ownership == Ownership::Managed,
        "{name} is a registered folder RAGEFLOW does not own; register the new build under another name instead"
    );
    let target = managed_dir(home, &old)?;
    let source = absolute(&inspect(from)?.root)?;
    let (staging, _) = stage(home, name, &source)?;
    let keep = home.runtimes_dir().join(format!("{name}.previous"));
    if keep.exists() {
        fs::remove_dir_all(&keep).with_context(|| format!("removing the older rollback copy {}", keep.display()))?;
    }
    fs::rename(&target, &keep).with_context(|| format!("keeping {} for rollback", target.display()))?;
    if let Err(e) = fs::rename(&staging, &target) {
        let _ = fs::rename(&keep, &target);
        let _ = fs::remove_dir_all(&staging);
        return Err(e).context("installing the new build; the old one was put back");
    }
    let mut e = entry_from(name, Ownership::Managed, &target, Some(source), version)?;
    e.added_at = old.added_at.clone();
    e.previous = Some(Previous {
        root: absolute(&keep)?,
        version: old.version.clone(),
        build_id: old.build_id.clone(),
    });
    let slot = reg.runtimes.iter_mut().find(|r| r.name == name).unwrap();
    *slot = e.clone();
    reg.save(home)?;
    Ok(e)
}

/// Put back the copy `update` kept.
pub fn rollback(home: &Home, name: &str) -> Result<RuntimeEntry> {
    let mut reg = Registry::load(home)?;
    let cur = reg.require(name)?.clone();
    ensure!(cur.ownership == Ownership::Managed, "{name} is not managed by RAGEFLOW");
    let target = managed_dir(home, &cur)?;
    let keep = home.runtimes_dir().join(format!("{name}.previous"));
    ensure!(keep.is_dir(), "{name} has no previous build to go back to");
    let undone = home.runtimes_dir().join(format!(
        ".rolled-back-{name}-{}",
        crate::time::compact(crate::time::now_secs())
    ));
    fs::rename(&target, &undone)?;
    fs::rename(&keep, &target)?;
    fs::remove_dir_all(&undone).with_context(|| format!("removing {}", undone.display()))?;
    let mut e = entry_from(
        name,
        Ownership::Managed,
        &target,
        cur.source.clone(),
        cur.previous.as_ref().and_then(|p| p.version.clone()),
    )?;
    e.added_at = cur.added_at.clone();
    let slot = reg.runtimes.iter_mut().find(|r| r.name == name).unwrap();
    *slot = e.clone();
    reg.save(home)?;
    Ok(e)
}

/// The folder of a managed runtime, checked to be `<home>/runtimes/<name>`.
fn managed_dir(home: &Home, e: &RuntimeEntry) -> Result<PathBuf> {
    let base = fs::canonicalize(home.runtimes_dir()).context("RAGEFLOW's runtimes folder is missing")?;
    let dir = fs::canonicalize(&e.root).with_context(|| format!("{} is missing", e.root.display()))?;
    ensure!(
        dir.parent() == Some(base.as_path()) && dir.file_name().is_some_and(|n| n == e.name.as_str()),
        "{} is not RAGEFLOW's own folder for {}; refusing to change it",
        dir.display(),
        e.name
    );
    Ok(dir)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Removed {
    pub name: String,
    pub ownership: Ownership,
    /// Folders deleted. Always empty for a registered runtime.
    pub deleted: Vec<PathBuf>,
}

/// Forget a runtime. A registered folder is never touched. A managed one is
/// deleted (with its rollback copy) only when `delete_files` is true.
pub fn remove(home: &Home, name: &str, delete_files: bool) -> Result<Removed> {
    let mut reg = Registry::load(home)?;
    let e = reg.require(name)?.clone();
    let mut deleted = Vec::new();
    if e.ownership == Ownership::Managed && delete_files {
        let dir = managed_dir(home, &e)?;
        fs::remove_dir_all(&dir).with_context(|| format!("deleting {}", dir.display()))?;
        deleted.push(dir);
        let keep = home.runtimes_dir().join(format!("{name}.previous"));
        if keep.is_dir() {
            fs::remove_dir_all(&keep)?;
            deleted.push(keep);
        }
    }
    reg.runtimes.retain(|r| r.name != name);
    if reg.active.as_deref() == Some(name) {
        reg.active = None;
    }
    reg.save(home)?;
    Ok(Removed {
        name: name.into(),
        ownership: e.ownership,
        deleted,
    })
}

/// Select the runtime runs start by default, or clear the choice with `None`.
pub fn set_active(home: &Home, name: Option<&str>) -> Result<Registry> {
    let mut reg = Registry::load(home)?;
    if let Some(n) = name {
        reg.require(n)?;
    }
    reg.active = name.map(str::to_owned);
    reg.save(home)?;
    Ok(reg)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VerifyReport {
    pub name: String,
    pub ok: bool,
    pub missing_required: Vec<String>,
    pub missing: Vec<String>,
    pub changed: Vec<String>,
    pub added: Vec<String>,
    pub build_id_now: Option<String>,
}

/// Check a runtime's files against the manifest recorded when it was added.
pub fn verify(e: &RuntimeEntry) -> Result<VerifyReport> {
    ensure!(e.root.is_dir(), "{} no longer exists", e.root.display());
    let ins = inspect(&e.root)?;
    let now = manifest(&e.root)?;
    let missing: Vec<String> = e
        .files
        .iter()
        .filter(|f| !now.iter().any(|n| n.path == f.path))
        .map(|f| f.path.clone())
        .collect();
    let changed: Vec<String> = e
        .files
        .iter()
        .filter(|f| now.iter().any(|n| n.path == f.path && n != *f))
        .map(|f| f.path.clone())
        .collect();
    let added: Vec<String> = now
        .iter()
        .filter(|n| !e.files.iter().any(|f| f.path == n.path))
        .map(|n| n.path.clone())
        .collect();
    let ok = ins.missing_required.is_empty() && missing.is_empty() && changed.is_empty() && added.is_empty();
    Ok(VerifyReport {
        name: e.name.clone(),
        ok,
        missing_required: ins.missing_required,
        missing,
        changed,
        added,
        build_id_now: ins.markers.build_ids.first().cloned(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    Fatal,
    Warn,
    Ok,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub level: Level,
    pub text: String,
}

fn check(level: Level, text: impl Into<String>) -> Check {
    Check {
        level,
        text: text.into(),
    }
}

/// Free space on the drive holding `path`, in GiB.
#[cfg(windows)]
pub fn free_gib(path: &Path) -> Option<f64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;
    let dir = path.ancestors().find(|p| p.is_dir())?;
    let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    if !wide.ends_with(&[b'\\' as u16]) {
        wide.push(b'\\' as u16);
    }
    wide.push(0);
    let mut free = 0u64;
    // SAFETY: a NUL-terminated path and a valid out pointer.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }.ok()?;
    Some(free as f64 / (1u64 << 30) as f64)
}

#[cfg(not(windows))]
pub fn free_gib(_: &Path) -> Option<f64> {
    None
}

/// Checks before starting `vodka.exe` from `root`. Any `Fatal` stops the run.
pub fn preflight(root: &Path, title_exe: &Path, cache_dir: &Path) -> Vec<Check> {
    let mut out = Vec::new();
    match inspect(root) {
        Ok(ins) => {
            if ins.missing_required.is_empty() {
                out.push(check(Level::Ok, "runtime files present"));
            }
            for id in &ins.missing_required {
                let what = COMPONENTS.iter().find(|c| c.id == id).map_or("", |c| c.what);
                out.push(check(
                    Level::Fatal,
                    format!("missing {id} in {}: {what}", root.display()),
                ));
            }
            if ins.markers.cpu_x86_64_v3 {
                let lacks = host_lacks_x86_64_v3();
                if !lacks.is_empty() {
                    out.push(check(
                        Level::Fatal,
                        format!(
                            "this vodka.exe needs an x86-64-v3 CPU; this CPU lacks {}",
                            lacks.join(", ")
                        ),
                    ));
                }
            }
            for w in ins.warnings {
                out.push(check(Level::Warn, w));
            }
        }
        Err(e) => out.push(check(Level::Fatal, format!("{e:#}"))),
    }
    if !title_exe.is_file() {
        out.push(check(
            Level::Fatal,
            format!("the title executable {} does not exist", title_exe.display()),
        ));
    }
    match free_gib(cache_dir) {
        Some(g) if g < 20.0 => out.push(check(
            Level::Warn,
            format!("only {g:.0} GiB free for the shader cache; VODKA asks for at least 20 GiB"),
        )),
        Some(g) => out.push(check(Level::Ok, format!("{g:.0} GiB free for the shader cache"))),
        None => {}
    }
    out
}

/// A shared hold on VODKA's own installation lock, while a run uses that
/// folder. VODKA's launcher opens `.vodka-install.lock` with no sharing while
/// it plays or updates; RAGEFLOW opens the same file the same way, so neither
/// replaces files under the other. The file is never created or deleted here:
/// a folder without it (any build RAGEFLOW manages) needs no lock.
#[derive(Debug)]
pub struct InstallLease(#[allow(dead_code)] Option<fs::File>);

pub fn lease(root: &Path) -> Result<InstallLease> {
    let p = root.join(INSTALL_LOCK);
    if !p.is_file() {
        return Ok(InstallLease(None));
    }
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(0);
    }
    match opts.open(&p) {
        Ok(f) => Ok(InstallLease(Some(f))),
        #[cfg(windows)]
        Err(e) if e.raw_os_error() == Some(32) => bail!(
            "VODKA's launcher is using {} (playing or updating); close it and try again",
            root.display()
        ),
        Err(e) => Err(e).with_context(|| format!("opening {}", p.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    use crate::testutil::fake_runtime;

    #[test]
    fn rageflow_info_is_read_and_checked() {
        let out = r#"{"schema":"vodka-rageflow-info/1","fork":"VODKA-RAGEFLOW","fork_version":"0.1.0","runtime_version":"0.8.1","build_id":"abc-1","upstream":"skuza-oss/vodka v0.8.1 da4549a","telemetry":{"version":1,"transport":"shared-memory","section":"Local\\VODKA-RAGEFLOW-<pid>","bytes":2097664,"frame_record_bytes":64,"frame_capacity":16384,"status_record_bytes":1024,"status_capacity":1024},"switches":[{"name":"LARP_RF_TELEMETRY","default":"0","description":"x","cache_impact":"none"}]}"#;
        let i = RageflowInfo::parse(&format!("noise\n{out}\n")).unwrap();
        assert_eq!((i.fork_version.as_str(), i.telemetry.version), ("0.1.0", 1));
        assert!(i.telemetry_supported());
        assert_eq!(i.switches[0].name, "LARP_RF_TELEMETRY");
        assert!(RageflowInfo::parse("vodka 0.8.1").is_err());
        assert!(RageflowInfo::parse(&out.replace("info/1", "info/9")).is_err());
    }

    #[test]
    fn markers_are_read_from_bytes() {
        let m = scan_markers(
            b"xx VODKA-BUILD-ID:da4549a1b2c3-20261219120000; yy VODKA-CPU:x86-64-v3; VODKA-RAGEFLOW:0.1.0;",
        );
        assert_eq!(m.build_ids, vec!["da4549a1b2c3-20261219120000"]);
        assert!(m.cpu_x86_64_v3);
        assert_eq!(m.rageflow_version.as_deref(), Some("0.1.0"));
        let none = scan_markers(b"VODKA-BUILD-ID:; VODKA-BUILD-ID:bad value;");
        assert!(none.build_ids.is_empty());
        assert_eq!(parse_version("vodka 0.8.1\n").as_deref(), Some("0.8.1"));
        assert_eq!(parse_version("something else"), None);
    }

    #[test]
    fn inspect_checks_the_layout() {
        let s = Scratch::new("rt-inspect");
        let root = fake_runtime(&s.0.join("vodka"), "dev");
        let ins = inspect(&root).unwrap();
        assert!(ins.missing_required.is_empty(), "{ins:?}");
        assert_eq!(ins.flavor, Flavor::Upstream);
        fs::remove_file(root.join("D3D12/D3D12Core.dll")).unwrap();
        assert_eq!(inspect(&root).unwrap().missing_required, vec!["agility"]);
        assert!(
            inspect(&root.join("vodka-launcher.exe")).is_err(),
            "a launcher is refused"
        );
        assert!(inspect(&s.0.join("nothing")).is_err());
    }

    #[test]
    fn manifest_leaves_out_personal_data_and_launchers() {
        let s = Scratch::new("rt-manifest");
        let root = fake_runtime(&s.0.join("vodka"), "dev");
        let paths: Vec<String> = manifest(&root).unwrap().into_iter().map(|f| f.path).collect();
        assert_eq!(
            paths,
            vec![
                "D3D12/D3D12Core.dll",
                "shader-replace/0123456789abcdef.compute.dxil",
                "vodka.exe"
            ]
        );
    }

    #[test]
    fn registered_runtime_is_only_read() {
        let s = Scratch::new("rt-add");
        let home = Home::at(s.0.join("home"));
        let root = fake_runtime(&s.0.join("upstream"), "da4549a1b2c3-20261219120000");
        let e = add(&home, "upstream", &root, Some("0.8.1".into())).unwrap();
        assert_eq!(e.ownership, Ownership::Registered);
        assert_eq!(e.build_id.as_deref(), Some("da4549a1b2c3-20261219120000"));
        assert!(add(&home, "upstream", &root, None).is_err(), "names are unique");
        assert!(add(&home, "../x", &root, None).is_err());
        assert!(verify(&e).unwrap().ok);
        fs::write(root.join("shader-replace/0123456789abcdef.compute.dxil"), b"other").unwrap();
        fs::write(root.join("SDL3.dll"), b"sdl").unwrap();
        let v = verify(&e).unwrap();
        assert!(!v.ok);
        assert_eq!(v.changed, vec!["shader-replace/0123456789abcdef.compute.dxil"]);
        assert_eq!(v.added, vec!["SDL3.dll"]);
        let r = remove(&home, "upstream", true).unwrap();
        assert!(r.deleted.is_empty(), "a registered folder is never deleted");
        assert!(root.join(EXE).is_file());
        assert!(Registry::load(&home).unwrap().runtimes.is_empty());
    }

    #[test]
    fn managed_install_update_rollback_remove() {
        let s = Scratch::new("rt-managed");
        let home = Home::at(s.0.join("home"));
        let b1 = fake_runtime(&s.0.join("build1"), "aaaaaaaaaaaa-20261220100000");
        let e = install(&home, "rageflow", &b1, None).unwrap();
        assert_eq!(e.ownership, Ownership::Managed);
        let dir = home.runtimes_dir().join("rageflow");
        assert!(dir.join(EXE).is_file());
        assert!(!dir.join("data").exists(), "personal data is not copied");
        assert!(!dir.join("vodka-launcher.exe").exists(), "no launcher is copied");
        assert!(verify(&e).unwrap().ok);

        let b2 = fake_runtime(&s.0.join("build2"), "bbbbbbbbbbbb-20261220110000");
        let e2 = update(&home, "rageflow", &b2, None).unwrap();
        assert_eq!(e2.build_id.as_deref(), Some("bbbbbbbbbbbb-20261220110000"));
        assert_eq!(
            e2.previous.as_ref().unwrap().build_id.as_deref(),
            Some("aaaaaaaaaaaa-20261220100000")
        );
        let back = rollback(&home, "rageflow").unwrap();
        assert_eq!(back.build_id.as_deref(), Some("aaaaaaaaaaaa-20261220100000"));

        let mut broken = b2.clone();
        broken.push("missing");
        assert!(update(&home, "rageflow", &broken, None).is_err());
        assert!(dir.join(EXE).is_file(), "a failed update leaves the runtime in place");
        let staging_left = fs::read_dir(home.runtimes_dir())
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().starts_with(".staging"));
        assert!(!staging_left);

        let r = remove(&home, "rageflow", true).unwrap();
        assert_eq!(r.deleted.len(), 1);
        assert!(!dir.exists());
        assert!(
            b1.join(EXE).is_file() && b2.join(EXE).is_file(),
            "the build folders stay"
        );
    }

    #[test]
    fn active_runtime_is_selected_and_cleared_on_remove() {
        let s = Scratch::new("rt-active");
        let home = Home::at(s.0.join("home"));
        let root = fake_runtime(&s.0.join("upstream"), "dev");
        add(&home, "upstream", &root, None).unwrap();
        assert!(Registry::load(&home).unwrap().active_entry().is_none());
        assert!(set_active(&home, Some("nope")).is_err(), "only a registered runtime");
        set_active(&home, Some("upstream")).unwrap();
        let reg = Registry::load(&home).unwrap();
        assert_eq!(reg.active_entry().map(|e| e.name.as_str()), Some("upstream"));
        remove(&home, "upstream", false).unwrap();
        assert_eq!(Registry::load(&home).unwrap().active, None);
        // A registry written before `active` existed still loads.
        fs::write(
            home.registry_path(),
            format!("{{\"schema\":\"{REGISTRY_SCHEMA}\",\"runtimes\":[]}}"),
        )
        .unwrap();
        assert_eq!(Registry::load(&home).unwrap().active, None);
    }

    #[test]
    fn a_tampered_registry_cannot_point_deletes_elsewhere() {
        let s = Scratch::new("rt-tamper");
        let home = Home::at(s.0.join("home"));
        let b1 = fake_runtime(&s.0.join("build1"), "dev");
        install(&home, "rageflow", &b1, None).unwrap();
        let mut reg = Registry::load(&home).unwrap();
        reg.runtimes[0].root = b1.clone();
        reg.save(&home).unwrap();
        assert!(remove(&home, "rageflow", true).is_err());
        assert!(b1.join(EXE).is_file());
    }

    #[test]
    fn preflight_names_what_is_missing() {
        let s = Scratch::new("rt-preflight");
        let root = fake_runtime(&s.0.join("vodka"), "dev");
        fs::remove_dir_all(root.join("shader-replace")).unwrap();
        let checks = preflight(&root, &s.0.join("game/game_scarlett_master.exe"), &s.0.join("cache"));
        let fatal: Vec<_> = checks
            .iter()
            .filter(|c| c.level == Level::Fatal)
            .map(|c| c.text.as_str())
            .collect();
        assert_eq!(fatal.len(), 2, "{fatal:?}");
        assert!(fatal[0].contains("shader-replace"));
        assert!(fatal[1].contains("title executable"));
        assert!(lease(&root).unwrap().0.is_none(), "no lock file: nothing to hold");
        fs::write(root.join(INSTALL_LOCK), b"").unwrap();
        assert!(lease(&root).unwrap().0.is_some());
    }

    #[test]
    fn home_location() {
        let v = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string())
        };
        assert_eq!(
            Home::locate(&v(&[("RAGEFLOW_HOME", "D:/rf"), ("LOCALAPPDATA", "C:/x")]))
                .unwrap()
                .root,
            PathBuf::from("D:/rf")
        );
        assert_eq!(
            Home::locate(&v(&[("LOCALAPPDATA", "C:/x")])).unwrap().root,
            PathBuf::from("C:/x").join("RAGEFLOW")
        );
        assert!(Home::locate(&v(&[])).is_err());
    }
}
