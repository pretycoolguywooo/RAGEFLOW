//! Hardware and OS detection, read from the system itself.
//!
//! On Windows: DXGI for GPUs (name, IDs, dedicated VRAM, the process's local
//! memory budget, the user-mode driver version), `GetLogicalProcessorInformationEx`
//! for cores and L3 cache, `GlobalMemoryStatusEx` for RAM and the registry for
//! the Windows version and hardware-accelerated GPU scheduling. The CPU model
//! comes from CPUID on any x86-64 OS. Elsewhere only what the OS offers is
//! filled in; the rest is reported as unavailable.

use crate::Measured;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CpuInfo {
    pub model: Measured<String>,
    pub logical_processors: Measured<u32>,
    pub physical_cores: Measured<u32>,
    /// Size of the largest L3 cache in MiB, and how many L3 domains exist.
    pub l3_largest_mib: Measured<u32>,
    pub l3_domains: Measured<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RamInfo {
    pub total_mib: u64,
    pub available_mib: u64,
}

/// What kind of device a DXGI adapter is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AdapterKind {
    /// A physical graphics card or integrated GPU.
    #[default]
    Hardware,
    /// A software rasterizer (DXGI_ADAPTER_FLAG_SOFTWARE), e.g. WARP.
    Software,
    /// Microsoft's Basic Render or Basic Display adapter (vendor 0x1414),
    /// which some systems list without the software flag.
    MicrosoftBasic,
    /// A remote-session adapter (DXGI_ADAPTER_FLAG_REMOTE).
    Remote,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuInfo {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    #[serde(default)]
    pub subsys_id: u32,
    #[serde(default)]
    pub revision: u32,
    pub dedicated_vram_mib: u64,
    pub shared_memory_mib: u64,
    /// True for every kind but hardware. Kept for older readers of the JSON.
    pub software: bool,
    #[serde(default)]
    pub kind: AdapterKind,
    /// The adapter's locally unique ID as `high:low` hex, valid until reboot.
    #[serde(default)]
    pub luid: String,
    /// How many DXGI adapter entries were folded into this one device.
    #[serde(default = "one")]
    pub dxgi_entries: u32,
    /// LUIDs of other entries with the same PCI IDs and VRAM that were
    /// folded into this device.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_luids: Vec<String>,
    /// DXGI's own high-performance choice (`EnumAdapterByGpuPreference`).
    #[serde(default)]
    pub high_performance: bool,
    /// Driver version as Windows reports it (e.g. 32.0.15.6094).
    pub driver_version: Measured<String>,
    /// NVIDIA's own numbering (e.g. 560.94), derived from the Windows version.
    pub nvidia_driver: Option<String>,
    /// DXGI local-memory budget for a process on this adapter, at the moment
    /// of the check. VODKA reads the same figure for its own process.
    pub budget_mib: Measured<u64>,
    pub current_usage_mib: Measured<u64>,
}

fn one() -> u32 {
    1
}

/// The kind of an adapter from its DXGI flags and vendor.
pub fn adapter_kind(vendor_id: u32, software_flag: bool, remote_flag: bool) -> AdapterKind {
    if software_flag {
        AdapterKind::Software
    } else if vendor_id == MICROSOFT_VENDOR {
        AdapterKind::MicrosoftBasic
    } else if remote_flag {
        AdapterKind::Remote
    } else {
        AdapterKind::Hardware
    }
}

/// Folds DXGI's adapter list into one entry per device.
///
/// DXGI can list one card more than once: the same LUID repeated, or
/// several LUIDs for one card (seen with display-capture and virtual-display
/// drivers, and after a driver reset). Entries with the same LUID are one
/// adapter. Hardware entries with the same vendor, device, subsystem,
/// revision and dedicated VRAM are folded into one device, with the other
/// LUIDs kept in `other_luids`; two identical cards in one PC would also be
/// folded, which the LUID list shows. Hardware comes first, DXGI's
/// high-performance choice first among it, then by VRAM.
pub fn fold_adapters(raw: Vec<GpuInfo>) -> Vec<GpuInfo> {
    let mut out: Vec<GpuInfo> = Vec::new();
    for g in raw {
        if let Some(same) = out.iter_mut().find(|o| !g.luid.is_empty() && o.luid == g.luid) {
            same.dxgi_entries += g.dxgi_entries;
            same.high_performance |= g.high_performance;
            continue;
        }
        if g.kind == AdapterKind::Hardware
            && let Some(twin) = out.iter_mut().find(|o| {
                o.kind == AdapterKind::Hardware
                    && o.vendor_id == g.vendor_id
                    && o.device_id == g.device_id
                    && o.subsys_id == g.subsys_id
                    && o.revision == g.revision
                    && o.dedicated_vram_mib == g.dedicated_vram_mib
            })
        {
            twin.dxgi_entries += g.dxgi_entries;
            if !twin.other_luids.contains(&g.luid) && twin.luid != g.luid {
                twin.other_luids.push(g.luid.clone());
            }
            if g.high_performance && !twin.high_performance {
                // Keep the figures of the entry DXGI itself would pick.
                let (entries, mut luids, old) = (
                    twin.dxgi_entries,
                    std::mem::take(&mut twin.other_luids),
                    twin.luid.clone(),
                );
                luids.retain(|l| l != &g.luid);
                luids.push(old);
                *twin = GpuInfo {
                    dxgi_entries: entries,
                    other_luids: luids,
                    ..g
                };
            }
            continue;
        }
        out.push(g);
    }
    out.sort_by_key(|g| {
        (
            g.kind != AdapterKind::Hardware,
            !g.high_performance,
            std::cmp::Reverse(g.dedicated_vram_mib),
        )
    });
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OsInfo {
    pub name: String,
    pub version: Option<String>,
    pub build: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HardwareInfo {
    pub schema: String,
    pub os: Measured<OsInfo>,
    pub cpu: CpuInfo,
    pub ram: Measured<RamInfo>,
    pub gpus: Measured<Vec<GpuInfo>>,
    /// Hardware-accelerated GPU scheduling (Windows registry `HwSchMode`).
    pub hardware_gpu_scheduling: Measured<bool>,
}

impl HardwareInfo {
    /// The real GPU: DXGI's high-performance hardware adapter, else the
    /// hardware adapter with the most dedicated VRAM. Software, remote and
    /// Microsoft Basic adapters are never picked.
    pub fn primary_gpu(&self) -> Option<&GpuInfo> {
        let hardware = || {
            self.gpus
                .value()
                .into_iter()
                .flatten()
                .filter(|g| g.kind == AdapterKind::Hardware && g.vendor_id != MICROSOFT_VENDOR)
        };
        hardware()
            .find(|g| g.high_performance)
            .or_else(|| hardware().max_by_key(|g| g.dedicated_vram_mib))
    }
}

/// PCI vendor ID of Microsoft's own display adapters.
pub const MICROSOFT_VENDOR: u32 = 0x1414;

/// The hardware the RAGEFLOW targets are written for.
#[derive(Debug, Clone)]
pub struct Target {
    pub cpu_contains: &'static str,
    pub gpu_contains: &'static str,
    pub min_vram_mib: u64,
    pub min_ram_mib: u64,
}

pub const RTX3060_7800X3D: Target = Target {
    cpu_contains: "7800X3D",
    gpu_contains: "3060",
    min_vram_mib: 11 * 1024,
    min_ram_mib: 30 * 1024,
};

/// Differences between what was detected and `target`, in plain words.
pub fn check_target(hw: &HardwareInfo, target: &Target) -> Vec<String> {
    let mut notes = Vec::new();
    match hw.cpu.model.value() {
        Some(m)
            if !m
                .to_ascii_uppercase()
                .contains(&target.cpu_contains.to_ascii_uppercase()) =>
        {
            notes.push(format!("CPU is {m}, not a {}", target.cpu_contains))
        }
        None => notes.push("CPU model could not be read".into()),
        _ => {}
    }
    match hw.primary_gpu() {
        Some(g) => {
            if !g.name.contains(target.gpu_contains) {
                notes.push(format!("GPU is {}, not an RTX {}", g.name, target.gpu_contains));
            }
            if g.dedicated_vram_mib < target.min_vram_mib {
                notes.push(format!(
                    "GPU has {} MiB dedicated VRAM, under {} MiB",
                    g.dedicated_vram_mib, target.min_vram_mib
                ));
            }
            if let Some(b) = g.budget_mib.value()
                && *b < 10 * 1024
            {
                notes.push(format!(
                    "the VRAM budget is {b} MiB, under 10 GiB: VODKA would use its small-card rules (cardmem.rs tight_budget)"
                ));
            }
        }
        None => notes.push("no hardware GPU found".into()),
    }
    match hw.ram.value() {
        Some(r) if r.total_mib < target.min_ram_mib => {
            notes.push(format!("RAM is {} MiB, under {} MiB", r.total_mib, target.min_ram_mib))
        }
        None => notes.push("RAM could not be read".into()),
        _ => {}
    }
    notes
}

/// NVIDIA's driver number from the Windows driver version `a.b.c.d`: the last
/// digit of `c` followed by `d`, split as XXX.XX (32.0.15.6094 -> 560.94).
pub fn nvidia_driver_from_windows(version: &str) -> Option<String> {
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [_, _, c, d] = parts[..] else { return None };
    if d > 9999 {
        return None;
    }
    let n = (c % 10) * 10_000 + d;
    Some(format!("{}.{:02}", n / 100, n % 100))
}

/// Windows driver version from DXGI's `CheckInterfaceSupport` value.
pub fn format_umd_version(v: i64) -> String {
    let v = v as u64;
    format!(
        "{}.{}.{}.{}",
        (v >> 48) & 0xffff,
        (v >> 32) & 0xffff,
        (v >> 16) & 0xffff,
        v & 0xffff
    )
}

/// Windows reports "Windows 10" in `ProductName` on Windows 11; the build says which.
pub fn windows_name(product: &str, build: Option<u32>) -> String {
    match build {
        Some(b) if b >= 22000 && product.contains("Windows 10") => product.replace("Windows 10", "Windows 11"),
        _ => product.to_owned(),
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(unused_unsafe)] // `__cpuid` is safe on newer toolchains, unsafe on older ones
fn cpu_brand() -> Measured<String> {
    use std::arch::x86_64::__cpuid;
    // SAFETY: CPUID is available on every x86-64 processor.
    let max = unsafe { __cpuid(0x8000_0000) }.eax;
    if max < 0x8000_0004 {
        return Measured::unavailable("CPUID has no brand string");
    }
    let mut bytes = Vec::with_capacity(48);
    for leaf in 0x8000_0002u32..=0x8000_0004 {
        // SAFETY: as above, and the leaf is within the reported maximum.
        let r = unsafe { __cpuid(leaf) };
        for reg in [r.eax, r.ebx, r.ecx, r.edx] {
            bytes.extend_from_slice(&reg.to_le_bytes());
        }
    }
    let s = String::from_utf8_lossy(&bytes)
        .trim_matches(char::from(0))
        .trim()
        .to_owned();
    if s.is_empty() {
        Measured::unavailable("empty CPUID brand string")
    } else {
        Measured::Value(s)
    }
}

#[cfg(not(target_arch = "x86_64"))]
fn cpu_brand() -> Measured<String> {
    Measured::unavailable("CPU model is read with x86-64 CPUID")
}

/// Detect everything that can be read on this machine.
pub fn detect() -> HardwareInfo {
    platform::detect()
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory1, DXGI_ADAPTER_FLAG_REMOTE, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
        DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter1, IDXGIAdapter3, IDXGIDevice,
        IDXGIFactory1, IDXGIFactory6,
    };
    use windows::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW};
    use windows::Win32::System::SystemInformation::{
        GetLogicalProcessorInformationEx, GlobalMemoryStatusEx, MEMORYSTATUSEX, RelationAll,
    };
    use windows::core::{HSTRING, Interface, PCWSTR};

    pub fn detect() -> HardwareInfo {
        let (logical, physical, l3, l3n) = topology();
        HardwareInfo {
            schema: "rageflow.hardware.v1".into(),
            os: os(),
            cpu: CpuInfo {
                model: cpu_brand(),
                logical_processors: logical,
                physical_cores: physical,
                l3_largest_mib: l3,
                l3_domains: l3n,
            },
            ram: ram(),
            gpus: Measured::from_result(gpus()),
            hardware_gpu_scheduling: hags(),
        }
    }

    fn reg_sz(root: HKEY, key: &str, value: &str) -> Option<String> {
        let (k, v) = (HSTRING::from(key), HSTRING::from(value));
        let mut buf = [0u16; 512];
        let mut size = (buf.len() * 2) as u32;
        // SAFETY: the buffer and its size in bytes are valid for the call.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(k.as_ptr()),
                PCWSTR(v.as_ptr()),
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
        Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_owned())
    }

    fn reg_dword(root: HKEY, key: &str, value: &str) -> Option<u32> {
        let (k, v) = (HSTRING::from(key), HSTRING::from(value));
        let mut out = 0u32;
        let mut size = 4u32;
        // SAFETY: a DWORD out-value with its size.
        let r = unsafe {
            RegGetValueW(
                root,
                PCWSTR(k.as_ptr()),
                PCWSTR(v.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                Some((&mut out as *mut u32).cast()),
                Some(&mut size),
            )
        };
        (r == ERROR_SUCCESS).then_some(out)
    }

    fn os() -> Measured<OsInfo> {
        const NT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let Some(product) = reg_sz(HKEY_LOCAL_MACHINE, NT, "ProductName") else {
            return Measured::unavailable("could not read the Windows version from the registry");
        };
        let build = reg_sz(HKEY_LOCAL_MACHINE, NT, "CurrentBuild");
        let ubr = reg_dword(HKEY_LOCAL_MACHINE, NT, "UBR");
        let build_num = build.as_deref().and_then(|b| b.parse::<u32>().ok());
        Measured::Value(OsInfo {
            name: windows_name(&product, build_num),
            version: reg_sz(HKEY_LOCAL_MACHINE, NT, "DisplayVersion"),
            build: build.map(|b| match ubr {
                Some(u) => format!("{b}.{u}"),
                None => b,
            }),
        })
    }

    fn hags() -> Measured<bool> {
        match reg_dword(
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers",
            "HwSchMode",
        ) {
            Some(2) => Measured::Value(true),
            Some(1) => Measured::Value(false),
            Some(v) => Measured::unavailable(format!("unknown HwSchMode value {v}")),
            None => Measured::unavailable("HwSchMode is not set (Windows chooses the default)"),
        }
    }

    fn ram() -> Measured<RamInfo> {
        let mut m = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: dwLength is set as the API requires.
        match unsafe { GlobalMemoryStatusEx(&mut m) } {
            Ok(()) => Measured::Value(RamInfo {
                total_mib: m.ullTotalPhys >> 20,
                available_mib: m.ullAvailPhys >> 20,
            }),
            Err(e) => Measured::unavailable(format!("GlobalMemoryStatusEx failed: {e}")),
        }
    }

    fn topology() -> (Measured<u32>, Measured<u32>, Measured<u32>, Measured<u32>) {
        let mut len = 0u32;
        // SAFETY: a size query with no buffer.
        let _ = unsafe { GetLogicalProcessorInformationEx(RelationAll, None, &mut len) };
        if len == 0 {
            let u = || Measured::unavailable("GetLogicalProcessorInformationEx returned nothing");
            return (u(), u(), u(), u());
        }
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        // SAFETY: the buffer holds `len` bytes, 8-byte aligned.
        let r = unsafe { GetLogicalProcessorInformationEx(RelationAll, Some(buf.as_mut_ptr().cast()), &mut len) };
        if let Err(e) = r {
            let u = || Measured::unavailable(format!("GetLogicalProcessorInformationEx failed: {e}"));
            return (u(), u(), u(), u());
        }
        // SAFETY: reinterpreting the u64 buffer as the bytes it holds.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), len as usize) };
        let t = parse_topology(bytes);
        (
            Measured::Value(t.logical),
            Measured::Value(t.cores),
            if t.l3.is_empty() {
                Measured::unavailable("no L3 cache reported")
            } else {
                Measured::Value(*t.l3.iter().max().unwrap())
            },
            Measured::Value(t.l3.len() as u32),
        )
    }

    fn gpus() -> anyhow::Result<Vec<GpuInfo>> {
        // SAFETY: plain COM factory creation.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
        let luid_text = |l: windows::Win32::Foundation::LUID| format!("{:08x}:{:08x}", l.HighPart as u32, l.LowPart);
        // DXGI's own high-performance pick, as a game asking for one gets it.
        let preferred = factory.cast::<IDXGIFactory6>().ok().and_then(|f6| {
            // SAFETY: index 0 of the preference order; an error means none.
            let a: IDXGIAdapter1 =
                unsafe { f6.EnumAdapterByGpuPreference(0, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) }.ok()?;
            // SAFETY: a valid adapter.
            unsafe { a.GetDesc1() }.ok().map(|d| luid_text(d.AdapterLuid))
        });
        let mut out = Vec::new();
        for i in 0.. {
            // SAFETY: enumeration stops at the first error (DXGI_ERROR_NOT_FOUND).
            let Ok(adapter) = (unsafe { factory.EnumAdapters1(i) }) else {
                break;
            };
            // SAFETY: a valid adapter.
            let desc = unsafe { adapter.GetDesc1() }?;
            let name_len = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..name_len])
                .trim()
                .to_owned();
            // SAFETY: IDXGIDevice's IID; DXGI returns the user-mode driver version.
            let driver_version = match unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) } {
                Ok(v) => Measured::Value(format_umd_version(v)),
                Err(e) => Measured::unavailable(format!("CheckInterfaceSupport failed: {e}")),
            };
            let (budget_mib, current_usage_mib) = match adapter.cast::<IDXGIAdapter3>() {
                Ok(a3) => {
                    let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
                    // SAFETY: an out-parameter for this adapter's local segment.
                    let queried = unsafe { a3.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info) };
                    match queried.map(|()| info) {
                        Ok(info) => (
                            Measured::Value(info.Budget >> 20),
                            Measured::Value(info.CurrentUsage >> 20),
                        ),
                        Err(e) => {
                            let r = format!("QueryVideoMemoryInfo failed: {e}");
                            (Measured::unavailable(r.clone()), Measured::unavailable(r))
                        }
                    }
                }
                Err(_) => {
                    let r = "this adapter has no IDXGIAdapter3 (budget query)";
                    (Measured::unavailable(r), Measured::unavailable(r))
                }
            };
            let nvidia_driver = (desc.VendorId == 0x10de)
                .then(|| driver_version.value().and_then(|v| nvidia_driver_from_windows(v)))
                .flatten();
            let kind = adapter_kind(
                desc.VendorId,
                desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0,
                desc.Flags & (DXGI_ADAPTER_FLAG_REMOTE.0 as u32) != 0,
            );
            let luid = luid_text(desc.AdapterLuid);
            out.push(GpuInfo {
                name,
                vendor_id: desc.VendorId,
                device_id: desc.DeviceId,
                subsys_id: desc.SubSysId,
                revision: desc.Revision,
                dedicated_vram_mib: (desc.DedicatedVideoMemory as u64) >> 20,
                shared_memory_mib: (desc.SharedSystemMemory as u64) >> 20,
                software: kind != AdapterKind::Hardware,
                kind,
                high_performance: preferred.as_deref() == Some(luid.as_str()) && kind == AdapterKind::Hardware,
                luid,
                dxgi_entries: 1,
                other_luids: Vec::new(),
                driver_version,
                nvidia_driver,
                budget_mib,
                current_usage_mib,
            });
        }
        Ok(fold_adapters(out))
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    fn meminfo_kib(text: &str, key: &str) -> Option<u64> {
        text.lines()
            .find(|l| l.starts_with(key))?
            .split_whitespace()
            .nth(1)?
            .parse()
            .ok()
    }

    pub fn detect() -> HardwareInfo {
        let ram = std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|t| {
                Some(RamInfo {
                    total_mib: meminfo_kib(&t, "MemTotal:")? >> 10,
                    available_mib: meminfo_kib(&t, "MemAvailable:")? >> 10,
                })
            })
            .map_or_else(
                || Measured::unavailable("RAM is read from /proc/meminfo here"),
                Measured::Value,
            );
        let os = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|t| {
                t.lines()
                    .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                    .map(|n| n.trim_matches('"').to_owned())
            })
            .map_or_else(
                || Measured::unavailable("unknown OS"),
                |name| {
                    Measured::Value(OsInfo {
                        name,
                        version: None,
                        build: None,
                    })
                },
            );
        let not_windows = "GPU and cache topology are read through Windows APIs; this build is not on Windows";
        HardwareInfo {
            schema: "rageflow.hardware.v1".into(),
            os,
            cpu: CpuInfo {
                model: cpu_brand(),
                logical_processors: std::thread::available_parallelism().map_or_else(
                    |e| Measured::unavailable(e.to_string()),
                    |n| Measured::Value(n.get() as u32),
                ),
                physical_cores: Measured::unavailable(not_windows),
                l3_largest_mib: Measured::unavailable(not_windows),
                l3_domains: Measured::unavailable(not_windows),
            },
            ram,
            gpus: Measured::unavailable(not_windows),
            hardware_gpu_scheduling: Measured::unavailable(not_windows),
        }
    }
}

/// Counts from a `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` buffer (all relations).
#[derive(Debug, Default, PartialEq)]
pub struct Topology {
    pub logical: u32,
    pub cores: u32,
    /// MiB per distinct L3 cache.
    pub l3: Vec<u32>,
}

/// Parse the variable-length records by their documented layout, so no
/// union access is needed:
/// `Relationship: u32 @0, Size: u32 @4`, then for a core (relation 0)
/// `PROCESSOR_RELATIONSHIP` with the first group's mask at byte 32, and for a
/// cache (relation 2) `CACHE_RELATIONSHIP` with `Level: u8 @8` and
/// `CacheSize: u32 @12`.
pub fn parse_topology(bytes: &[u8]) -> Topology {
    let u32_at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    let u64_at = |o: usize| bytes.get(o..o + 8).map(|b| u64::from_le_bytes(b.try_into().unwrap()));
    let mut t = Topology::default();
    let mut at = 0usize;
    while let (Some(rel), Some(size)) = (u32_at(at), u32_at(at + 4)) {
        if size < 8 {
            break;
        }
        match rel {
            0 => {
                t.cores += 1;
                t.logical += u64_at(at + 32).map_or(0, u64::count_ones);
            }
            2 if bytes.get(at + 8) == Some(&3) => {
                if let Some(sz) = u32_at(at + 12) {
                    t.l3.push(sz >> 20);
                }
            }
            _ => {}
        }
        at += size as usize;
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_numbering() {
        assert_eq!(nvidia_driver_from_windows("32.0.15.6094").as_deref(), Some("560.94"));
        assert_eq!(nvidia_driver_from_windows("31.0.15.3623").as_deref(), Some("536.23"));
        assert_eq!(nvidia_driver_from_windows("32.0.16.1656").as_deref(), Some("616.56"));
        assert_eq!(nvidia_driver_from_windows("bad"), None);
    }

    #[test]
    fn umd_version_split() {
        let v: i64 = (32 << 48) | (15 << 16) | 6094;
        assert_eq!(format_umd_version(v), "32.0.15.6094");
    }

    #[test]
    fn windows_11_from_build() {
        assert_eq!(windows_name("Windows 10 Pro", Some(26100)), "Windows 11 Pro");
        assert_eq!(windows_name("Windows 10 Pro", Some(19045)), "Windows 10 Pro");
    }

    fn record(rel: u32, size: u32, fill: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut r = vec![0u8; size as usize];
        r[0..4].copy_from_slice(&rel.to_le_bytes());
        r[4..8].copy_from_slice(&size.to_le_bytes());
        fill(&mut r);
        r
    }

    #[test]
    fn topology_of_an_8_core_x3d() {
        let mut buf = Vec::new();
        for i in 0..8u64 {
            buf.extend(record(0, 48, |r| {
                r[32..40].copy_from_slice(&(0b11u64 << (2 * i)).to_le_bytes())
            }));
        }
        buf.extend(record(2, 48, |r| {
            r[8] = 3;
            r[12..16].copy_from_slice(&(96u32 << 20).to_le_bytes());
        }));
        buf.extend(record(2, 48, |r| {
            r[8] = 2;
            r[12..16].copy_from_slice(&(1u32 << 20).to_le_bytes());
        }));
        let t = parse_topology(&buf);
        assert_eq!(
            t,
            Topology {
                logical: 16,
                cores: 8,
                l3: vec![96]
            }
        );
        assert_eq!(parse_topology(&[1, 2, 3]), Topology::default(), "truncated input");
        let mut bad = vec![0u8; 8];
        bad[4..8].copy_from_slice(&4u32.to_le_bytes());
        assert_eq!(
            parse_topology(&bad),
            Topology::default(),
            "a record smaller than its header stops the walk"
        );
    }

    fn hw(cpu: &str, gpu: &str, vram: u64, budget: u64, ram: u64) -> HardwareInfo {
        HardwareInfo {
            schema: String::new(),
            os: Measured::unavailable("test"),
            cpu: CpuInfo {
                model: Measured::Value(cpu.into()),
                logical_processors: Measured::Value(16),
                physical_cores: Measured::Value(8),
                l3_largest_mib: Measured::Value(96),
                l3_domains: Measured::Value(1),
            },
            ram: Measured::Value(RamInfo {
                total_mib: ram,
                available_mib: ram / 2,
            }),
            gpus: Measured::Value(vec![GpuInfo {
                name: gpu.into(),
                vendor_id: 0x10de,
                device_id: 0x2504,
                subsys_id: 0x397d1462,
                revision: 0xa1,
                dedicated_vram_mib: vram,
                shared_memory_mib: 16000,
                software: false,
                kind: AdapterKind::Hardware,
                luid: "00000000:0000d1a2".into(),
                dxgi_entries: 1,
                other_luids: Vec::new(),
                high_performance: false,
                driver_version: Measured::Value("32.0.15.6094".into()),
                nvidia_driver: Some("560.94".into()),
                budget_mib: Measured::Value(budget),
                current_usage_mib: Measured::Value(300),
            }]),
            hardware_gpu_scheduling: Measured::Value(true),
        }
    }

    #[test]
    fn target_check() {
        let ok = hw(
            "AMD Ryzen 7 7800X3D 8-Core Processor",
            "NVIDIA GeForce RTX 3060",
            12_120,
            11_300,
            31_900,
        );
        assert!(check_target(&ok, &RTX3060_7800X3D).is_empty());
        let mut with_basic = ok.clone();
        if let Measured::Value(g) = &mut with_basic.gpus {
            let mut basic = g[0].clone();
            basic.name = "Microsoft Basic Render Driver".into();
            basic.vendor_id = MICROSOFT_VENDOR;
            basic.kind = AdapterKind::MicrosoftBasic;
            basic.dedicated_vram_mib = 0;
            g.insert(0, basic);
        }
        assert_eq!(with_basic.primary_gpu().unwrap().name, "NVIDIA GeForce RTX 3060");
        let other = hw("AMD Ryzen 5 7600", "NVIDIA GeForce RTX 3070", 8_000, 7_400, 16_000);
        let notes = check_target(&other, &RTX3060_7800X3D);
        assert_eq!(notes.len(), 5, "{notes:?}");
    }

    fn entry(name: &str, vendor: u32, luid: &str, vram: u64, kind: AdapterKind) -> GpuInfo {
        let mut g = hw("cpu", name, vram, vram, 1).gpus.value().unwrap()[0].clone();
        g.vendor_id = vendor;
        g.luid = luid.into();
        g.kind = kind;
        g.software = kind != AdapterKind::Hardware;
        g
    }

    /// The user's RTX 3060 PC listed the card three times and the Basic
    /// Render Driver once: one card, one software device.
    #[test]
    fn folds_repeated_adapters() {
        let card = |luid| entry("NVIDIA GeForce RTX 3060", 0x10de, luid, 12_110, AdapterKind::Hardware);
        let mut preferred = card("00000000:00011a2c");
        preferred.high_performance = true;
        preferred.budget_mib = Measured::Value(11_342);
        let basic = {
            let mut b = entry(
                "Microsoft Basic Render Driver",
                MICROSOFT_VENDOR,
                "00000000:0000c1f0",
                0,
                AdapterKind::MicrosoftBasic,
            );
            b.device_id = 0x8c;
            b
        };
        let folded = fold_adapters(vec![
            card("00000000:0000d1a2"),
            card("00000000:0000d1a2"),
            basic.clone(),
            preferred,
        ]);
        assert_eq!(folded.len(), 2, "{folded:#?}");
        assert_eq!(folded[0].name, "NVIDIA GeForce RTX 3060");
        assert_eq!(folded[0].dxgi_entries, 3);
        assert!(folded[0].high_performance);
        assert_eq!(folded[0].luid, "00000000:00011a2c");
        assert_eq!(folded[0].other_luids, vec!["00000000:0000d1a2".to_owned()]);
        assert_eq!(folded[0].budget_mib, Measured::Value(11_342));
        assert_eq!(folded[1].kind, AdapterKind::MicrosoftBasic);
        let h = HardwareInfo {
            gpus: Measured::Value(folded),
            ..hw("cpu", "x", 1, 1, 1)
        };
        assert_eq!(h.primary_gpu().unwrap().luid, "00000000:00011a2c");
    }

    #[test]
    fn different_cards_stay_apart() {
        let a = entry("NVIDIA GeForce RTX 3060", 0x10de, "0:1", 12_110, AdapterKind::Hardware);
        let mut b = entry("AMD Radeon(TM) Graphics", 0x1002, "0:2", 512, AdapterKind::Hardware);
        b.device_id = 0x164e;
        let folded = fold_adapters(vec![b, a]);
        assert_eq!(folded.len(), 2);
        assert_eq!(folded[0].vendor_id, 0x10de, "most VRAM first with no DXGI preference");
        assert_eq!(adapter_kind(0x1414, false, false), AdapterKind::MicrosoftBasic);
        assert_eq!(adapter_kind(0x10de, false, true), AdapterKind::Remote);
        assert_eq!(adapter_kind(0x10de, true, false), AdapterKind::Software);
    }

    #[test]
    fn detect_runs_here() {
        let h = detect();
        // Whatever the OS, nothing panics and the JSON round-trips.
        let json = serde_json::to_string(&h).unwrap();
        let back: HardwareInfo = serde_json::from_str(&json).unwrap();
        assert_eq!(back, h);
    }
}
