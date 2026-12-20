//! Runtime configuration RAGEFLOW knows how to set, and the profile copies it
//! sets them in.
//!
//! The catalog lists only options found in VODKA v0.8.1 (`da4549a`) during
//! Phase 1 (RESEARCH.md §5, RUNTIME_OPPORTUNITIES.md §3, ARCHITECTURE.md A.6
//! and A.8). Each entry says what it does, as far as that research shows, what
//! it costs the shader cache, and how much is known about it. Nothing is
//! measured here: an option's effect on this PC is only known from a
//! RAGEFLOW comparison of runs with and without it.
//!
//! Where changes go:
//! - `settings.ini` keys are written to the named profile's own copy,
//!   `<home>/profiles/<name>/data/7952987A/settings.ini`.
//! - `LARP_*` variables are saved on the profile, in
//!   `<home>/profiles/<name>/rageflow.json`, and given to `vodka.exe` by
//!   [`crate::session::prepare`] for runs that use the profile.
//!
//! The player's own VODKA data folder is never written. Every change first
//! copies both files to `<home>/profiles/<name>/backups/<time>/`, and
//! [`restore`] puts a backup back. Nothing is ever applied automatically:
//! [`apply`] changes only the keys it is given, and options that are
//! experimental or have a reported problem need `confirm_experimental`.

use crate::profile::{Ini, TITLE_DIR, profile_data_dir};
use crate::runtime::Home;
use crate::scenario::RESERVED_ENV;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// A `settings.ini` key of the title, read by VODKA at start.
    Setting,
    /// A `LARP_*` environment variable for `vodka.exe`.
    Env,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status {
    /// A normal setting, or a choice VODKA's own launcher offers.
    Supported,
    /// Off by default in VODKA, no measured verdict yet, or marked untested in
    /// VODKA's source. Needs an explicit confirmation to set.
    Experimental,
    /// A problem has been reported with it. Needs an explicit confirmation.
    Caution,
    /// RAGEFLOW refuses to set it (the reason is in `notes`).
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CacheImpact {
    /// Documented not to change pipelines.
    None,
    /// A new `LARP_*` value changes the warm-manifest identity unless VODKA
    /// lists the variable as runtime-only: the next start re-describes
    /// pipelines, while translations and driver blobs still load from disk.
    ManifestRekey,
    /// Changes shader translations: the whole translation cache rebuilds.
    FullRebuild,
    /// Not documented. The first run after a change may compile shaders; the
    /// cold-cache check keeps such a run out of comparisons.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OptionInfo {
    pub key: &'static str,
    pub kind: Kind,
    pub area: &'static str,
    /// What it does, from the research.
    pub what: &'static str,
    /// Accepted values, where the research shows them.
    pub values: &'static str,
    pub status: Status,
    pub cache: CacheImpact,
    /// Known problems, evidence and where the facts come from.
    pub notes: &'static str,
}

/// Every option applies the next time `vodka.exe` starts.
pub const RESTART: &str = "Applies the next time vodka.exe starts. A game that is already running is not changed.";

const ON_SWITCH: &str = "1 turns it on; off by default";

macro_rules! opt {
    ($key:literal, $kind:ident, $area:literal, $what:literal, $values:expr, $status:ident, $cache:ident, $notes:literal) => {
        OptionInfo {
            key: $key,
            kind: Kind::$kind,
            area: $area,
            what: $what,
            values: $values,
            status: Status::$status,
            cache: CacheImpact::$cache,
            notes: $notes,
        }
    };
}

/// The catalog, in display order.
pub const CATALOG: &[OptionInfo] = &[
    // Title settings VODKA reads from settings.ini.
    opt!(
        "taa",
        Setting,
        "Image quality",
        "The title's own temporal anti-aliasing pass (TAA2). With DLSS, FSR or XeSS active, VODKA still runs it, so the upscaler and TAA2 may both work on the same frame.",
        "0 turns it off",
        Supported,
        None,
        "VODKA issue #860 (RTX 3060 12 GB) reported about +6% with taa = 0 and DLSS, with some shimmer. Not measured on this PC. RUNTIME_OPPORTUNITIES.md G1."
    ),
    opt!(
        "upscaler",
        Setting,
        "Image quality",
        "Which upscaler the runtime uses (DLSS, FSR or XeSS, as VODKA's settings.ini names them).",
        "as VODKA writes it in settings.ini",
        Supported,
        Unknown,
        "A settings trade-off, not an optimization: compare runs with the same upscaler."
    ),
    opt!(
        "upscaler_mode",
        Setting,
        "Image quality",
        "The upscaler's quality mode (render resolution).",
        "as VODKA writes it in settings.ini",
        Supported,
        Unknown,
        "A settings trade-off: lower modes render fewer pixels."
    ),
    opt!(
        "ray_reconstruction",
        Setting,
        "Image quality",
        "Ray reconstruction for the upscaler, where the upscaler offers it.",
        "as VODKA writes it in settings.ini",
        Supported,
        Unknown,
        ""
    ),
    opt!(
        "draw_scale",
        Setting,
        "Detail",
        "Scales the title's lod_scale, grass_lod and small_cull_threshold together: how far detail is drawn.",
        "a scale factor",
        Supported,
        Unknown,
        "BOTTLENECKS.md plans a lod_scale 1.0 vs 0.75 comparison. A settings trade-off."
    ),
    opt!(
        "crowd_density",
        Setting,
        "Detail",
        "How many pedestrians the title spawns.",
        "as VODKA writes it in settings.ini",
        Supported,
        Unknown,
        ""
    ),
    opt!(
        "traffic_density",
        Setting,
        "Detail",
        "How much traffic the title spawns.",
        "as VODKA writes it in settings.ini",
        Supported,
        Unknown,
        ""
    ),
    opt!(
        "texture_detail",
        Setting,
        "Detail",
        "Texture detail level.",
        "as VODKA writes it in settings.ini",
        Supported,
        Unknown,
        ""
    ),
    opt!(
        "global_illumination_quality",
        Setting,
        "Raw title fields",
        "Global illumination quality field of the title.",
        "as VODKA writes it in settings.ini",
        Experimental,
        Unknown,
        "Marked untested in VODKA's settings.rs (lines 1010-1080)."
    ),
    opt!(
        "directional_shadow_quality",
        Setting,
        "Raw title fields",
        "Sun shadow quality field of the title.",
        "as VODKA writes it in settings.ini",
        Experimental,
        Unknown,
        "Marked untested in VODKA's settings.rs."
    ),
    opt!(
        "local_shadow_quality",
        Setting,
        "Raw title fields",
        "Local light shadow quality field of the title.",
        "as VODKA writes it in settings.ini",
        Experimental,
        Unknown,
        "Marked untested in VODKA's settings.rs."
    ),
    opt!(
        "rt_directional_shadows",
        Setting,
        "Raw title fields",
        "Ray-traced sun shadows field of the title.",
        "as VODKA writes it in settings.ini",
        Experimental,
        Unknown,
        "Marked untested in VODKA's settings.rs."
    ),
    opt!(
        "rt_local_shadows",
        Setting,
        "Raw title fields",
        "Ray-traced local light shadows field of the title.",
        "as VODKA writes it in settings.ini",
        Experimental,
        Unknown,
        "Marked untested in VODKA's settings.rs."
    ),
    opt!(
        "volumetrics_quality",
        Setting,
        "Raw title fields",
        "Volumetric fog and light quality field of the title.",
        "as VODKA writes it in settings.ini",
        Experimental,
        Unknown,
        "Marked untested in VODKA's settings.rs."
    ),
    opt!(
        "bvh_quality",
        Setting,
        "Raw title fields",
        "Ray-tracing acceleration structure quality field of the title.",
        "as VODKA writes it in settings.ini",
        Experimental,
        Unknown,
        "Marked untested in VODKA's settings.rs."
    ),
    opt!(
        "reflection_quality",
        Setting,
        "Raw title fields",
        "Reflection quality field of the title.",
        "",
        Blocked,
        Unknown,
        "A crash was reported with this field, so RAGEFLOW does not set it (RUNTIME_OPPORTUNITIES.md §3)."
    ),
    // Choices VODKA's own launcher offers (ARCHITECTURE.md A.8).
    opt!(
        "LARP_RT",
        Env,
        "Launcher choices",
        "Ray tracing mode. RAGEFLOW gives VODKA's launcher default.",
        "RAGEFLOW's default is hardware",
        Supported,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_LAZY_PIPELINES",
        Env,
        "Launcher choices",
        "Whether pipelines are made lazily. RAGEFLOW gives VODKA's launcher default.",
        "RAGEFLOW's default is 0",
        Supported,
        ManifestRekey,
        "Also listed in RESEARCH.md §5 as a switch with no measured verdict."
    ),
    opt!(
        "LARP_VSYNC",
        Env,
        "Launcher choices",
        "Vertical sync, as VODKA's launcher sets it when you change that choice.",
        "as VODKA's launcher sets it",
        Supported,
        ManifestRekey,
        "VSync caps the frame rate; benchmark with it off unless you are testing it."
    ),
    opt!(
        "LARP_NO_TEARING",
        Env,
        "Launcher choices",
        "The launcher's tearing choice.",
        "as VODKA's launcher sets it",
        Supported,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_ASYNC_COMPUTE",
        Env,
        "Launcher choices",
        "Async compute. VODKA's launcher sets 0 when you turn it off.",
        "0 turns it off",
        Supported,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_SUBRENDER_WORKERS",
        Env,
        "Launcher choices",
        "Number of sub-render worker threads.",
        "a thread count",
        Supported,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_KEPT_MIPS_MB",
        Env,
        "Memory and streaming",
        "Memory kept for texture mip levels.",
        "MB",
        Supported,
        ManifestRekey,
        "A sizing knob where 32 GB of RAM may allow more (RESEARCH.md §5). Needs fast-drive and city runs."
    ),
    opt!(
        "LARP_DSTORAGE_CACHE_GB",
        Env,
        "Memory and streaming",
        "Size of VODKA's DirectStorage decode store.",
        "GB",
        Supported,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_MIP_BIAS",
        Env,
        "Image quality",
        "Texture mip bias.",
        "as VODKA's launcher sets it",
        Supported,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_RESOLUTION",
        Env,
        "Image quality",
        "Output resolution.",
        "as VODKA's launcher sets it",
        Supported,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_DLSS_PRESET",
        Env,
        "Image quality",
        "DLSS preset.",
        "as VODKA's launcher sets it",
        Supported,
        ManifestRekey,
        ""
    ),
    // Diagnostics.
    opt!(
        "LARP_CARD_TIMES",
        Env,
        "Diagnostics",
        "Prints GPU timestamp zones per kind of work with each frame line.",
        "1 turns it on",
        Supported,
        ManifestRekey,
        "Adds GPU timing work; use it to find where GPU time goes, not in scored comparisons."
    ),
    opt!(
        "LARP_EVIDENCE_TELEMETRY",
        Env,
        "Diagnostics",
        "VODKA's release-verification channel.",
        "",
        Blocked,
        Unknown,
        "Needs a matching release inventory and stops vodka.exe from starting when the check fails (ARCHITECTURE.md A.6)."
    ),
    // Off-by-default switches with no measured verdict (RESEARCH.md §5, RUNTIME_OPPORTUNITIES.md §3).
    opt!(
        "LARP_SUBMIT_AHEAD",
        Env,
        "Queues and submission",
        "Submits GPU work ahead.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        "G7 candidate."
    ),
    opt!(
        "LARP_ASYNC_CLOSE",
        Env,
        "Queues and submission",
        "Closes command lists asynchronously.",
        ON_SWITCH,
        Caution,
        ManifestRekey,
        "VODKA's ENG-0004 lesson: worse p99 on an 8 GB, 6-core PC."
    ),
    opt!(
        "LARP_INDIRECT_ADAPTIVE_SPLIT",
        Env,
        "Queues and submission",
        "Splits indirect execution adaptively instead of a fixed number of parts (FinalGather runs in 6 parts even when empty).",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        "G7 candidate."
    ),
    opt!(
        "LARP_TEXTURE_ASYNC_UPLOAD",
        Env,
        "Queues and submission",
        "Uploads textures asynchronously.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_RT_SCOPED_BARRIERS",
        Env,
        "Ray tracing",
        "Scoped barriers between ray-tracing acceleration structure builds.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        "G6 candidate. NVIDIA hangs were seen around compaction and refit in VODKA's rt.rs."
    ),
    opt!(
        "LARP_RT_FAST_TRACE",
        Env,
        "Ray tracing",
        "A faster ray-tracing path.",
        "all",
        Caution,
        ManifestRekey,
        "Caused holes in RT shadows: check the image as well as the frame rate."
    ),
    opt!(
        "LARP_CBV_SCRATCH_REUSE",
        Env,
        "Memory",
        "Reuses constant-buffer scratch memory.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_COPY_SLAB_BINS",
        Env,
        "Memory",
        "Bins copy slabs.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_POOL_PACK",
        Env,
        "Memory",
        "Packs memory pools.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_GEOMETRY_FULLEST_FIRST",
        Env,
        "Memory",
        "Fills the fullest geometry heaps first.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_OPT_RELEASE_HELD",
        Env,
        "Memory",
        "An opt-in VODKA memory optimization (release held resources).",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_OPT_FEED_UNLOCKED",
        Env,
        "Memory",
        "An opt-in VODKA optimization (unlocked feed).",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_OPT_VIEW_MIRROR",
        Env,
        "Memory",
        "An opt-in VODKA optimization (view mirror).",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_TEXTURE_AT_CACHE",
        Env,
        "Memory",
        "An opt-in texture cache.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_KEEP_GRAPHICS_PIPELINES",
        Env,
        "Memory",
        "Keeps graphics pipelines around.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_ADAPTIVE_MIP_LIMITS",
        Env,
        "Memory and streaming",
        "Adapts mip limits.",
        ON_SWITCH,
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_INFLATE_CACHE_MB",
        Env,
        "Memory and streaming",
        "Size of the RAM cache for inflated (decompressed) data.",
        "MB",
        Experimental,
        ManifestRekey,
        "A sizing knob where 32 GB of RAM may allow more."
    ),
    opt!(
        "LARP_DSTORAGE_WORKERS",
        Env,
        "Memory and streaming",
        "Number of DirectStorage workers.",
        "a thread count",
        Experimental,
        ManifestRekey,
        ""
    ),
    opt!(
        "LARP_IN_WORLD_PIPELINE_WORKERS",
        Env,
        "Memory and streaming",
        "Number of pipeline compile workers in the world (two by default, below-normal priority).",
        "a thread count",
        Experimental,
        ManifestRekey,
        ""
    ),
    // Translator switches: these change translations.
    opt!(
        "LARP_HOST_FLOAT",
        Env,
        "Shader translator",
        "A shader translator switch.",
        ON_SWITCH,
        Experimental,
        FullRebuild,
        "Changes translations: every A/B costs a full translation cache rebuild."
    ),
    opt!(
        "LARP_PIXEL_WAVE_SKIP",
        Env,
        "Shader translator",
        "Skips pixel waves whose pixels were all killed (on NVIDIA, killed pixels keep running with their quad).",
        ON_SWITCH,
        Experimental,
        FullRebuild,
        "G9 candidate. Changes translations: a full translation cache rebuild."
    ),
    opt!(
        "LARP_LOOP_EXIT",
        Env,
        "Shader translator",
        "A shader translator switch for loop exits.",
        ON_SWITCH,
        Experimental,
        FullRebuild,
        "Changes translations: a full translation cache rebuild."
    ),
    opt!(
        "LARP_UNIFORM_FIRST_LANE",
        Env,
        "Shader translator",
        "A shader translator switch for uniform values.",
        ON_SWITCH,
        Experimental,
        FullRebuild,
        "Changes translations: a full translation cache rebuild."
    ),
];

pub fn find(key: &str) -> Option<&'static OptionInfo> {
    CATALOG.iter().find(|o| o.key.eq_ignore_ascii_case(key))
}

/// What RAGEFLOW gives `vodka.exe` when nothing else sets it
/// ([`crate::runner::launch_env`] and [`crate::runner::run_env`]).
pub const LAUNCH_DEFAULTS: &[(&str, &str)] = &[
    ("LARP_RT", "hardware"),
    ("LARP_LAZY_PIPELINES", "0"),
    ("LARP_ULTRAWIDE", "0"),
    ("LARP_PERF_OVERLAY", "0"),
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileOverrides {
    /// `LARP_*` variables given to `vodka.exe` for runs with this profile.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

fn profile_dir(home: &Home, name: &str) -> Result<PathBuf> {
    ensure!(crate::runtime::valid_name(name), "{name:?} is not a profile name");
    let d = home.profiles_dir().join(name);
    ensure!(
        profile_data_dir(home, name).is_dir(),
        "no profile named {name:?}; import one first"
    );
    Ok(d)
}

fn settings_path(home: &Home, name: &str) -> PathBuf {
    profile_data_dir(home, name).join(TITLE_DIR).join("settings.ini")
}

fn overrides_path(home: &Home, name: &str) -> PathBuf {
    home.profiles_dir().join(name).join("rageflow.json")
}

fn load_overrides(home: &Home, name: &str) -> Result<ProfileOverrides> {
    let p = overrides_path(home, name);
    match fs::read_to_string(&p) {
        Ok(t) => serde_json::from_str(&t).with_context(|| format!("reading {}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(ProfileOverrides::default()),
        Err(e) => Err(e).with_context(|| format!("reading {}", p.display())),
    }
}

/// The variables saved on a profile. Empty for a profile without any.
pub fn profile_env(home: &Home, name: &str) -> Result<BTreeMap<String, String>> {
    profile_dir(home, name)?;
    Ok(load_overrides(home, name)?.env)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// Set in the profile's settings.ini.
    Settings,
    /// Saved on the profile.
    Profile,
    /// RAGEFLOW's launch default.
    LaunchDefault,
    /// Not set: VODKA's own default applies.
    NotSet,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OptionState {
    pub info: OptionInfo,
    pub value: Option<String>,
    pub source: Source,
}

/// Every catalog option with its value in the profile.
pub fn current(home: &Home, profile: &str) -> Result<Vec<OptionState>> {
    profile_dir(home, profile)?;
    let ini = match fs::read_to_string(settings_path(home, profile)) {
        Ok(t) => Ini::parse(&t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ini::default(),
        Err(e) => return Err(e).context("reading the profile's settings.ini"),
    };
    let env = load_overrides(home, profile)?.env;
    Ok(CATALOG
        .iter()
        .map(|o| {
            let (value, source) = match o.kind {
                Kind::Setting => match ini.get(o.key) {
                    Some(v) => (Some(v.to_owned()), Source::Settings),
                    None => (None, Source::NotSet),
                },
                Kind::Env => match env.get(o.key) {
                    Some(v) => (Some(v.clone()), Source::Profile),
                    None => match LAUNCH_DEFAULTS.iter().find(|(k, _)| *k == o.key) {
                        Some((_, v)) => (Some((*v).to_owned()), Source::LaunchDefault),
                        None => (None, Source::NotSet),
                    },
                },
            };
            OptionState {
                info: o.clone(),
                value,
                source,
            }
        })
        .collect())
}

/// One change: set `key` to `value`, or remove it with `None` (back to the
/// default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub key: String,
    pub value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Applied {
    /// The backup taken before the change, for [`restore`].
    pub backup: String,
    pub changed: Vec<String>,
    pub restart: String,
    /// Cache notes for the options changed.
    pub cache_notes: Vec<String>,
}

fn cache_note(o: &OptionInfo) -> Option<String> {
    Some(match o.cache {
        CacheImpact::None => return None,
        CacheImpact::ManifestRekey => format!(
            "{}: the next start may re-describe pipelines (translations and driver blobs still load from disk)",
            o.key
        ),
        CacheImpact::FullRebuild => format!(
            "{}: the shader translation cache rebuilds; the first runs are cold and are not scored",
            o.key
        ),
        CacheImpact::Unknown => format!(
            "{}: cache effect not documented; a cold first run is caught and not scored",
            o.key
        ),
    })
}

fn backups_dir(home: &Home, name: &str) -> PathBuf {
    home.profiles_dir().join(name).join("backups")
}

fn take_backup(home: &Home, name: &str) -> Result<String> {
    let root = backups_dir(home, name);
    let base = crate::time::compact(crate::time::now_secs());
    let mut id = base.clone();
    let mut n = 1;
    while root.join(&id).exists() {
        n += 1;
        id = format!("{base}-{n}");
    }
    let dir = root.join(&id);
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let settings = settings_path(home, name);
    if settings.is_file() {
        fs::copy(&settings, dir.join("settings.ini"))?;
    }
    let ov = overrides_path(home, name);
    if ov.is_file() {
        fs::copy(&ov, dir.join("rageflow.json"))?;
    }
    Ok(id)
}

/// Apply changes to a profile, after a backup. Unknown and blocked keys are
/// refused; experimental and caution options need `confirm_experimental`.
/// All changes are checked before anything is written.
pub fn apply(home: &Home, profile: &str, changes: &[Change], confirm_experimental: bool) -> Result<Applied> {
    profile_dir(home, profile)?;
    ensure!(!changes.is_empty(), "nothing to change");
    let mut checked = Vec::new();
    for c in changes {
        let o = find(&c.key).with_context(|| format!("{} is not an option RAGEFLOW knows how to set", c.key))?;
        ensure!(
            !RESERVED_ENV.iter().any(|r| r.eq_ignore_ascii_case(o.key)),
            "{} is set by RAGEFLOW",
            o.key
        );
        match o.status {
            Status::Blocked => bail!("RAGEFLOW does not set {}: {}", o.key, o.notes),
            Status::Experimental | Status::Caution if !confirm_experimental && c.value.is_some() => bail!(
                "{} is {} and needs to be confirmed before it is set",
                o.key,
                if o.status == Status::Caution {
                    "an option with a reported problem"
                } else {
                    "experimental"
                }
            ),
            _ => {}
        }
        if let Some(v) = &c.value {
            let v = v.trim();
            ensure!(!v.is_empty(), "{}: give a value, or reset it to the default", o.key);
            ensure!(v.len() <= 200, "{}: the value is too long", o.key);
            ensure!(!v.contains(['\r', '\n', '\0']), "{}: the value has a line break", o.key);
        }
        checked.push((o, c.value.as_ref().map(|v| v.trim().to_owned())));
    }
    let backup = take_backup(home, profile)?;
    let ini_path = settings_path(home, profile);
    let mut ini = match fs::read_to_string(&ini_path) {
        Ok(t) => Ini::parse(&t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ini::default(),
        Err(e) => return Err(e).context("reading the profile's settings.ini"),
    };
    let mut ov = load_overrides(home, profile)?;
    let (mut ini_changed, mut env_changed) = (false, false);
    for (o, v) in &checked {
        match (o.kind, v) {
            (Kind::Setting, Some(v)) => {
                ini.set(o.key, v);
                ini_changed = true;
            }
            (Kind::Setting, None) => {
                ini.remove(o.key);
                ini_changed = true;
            }
            (Kind::Env, Some(v)) => {
                ov.env.insert(o.key.to_owned(), v.clone());
                env_changed = true;
            }
            (Kind::Env, None) => {
                ov.env.remove(o.key);
                env_changed = true;
            }
        }
    }
    if ini_changed {
        if let Some(d) = ini_path.parent() {
            fs::create_dir_all(d)?;
        }
        fs::write(&ini_path, ini.to_text()).with_context(|| format!("writing {}", ini_path.display()))?;
    }
    if env_changed {
        let p = overrides_path(home, profile);
        fs::write(&p, serde_json::to_string_pretty(&ov)? + "\n").with_context(|| format!("writing {}", p.display()))?;
    }
    Ok(Applied {
        backup,
        changed: checked.iter().map(|(o, _)| o.key.to_owned()).collect(),
        restart: RESTART.into(),
        cache_notes: checked.iter().filter_map(|(o, _)| cache_note(o)).collect(),
    })
}

/// Backups of a profile's configuration, newest first.
pub fn backups(home: &Home, profile: &str) -> Result<Vec<String>> {
    profile_dir(home, profile)?;
    let dir = backups_dir(home, profile);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut out: Vec<String> = fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    out.sort_by(|a, b| b.cmp(a));
    Ok(out)
}

/// Put a backup back. The configuration it replaces is backed up first, so a
/// restore can be undone too. Returns that new backup's id.
pub fn restore(home: &Home, profile: &str, backup: &str) -> Result<String> {
    profile_dir(home, profile)?;
    ensure!(
        !backup.is_empty()
            && backup
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == 'T' || c == 'Z'),
        "{backup:?} is not a backup id"
    );
    let dir = backups_dir(home, profile).join(backup);
    ensure!(dir.is_dir(), "no backup {backup:?} for profile {profile}");
    let undo = take_backup(home, profile)?;
    let settings = settings_path(home, profile);
    match dir.join("settings.ini") {
        b if b.is_file() => {
            fs::copy(&b, &settings)?;
        }
        _ => {
            if settings.is_file() {
                fs::remove_file(&settings)?;
            }
        }
    }
    let ov = overrides_path(home, profile);
    match dir.join("rageflow.json") {
        b if b.is_file() => {
            fs::copy(&b, &ov)?;
        }
        _ => {
            if ov.is_file() {
                fs::remove_file(&ov)?;
            }
        }
    }
    Ok(undo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::Scratch;

    fn change(k: &str, v: Option<&str>) -> Change {
        Change {
            key: k.into(),
            value: v.map(str::to_owned),
        }
    }

    #[test]
    fn catalog_is_consistent() {
        let mut keys: Vec<&str> = CATALOG.iter().map(|o| o.key).collect();
        keys.sort_unstable();
        let n = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), n, "keys are unique");
        for o in CATALOG {
            assert!(!o.what.is_empty(), "{} says what it does", o.key);
            assert!(
                !RESERVED_ENV.iter().any(|r| r.eq_ignore_ascii_case(o.key)),
                "{} is reserved",
                o.key
            );
            assert_ne!(o.key, "LARP_FRAME_GENERATION", "native runs only");
            match o.kind {
                Kind::Env => assert!(o.key.starts_with("LARP_")),
                Kind::Setting => assert!(o.key.chars().all(|c| c.is_ascii_lowercase() || c == '_')),
            }
            if o.status == Status::Blocked {
                assert!(!o.notes.is_empty(), "{} says why it is blocked", o.key);
            }
        }
    }

    #[test]
    fn apply_backup_restore() {
        let s = Scratch::new("optimize");
        let home = Home::at(s.0.join("home"));
        crate::profile::import(&home, "main", None, None).unwrap();
        let before = current(&home, "main").unwrap();
        let rt = before.iter().find(|o| o.info.key == "LARP_RT").unwrap();
        assert_eq!(rt.source, Source::LaunchDefault);
        assert_eq!(rt.value.as_deref(), Some("hardware"));

        assert!(apply(&home, "main", &[change("LARP_NOT_A_THING", Some("1"))], false).is_err());
        assert!(apply(&home, "main", &[change("reflection_quality", Some("1"))], true).is_err());
        assert!(apply(&home, "main", &[change("LARP_EVIDENCE_TELEMETRY", Some("1"))], true).is_err());
        let err = apply(&home, "main", &[change("LARP_SUBMIT_AHEAD", Some("1"))], false).unwrap_err();
        assert!(err.to_string().contains("confirmed"), "{err}");
        assert!(apply(&home, "main", &[change("taa", Some("0\nx = 1"))], false).is_err());
        assert!(
            backups(&home, "main").unwrap().is_empty(),
            "refused changes write nothing"
        );

        let a = apply(&home, "main", &[change("taa", Some("0"))], false).unwrap();
        assert_eq!(a.changed, vec!["taa"]);
        assert!(a.cache_notes.is_empty(), "taa does not change pipelines");
        apply(&home, "main", &[change("LARP_SUBMIT_AHEAD", Some("1"))], true).unwrap();
        let now = current(&home, "main").unwrap();
        let get = |k: &str| now.iter().find(|o| o.info.key == k).unwrap().clone();
        assert_eq!(get("taa").value.as_deref(), Some("0"));
        assert_eq!(get("taa").source, Source::Settings);
        assert_eq!(get("LARP_SUBMIT_AHEAD").source, Source::Profile);
        assert_eq!(profile_env(&home, "main").unwrap()["LARP_SUBMIT_AHEAD"], "1");

        // Removing an experimental option needs no confirmation.
        apply(&home, "main", &[change("LARP_SUBMIT_AHEAD", None)], false).unwrap();
        assert!(profile_env(&home, "main").unwrap().is_empty());

        let list = backups(&home, "main").unwrap();
        assert_eq!(list.len(), 3);
        // The first backup was taken before taa was set.
        let first = list.last().unwrap().clone();
        restore(&home, "main", &first).unwrap();
        let back = current(&home, "main").unwrap();
        assert_eq!(back.iter().find(|o| o.info.key == "taa").unwrap().value, None);
        assert!(restore(&home, "main", "../x").is_err());
        assert!(current(&home, "nobody").is_err());
    }
}
