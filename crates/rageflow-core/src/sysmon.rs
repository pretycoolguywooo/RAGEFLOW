//! System counters sampled during a run, about once a second.
//!
//! Windows sources (the same counters Task Manager uses):
//! - CPU, whole machine: PDH `\Processor(_Total)\% Processor Time`.
//! - CPU, VODKA's process: `GetProcessTimes` deltas, as a share of all logical
//!   processors.
//! - RAM: `GlobalMemoryStatusEx`; process working set and private bytes:
//!   `GetProcessMemoryInfo`.
//! - GPU 3D engine utilisation: PDH `\GPU Engine(*)\Utilization Percentage`,
//!   summed over `engtype_3D` instances, for VODKA's process and for everyone.
//! - VRAM: PDH `\GPU Process Memory(*)\Dedicated Usage` for the process and
//!   `\GPU Adapter Memory(*)\Dedicated Usage` for the busiest adapter.
//! - Disk: PDH `\PhysicalDisk(_Total)\Disk Read Bytes/sec` and `Avg. Disk
//!   sec/Read`; the process's own reads from `GetProcessIoCounters` (these
//!   include reads served from the file cache).
//!
//! A counter that cannot be opened is listed in `unavailable` with the reason,
//! and its fields stay empty. Nothing is estimated.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemSample {
    /// Seconds since the run's clock started.
    pub t_s: f64,
    pub cpu_total_pct: Option<f64>,
    pub cpu_process_pct: Option<f64>,
    pub ram_used_mib: Option<f64>,
    pub ram_available_mib: Option<f64>,
    pub process_working_set_mib: Option<f64>,
    pub process_private_mib: Option<f64>,
    pub gpu_3d_process_pct: Option<f64>,
    pub gpu_3d_total_pct: Option<f64>,
    pub vram_process_mib: Option<f64>,
    pub vram_adapter_mib: Option<f64>,
    pub disk_read_mib_s: Option<f64>,
    pub disk_read_latency_ms: Option<f64>,
    pub process_read_mib_s: Option<f64>,
}

/// Field names of [`SystemSample`], in CSV order (after `t_s`).
pub const FIELDS: &[&str] = &[
    "cpu_total_pct",
    "cpu_process_pct",
    "ram_used_mib",
    "ram_available_mib",
    "process_working_set_mib",
    "process_private_mib",
    "gpu_3d_process_pct",
    "gpu_3d_total_pct",
    "vram_process_mib",
    "vram_adapter_mib",
    "disk_read_mib_s",
    "disk_read_latency_ms",
    "process_read_mib_s",
];

impl SystemSample {
    pub fn field(&self, name: &str) -> Option<f64> {
        match name {
            "cpu_total_pct" => self.cpu_total_pct,
            "cpu_process_pct" => self.cpu_process_pct,
            "ram_used_mib" => self.ram_used_mib,
            "ram_available_mib" => self.ram_available_mib,
            "process_working_set_mib" => self.process_working_set_mib,
            "process_private_mib" => self.process_private_mib,
            "gpu_3d_process_pct" => self.gpu_3d_process_pct,
            "gpu_3d_total_pct" => self.gpu_3d_total_pct,
            "vram_process_mib" => self.vram_process_mib,
            "vram_adapter_mib" => self.vram_adapter_mib,
            "disk_read_mib_s" => self.disk_read_mib_s,
            "disk_read_latency_ms" => self.disk_read_latency_ms,
            "process_read_mib_s" => self.process_read_mib_s,
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemLog {
    pub samples: Vec<SystemSample>,
    /// Counter name → why it could not be read.
    pub unavailable: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldSummary {
    pub samples: usize,
    pub median: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemSummary {
    pub fields: BTreeMap<String, FieldSummary>,
    /// Fields with no samples in the window, and why.
    pub unavailable: BTreeMap<String, String>,
}

impl SystemLog {
    pub fn window(&self, from_s: f64, to_s: f64) -> SystemLog {
        SystemLog {
            samples: self
                .samples
                .iter()
                .filter(|s| s.t_s >= from_s && s.t_s < to_s)
                .cloned()
                .collect(),
            unavailable: self.unavailable.clone(),
        }
    }

    pub fn summary(&self) -> SystemSummary {
        let mut out = SystemSummary::default();
        for name in FIELDS {
            let v: Vec<f64> = self
                .samples
                .iter()
                .filter_map(|s| s.field(name))
                .filter(|x| x.is_finite())
                .collect();
            if v.is_empty() {
                let why = self
                    .unavailable
                    .iter()
                    .find(|(k, _)| name.starts_with(k.as_str()))
                    .map(|(_, r)| r.clone())
                    .unwrap_or_else(|| "no samples in the measurement window".into());
                out.unavailable.insert((*name).to_owned(), why);
            } else {
                out.fields.insert(
                    (*name).to_owned(),
                    FieldSummary {
                        samples: v.len(),
                        median: crate::stats::median(&v).unwrap(),
                        max: v.iter().copied().fold(f64::MIN, f64::max),
                    },
                );
            }
        }
        out
    }
}

/// Counters that could not be opened on this PC, and why; empty on success.
/// Opens the counters once, so it is not free: call it when a view opens.
pub fn unavailable_now(pid: Option<u32>) -> BTreeMap<String, String> {
    platform::Probe::open(pid).unavailable()
}

/// Machine-wide sampling with no run going, for a dashboard: every `every`,
/// `on_sample` gets the newest sample (process fields stay empty). Returns
/// when `on_sample` returns false or `stop` is set.
pub fn monitor(every: Duration, stop: &AtomicBool, on_sample: &mut dyn FnMut(SystemSample) -> bool) {
    let t0 = Instant::now();
    let mut probe = platform::Probe::open(None);
    let mut next = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        if let Some(mut s) = probe.sample() {
            s.t_s = t0.elapsed().as_secs_f64();
            if !on_sample(s) {
                return;
            }
        }
        next += every;
        while !stop.load(Ordering::Relaxed) && Instant::now() < next {
            std::thread::sleep(Duration::from_millis(50).min(next.saturating_duration_since(Instant::now())));
        }
    }
}

/// A running sampler. Call [`Sampler::stop`] to get the samples.
pub struct Sampler {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<SystemLog>>,
}

impl Sampler {
    /// Sample the system, and process `pid` when given, every `every`, with
    /// times measured from `t0`.
    pub fn start(pid: Option<u32>, t0: Instant, every: Duration) -> Sampler {
        Self::start_live(pid, t0, every, None)
    }

    /// As [`Sampler::start`], and also send each sample to `live` as it is
    /// taken (for a live view). A closed receiver is ignored.
    pub fn start_live(
        pid: Option<u32>,
        t0: Instant,
        every: Duration,
        live: Option<std::sync::mpsc::Sender<SystemSample>>,
    ) -> Sampler {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("rageflow-sysmon".into())
            .spawn(move || {
                let mut probe = platform::Probe::open(pid);
                let mut log = SystemLog {
                    samples: Vec::new(),
                    unavailable: probe.unavailable(),
                };
                let mut next = Instant::now();
                while !flag.load(Ordering::Relaxed) {
                    if let Some(mut s) = probe.sample() {
                        s.t_s = t0.elapsed().as_secs_f64();
                        if let Some(tx) = &live {
                            let _ = tx.send(s.clone());
                        }
                        log.samples.push(s);
                    }
                    next += every;
                    while !flag.load(Ordering::Relaxed) && Instant::now() < next {
                        std::thread::sleep(
                            Duration::from_millis(50).min(next.saturating_duration_since(Instant::now())),
                        );
                    }
                }
                log
            })
            .ok();
        Sampler { stop, handle }
    }

    pub fn stop(mut self) -> SystemLog {
        self.stop.store(true, Ordering::Relaxed);
        match self.handle.take().map(JoinHandle::join) {
            Some(Ok(log)) => log,
            _ => SystemLog {
                samples: Vec::new(),
                unavailable: BTreeMap::from([("all".into(), "the sampler thread failed".into())]),
            },
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;
    pub struct Probe;
    impl Probe {
        pub fn open(_pid: Option<u32>) -> Probe {
            Probe
        }
        pub fn unavailable(&self) -> BTreeMap<String, String> {
            let why = "system counters are read through Windows APIs; this build is not on Windows";
            FIELDS.iter().map(|f| ((*f).to_owned(), why.to_owned())).collect()
        }
        pub fn sample(&mut self) -> Option<SystemSample> {
            None
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
    use windows::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhGetFormattedCounterValue, PdhOpenQueryW,
    };
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::Threading::{
        GetProcessIoCounters, GetProcessTimes, IO_COUNTERS, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::core::{HSTRING, PCWSTR};

    const PDH_MORE_DATA: u32 = 0x8000_07D2;
    const MIB: f64 = 1024.0 * 1024.0;

    pub struct Probe {
        pid: Option<u32>,
        process: Option<HANDLE>,
        query: Option<PDH_HQUERY>,
        cpu_total: Option<PDH_HCOUNTER>,
        gpu_engine: Option<PDH_HCOUNTER>,
        gpu_process_mem: Option<PDH_HCOUNTER>,
        gpu_adapter_mem: Option<PDH_HCOUNTER>,
        disk_read: Option<PDH_HCOUNTER>,
        disk_latency: Option<PDH_HCOUNTER>,
        unavailable: BTreeMap<String, String>,
        last: Option<(Instant, u64, u64)>, // time, cpu 100ns, read bytes
        logical: f64,
        primed: bool,
    }

    fn ft(f: FILETIME) -> u64 {
        (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime)
    }

    impl Probe {
        pub fn open(pid: Option<u32>) -> Probe {
            let mut p = Probe {
                pid,
                process: None,
                query: None,
                cpu_total: None,
                gpu_engine: None,
                gpu_process_mem: None,
                gpu_adapter_mem: None,
                disk_read: None,
                disk_latency: None,
                unavailable: BTreeMap::new(),
                last: None,
                logical: std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64),
                primed: false,
            };
            if let Some(pid) = pid {
                // SAFETY: opening a process handle for queries only.
                match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
                    Ok(h) => p.process = Some(h),
                    Err(e) => {
                        for f in ["cpu_process", "process_", "process_read"] {
                            p.unavailable
                                .insert(f.into(), format!("could not open the process: {e}"));
                        }
                    }
                }
            } else {
                for f in ["cpu_process", "process_", "gpu_3d_process", "vram_process"] {
                    p.unavailable.insert(f.into(), "no process to watch".into());
                }
            }
            let mut q = PDH_HQUERY::default();
            // SAFETY: a fresh query handle out-parameter.
            let status = unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) };
            if status != 0 {
                p.unavailable
                    .insert("pdh".into(), format!("PdhOpenQueryW failed: {status:#x}"));
                for f in ["cpu_total", "gpu_", "vram_", "disk_"] {
                    p.unavailable.insert(f.into(), format!("PDH unavailable: {status:#x}"));
                }
                return p;
            }
            p.query = Some(q);
            let add = |p: &mut Probe, field: &str, path: &str| -> Option<PDH_HCOUNTER> {
                let mut c = PDH_HCOUNTER::default();
                let wide = HSTRING::from(path);
                // SAFETY: a valid query and counter path.
                let s = unsafe { PdhAddEnglishCounterW(q, PCWSTR(wide.as_ptr()), 0, &mut c) };
                if s == 0 {
                    Some(c)
                } else {
                    p.unavailable
                        .insert(field.into(), format!("counter {path} unavailable ({s:#x})"));
                    None
                }
            };
            p.cpu_total = add(&mut p, "cpu_total", r"\Processor(_Total)\% Processor Time");
            p.gpu_engine = add(&mut p, "gpu_3d", r"\GPU Engine(*)\Utilization Percentage");
            p.gpu_process_mem = add(&mut p, "vram_process", r"\GPU Process Memory(*)\Dedicated Usage");
            p.gpu_adapter_mem = add(&mut p, "vram_adapter", r"\GPU Adapter Memory(*)\Dedicated Usage");
            p.disk_read = add(&mut p, "disk_read_mib", r"\PhysicalDisk(_Total)\Disk Read Bytes/sec");
            p.disk_latency = add(&mut p, "disk_read_latency", r"\PhysicalDisk(_Total)\Avg. Disk sec/Read");
            p
        }

        pub fn unavailable(&self) -> BTreeMap<String, String> {
            self.unavailable.clone()
        }

        fn single(c: Option<PDH_HCOUNTER>) -> Option<f64> {
            let c = c?;
            let mut v = PDH_FMT_COUNTERVALUE::default();
            // SAFETY: a counter of a collected query.
            let s = unsafe { PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE, None, &mut v) };
            if s != 0 || v.CStatus != 0 {
                return None;
            }
            // SAFETY: PDH_FMT_DOUBLE selects the double member.
            Some(unsafe { v.Anonymous.doubleValue })
        }

        fn array(c: Option<PDH_HCOUNTER>) -> Option<Vec<(String, f64)>> {
            let c = c?;
            let (mut size, mut count) = (0u32, 0u32);
            // SAFETY: a size query.
            let s = unsafe { PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, None) };
            if s != PDH_MORE_DATA || size == 0 {
                return (s == 0).then(Vec::new);
            }
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            let items = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            // SAFETY: the buffer holds `size` bytes, 8-byte aligned.
            let s = unsafe { PdhGetFormattedCounterArrayW(c, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) };
            if s != 0 {
                return None;
            }
            let mut out = Vec::with_capacity(count as usize);
            for i in 0..count as usize {
                // SAFETY: PDH wrote `count` items; names point into the same buffer.
                let item = unsafe { &*items.add(i) };
                let name = unsafe { item.szName.to_string() }.unwrap_or_default();
                if item.FmtValue.CStatus == 0 {
                    // SAFETY: PDH_FMT_DOUBLE selects the double member.
                    out.push((name, unsafe { item.FmtValue.Anonymous.doubleValue }));
                }
            }
            Some(out)
        }

        pub fn sample(&mut self) -> Option<SystemSample> {
            let now = Instant::now();
            let mut s = SystemSample::default();
            if let Some(q) = self.query {
                // SAFETY: a valid query.
                let collected = unsafe { PdhCollectQueryData(q) } == 0;
                // Rate counters need two collections; skip PDH values on the first.
                if collected && self.primed {
                    s.cpu_total_pct = Self::single(self.cpu_total);
                    s.disk_read_mib_s = Self::single(self.disk_read).map(|b| b / MIB);
                    s.disk_read_latency_ms = Self::single(self.disk_latency).map(|sec| sec * 1000.0);
                    let pid_tag = self.pid.map(|p| format!("pid_{p}_"));
                    if let Some(engines) = Self::array(self.gpu_engine) {
                        let three_d = engines.iter().filter(|(n, _)| n.contains("engtype_3D"));
                        // `+ 0.0` turns the -0.0 an empty f64 sum gives into 0.0.
                        let total: f64 = three_d.clone().map(|(_, v)| v).sum::<f64>() + 0.0;
                        s.gpu_3d_total_pct = Some(total.min(100.0));
                        if let Some(tag) = &pid_tag {
                            let own: f64 = three_d
                                .filter(|(n, _)| n.starts_with(tag.as_str()))
                                .map(|(_, v)| v)
                                .sum::<f64>()
                                + 0.0;
                            s.gpu_3d_process_pct = Some(own.min(100.0));
                        }
                    }
                    if let (Some(tag), Some(mem)) = (&pid_tag, Self::array(self.gpu_process_mem)) {
                        let own: f64 = mem
                            .iter()
                            .filter(|(n, _)| n.starts_with(tag.as_str()))
                            .map(|(_, v)| v)
                            .sum::<f64>()
                            + 0.0;
                        s.vram_process_mib = Some(own / MIB);
                    }
                    if let Some(mem) = Self::array(self.gpu_adapter_mem) {
                        s.vram_adapter_mib = mem.iter().map(|(_, v)| *v / MIB).reduce(f64::max);
                    }
                }
                self.primed |= collected;
            }
            let mut m = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            // SAFETY: dwLength is set.
            if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
                s.ram_available_mib = Some(m.ullAvailPhys as f64 / MIB);
                s.ram_used_mib = Some((m.ullTotalPhys - m.ullAvailPhys) as f64 / MIB);
            }
            if let Some(h) = self.process {
                let mut pm = PROCESS_MEMORY_COUNTERS_EX {
                    cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                    ..Default::default()
                };
                // SAFETY: the EX struct starts with the base struct and cb says its size.
                if unsafe {
                    GetProcessMemoryInfo(
                        h,
                        (&mut pm as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(),
                        pm.cb,
                    )
                }
                .is_ok()
                {
                    s.process_working_set_mib = Some(pm.WorkingSetSize as f64 / MIB);
                    s.process_private_mib = Some(pm.PrivateUsage as f64 / MIB);
                }
                let (mut c, mut e, mut k, mut u) = Default::default();
                let mut io = IO_COUNTERS::default();
                // SAFETY: out-parameters for a valid handle.
                let times = unsafe { GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) }.is_ok();
                // SAFETY: as above.
                let ios = unsafe { GetProcessIoCounters(h, &mut io) }.is_ok();
                if times && ios {
                    let cpu = ft(k) + ft(u);
                    if let Some((t, last_cpu, last_read)) = self.last {
                        let wall = now.duration_since(t).as_secs_f64();
                        if wall > 0.0 {
                            let used = cpu.saturating_sub(last_cpu) as f64 / 1e7;
                            s.cpu_process_pct = Some((used / wall / self.logical * 100.0).min(100.0));
                            s.process_read_mib_s =
                                Some(io.ReadTransferCount.saturating_sub(last_read) as f64 / MIB / wall);
                        }
                    }
                    self.last = Some((now, cpu, io.ReadTransferCount));
                }
            }
            Some(s)
        }
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            if let Some(q) = self.query.take() {
                // SAFETY: closing our own query.
                unsafe { PdhCloseQuery(q) };
            }
            if let Some(h) = self.process.take() {
                // SAFETY: closing our own handle.
                let _ = unsafe { CloseHandle(h) };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_reports_gaps_with_reasons() {
        let log = SystemLog {
            samples: (0..5)
                .map(|i| SystemSample {
                    t_s: i as f64,
                    cpu_total_pct: Some(20.0 + i as f64),
                    ram_used_mib: Some(12_000.0),
                    ..Default::default()
                })
                .collect(),
            unavailable: BTreeMap::from([("gpu_3d".into(), "counter missing".into())]),
        };
        let w = log.window(1.0, 4.0);
        assert_eq!(w.samples.len(), 3);
        let s = w.summary();
        assert_eq!(s.fields["cpu_total_pct"].median, 22.0);
        assert_eq!(s.fields["cpu_total_pct"].max, 23.0);
        assert_eq!(s.unavailable["gpu_3d_process_pct"], "counter missing");
        assert_eq!(s.unavailable["disk_read_mib_s"], "no samples in the measurement window");
    }

    #[test]
    fn sampler_starts_and_stops() {
        let sampler = Sampler::start(Some(std::process::id()), Instant::now(), Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(350));
        let log = sampler.stop();
        if cfg!(windows) {
            assert!(!log.samples.is_empty());
            assert!(log.samples.iter().any(|s| s.ram_used_mib.is_some()));
        } else {
            assert!(log.samples.is_empty());
            assert!(!log.unavailable.is_empty());
        }
    }
}
