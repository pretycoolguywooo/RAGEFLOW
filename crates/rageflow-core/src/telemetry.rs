//! Reader for VODKA-RAGEFLOW's telemetry channel, format version 1.
//!
//! The format is specified in the VODKA-RAGEFLOW repository, `rageflow/TELEMETRY.md`. This
//! module is an independent reader written from that document: RAGEFLOW never links VODKA
//! code. A writer-made image (`tests/fixtures/telemetry-v1.txt`, copied from
//! VODKA-RAGEFLOW's `crates/rageflow-telemetry`) keeps the two in step.
//!
//! - [`Reader`] reads records from any [`Bytes`]: a live section on Windows ([`Section`]),
//!   or a copied image in tests.
//! - [`MemoryView`], [`StreamingView`] and [`FrameSummary`] turn consecutive records into
//!   the figures the app's Memory and Streaming pages show. Nothing is estimated: a value
//!   the runtime did not report stays `None`.
//! - [`Collector`] follows one `vodka.exe` during a run, writes `telemetry-frames.csv`,
//!   `telemetry-status.csv` and `telemetry.json`, and forwards live updates.

use anyhow::{Context, Result, bail};
use serde::Serialize;
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

pub const MAGIC: [u8; 8] = *b"RFTELEM1";
pub const VERSION: u32 = 1;
pub const UNAVAILABLE: u64 = u64::MAX;

/// Header offsets (TELEMETRY.md, "Header").
pub mod hdr {
    pub const MAGIC: usize = 0;
    pub const VERSION: usize = 8;
    pub const HEADER_BYTES: usize = 12;
    pub const FRAME_RECORD_BYTES: usize = 16;
    pub const FRAME_CAPACITY: usize = 20;
    pub const STATUS_RECORD_BYTES: usize = 24;
    pub const STATUS_CAPACITY: usize = 28;
    pub const FRAME_OFFSET: usize = 32;
    pub const STATUS_OFFSET: usize = 40;
    pub const TOTAL_BYTES: usize = 48;
    pub const PID: usize = 56;
    pub const QPC_FREQUENCY: usize = 64;
    pub const CREATED_QPC: usize = 72;
    pub const FRAME_SEQ: usize = 80;
    pub const STATUS_SEQ: usize = 88;
    pub const HEARTBEAT_QPC: usize = 96;
    pub const STATE: usize = 104;
    pub const FRAME_EVERY: usize = 108;
    pub const PERIOD_MS: usize = 112;
    pub const RUNTIME_VERSION: usize = 128;
    pub const FORK_VERSION: usize = 160;
    pub const BUILD_ID: usize = 192;
    pub const UPSTREAM: usize = 256;
}

/// Status record field indices (TELEMETRY.md, "Status record").
pub mod f {
    pub const QPC: usize = 1;
    pub const UPTIME_MS: usize = 2;
    pub const PRESENTS_TOTAL: usize = 3;
    pub const FRAME_LINE_AGE_MS: usize = 4;
    pub const FPS_MILLI: usize = 5;
    pub const SUBMIT_PREP_NS_PER_FRAME: usize = 6;
    pub const GPU_WAIT_NS_PER_FRAME: usize = 7;
    pub const COPIES_NS_PER_FRAME: usize = 8;
    pub const COPIES_BYTES_PER_FRAME: usize = 9;
    pub const COPYBACK_NS_PER_FRAME: usize = 10;
    pub const LINE_DRAWS: usize = 11;
    pub const LINE_FRAMES: usize = 12;
    pub const LINE_DROPPED_DRAWS: usize = 13;
    pub const LINE_INDIRECT: usize = 14;
    pub const GPU_BUSY_PERCENT: usize = 15;
    pub const VRAM_BUDGET: usize = 16;
    pub const VRAM_SYSTEM_BUDGET: usize = 17;
    pub const VRAM_USED: usize = 18;
    pub const VRAM_TARGET: usize = 19;
    pub const VRAM_RESERVE: usize = 20;
    pub const VRAM_FIGURES_AGE_MS: usize = 21;
    pub const PRESSURE_LEVEL: usize = 22;
    pub const POOL_CARD: usize = 23;
    pub const POOL_PC: usize = 37;
    pub const HEAPS_FREE_CARD: usize = 51;
    pub const HEAPS_FREE_PC: usize = 52;
    pub const STREAMED_HEAPS_FREE: usize = 53;
    pub const KEPT_MIP_BYTES: usize = 54;
    pub const PAGER_REFUSALS_TOTAL: usize = 55;
    pub const PROCESS_WORKING_SET: usize = 56;
    pub const PROCESS_PRIVATE_BYTES: usize = 57;
    pub const PROCESS_PEAK_WORKING_SET: usize = 58;
    pub const SYSTEM_RAM_TOTAL: usize = 59;
    pub const SYSTEM_RAM_AVAILABLE: usize = 60;
    pub const SYSTEM_COMMIT_USED: usize = 61;
    pub const SYSTEM_COMMIT_LIMIT: usize = 62;
    pub const PIPELINES_MAKING: usize = 63;
    pub const PIPELINES_PENDING: usize = 64;
    pub const PIPELINES_FINISHED_TOTAL: usize = 65;
    pub const SHADER_CACHE_HITS_TOTAL: usize = 66;
    pub const SHADER_TRANSLATIONS_TOTAL: usize = 67;
    pub const SHADER_STORE_FAILURES_TOTAL: usize = 68;
    pub const BLOB_MADE_WITHOUT_TOTAL: usize = 69;
    pub const BLOB_NO_ENTRY_TOTAL: usize = 70;
    pub const BLOB_DAMAGED_TOTAL: usize = 71;
    pub const BLOB_REFUSED_TOTAL: usize = 72;
    pub const BLOB_WRITE_FAILED_TOTAL: usize = 73;
    pub const BLOB_PENDING_WRITES: usize = 74;
    pub const BLOB_DISK_LOADED_TOTAL: usize = 75;
    pub const REPLACEMENTS_REFUSED_TOTAL: usize = 76;
    const S: usize = 77;
    pub const DS_PLAIN: usize = S;
    pub const DS_DECODED: usize = S + 1;
    pub const DS_STORED: usize = S + 2;
    pub const DS_FAILED: usize = S + 3;
    pub const DS_BYTES_PLAIN: usize = S + 4;
    pub const DS_BYTES_DECODED: usize = S + 5;
    pub const DS_BYTES_STORED: usize = S + 6;
    pub const DS_READS: usize = S + 7;
    pub const DS_READ_BYTES: usize = S + 8;
    pub const DS_READ_NS: usize = S + 9;
    pub const DS_READ_NS_MAX: usize = S + 10;
    pub const DS_QUEUE_NS: usize = S + 11;
    pub const DS_QUEUED: usize = S + 12;
    pub const DS_QUEUE_NS_MAX: usize = S + 13;
    pub const DS_STATUS_NS: usize = S + 14;
    pub const DS_STATUSES: usize = S + 15;
    pub const DS_STATUS_NS_MAX: usize = S + 16;
    pub const DS_SLOW: usize = S + 17;
    pub const DS_DEPTH_MAX: usize = S + 18;
    pub const DS_STAGING_REFUSED: usize = S + 19;
    pub const DS_INFLATE_NS: usize = S + 20;
    pub const DS_UNPACK_NS: usize = S + 21;
    pub const STORE_HITS_TOTAL: usize = 99;
    pub const STORE_HIT_BYTES_TOTAL: usize = 100;
    pub const STORE_MISSES_TOTAL: usize = 101;
    pub const STORE_STORED_TOTAL: usize = 102;
    pub const STORE_STORED_BYTES_TOTAL: usize = 103;
    pub const STORE_DATA_BYTES: usize = 104;
    pub const INFLATE_CACHE_HITS_TOTAL: usize = 105;
    pub const INFLATE_CACHE_LOOKUPS_TOTAL: usize = 106;
    const M: usize = 107;
    pub const MIP_READS: usize = M;
    pub const MIP_READ_BYTES: usize = M + 1;
    pub const MIP_UNCOUNTED: usize = M + 2;
    pub const MIP_KEPT_HITS: usize = M + 3;
    pub const MIP_KEPT_MISSES: usize = M + 4;
    pub const MIP_KEPT_ENTERED: usize = M + 5;
    pub const MIP_EVICTED: usize = M + 6;
    pub const MIP_EVICTED_BYTES: usize = M + 7;
    pub const MIP_WAIT_US: usize = M + 8;
    pub const FRAME_RECORDS_TOTAL: usize = 116;
    pub const FRAMES_SKIPPED_TOTAL: usize = 117;
    pub const FRAME_WRITE_SAMPLES_TOTAL: usize = 118;
    pub const FRAME_WRITE_TICKS_TOTAL: usize = 119;
    pub const STATUS_COMPOSE_TICKS: usize = 120;
    pub const FIELDS: usize = 128;
}

/// `hostmem::POOLS` order (TELEMETRY.md).
pub const POOLS: [&str; 14] = [
    "streamed",
    "textures",
    "copies",
    "fed_heap",
    "geometry",
    "ray_tracing",
    "bind",
    "frame_gen",
    "sharpen",
    "ray_reconstruction",
    "upload",
    "read_back",
    "diagnostics",
    "alias_pool",
];

/// Column names of `telemetry-status.csv`: every defined status field by index.
pub fn status_names() -> Vec<(usize, String)> {
    let mut v: Vec<(usize, String)> = [
        (f::QPC, "qpc"),
        (f::UPTIME_MS, "uptime_ms"),
        (f::PRESENTS_TOTAL, "presents_total"),
        (f::FRAME_LINE_AGE_MS, "frame_line_age_ms"),
        (f::FPS_MILLI, "fps_milli"),
        (f::SUBMIT_PREP_NS_PER_FRAME, "submit_prep_ns_per_frame"),
        (f::GPU_WAIT_NS_PER_FRAME, "gpu_wait_ns_per_frame"),
        (f::COPIES_NS_PER_FRAME, "copies_ns_per_frame"),
        (f::COPIES_BYTES_PER_FRAME, "copies_bytes_per_frame"),
        (f::COPYBACK_NS_PER_FRAME, "copyback_ns_per_frame"),
        (f::LINE_DRAWS, "line_draws"),
        (f::LINE_FRAMES, "line_frames"),
        (f::LINE_DROPPED_DRAWS, "line_dropped_draws"),
        (f::LINE_INDIRECT, "line_indirect"),
        (f::GPU_BUSY_PERCENT, "gpu_busy_percent"),
        (f::VRAM_BUDGET, "vram_budget"),
        (f::VRAM_SYSTEM_BUDGET, "vram_system_budget"),
        (f::VRAM_USED, "vram_used"),
        (f::VRAM_TARGET, "vram_target"),
        (f::VRAM_RESERVE, "vram_reserve"),
        (f::VRAM_FIGURES_AGE_MS, "vram_figures_age_ms"),
        (f::PRESSURE_LEVEL, "pressure_level"),
        (f::HEAPS_FREE_CARD, "heaps_free_card"),
        (f::HEAPS_FREE_PC, "heaps_free_pc"),
        (f::STREAMED_HEAPS_FREE, "streamed_heaps_free"),
        (f::KEPT_MIP_BYTES, "kept_mip_bytes"),
        (f::PAGER_REFUSALS_TOTAL, "pager_refusals_total"),
        (f::PROCESS_WORKING_SET, "process_working_set"),
        (f::PROCESS_PRIVATE_BYTES, "process_private_bytes"),
        (f::PROCESS_PEAK_WORKING_SET, "process_peak_working_set"),
        (f::SYSTEM_RAM_TOTAL, "system_ram_total"),
        (f::SYSTEM_RAM_AVAILABLE, "system_ram_available"),
        (f::SYSTEM_COMMIT_USED, "system_commit_used"),
        (f::SYSTEM_COMMIT_LIMIT, "system_commit_limit"),
        (f::PIPELINES_MAKING, "pipelines_making"),
        (f::PIPELINES_PENDING, "pipelines_pending"),
        (f::PIPELINES_FINISHED_TOTAL, "pipelines_finished_total"),
        (f::SHADER_CACHE_HITS_TOTAL, "shader_cache_hits_total"),
        (f::SHADER_TRANSLATIONS_TOTAL, "shader_translations_total"),
        (f::SHADER_STORE_FAILURES_TOTAL, "shader_store_failures_total"),
        (f::BLOB_MADE_WITHOUT_TOTAL, "blob_made_without_total"),
        (f::BLOB_NO_ENTRY_TOTAL, "blob_no_entry_total"),
        (f::BLOB_DAMAGED_TOTAL, "blob_damaged_total"),
        (f::BLOB_REFUSED_TOTAL, "blob_refused_total"),
        (f::BLOB_WRITE_FAILED_TOTAL, "blob_write_failed_total"),
        (f::BLOB_PENDING_WRITES, "blob_pending_writes"),
        (f::BLOB_DISK_LOADED_TOTAL, "blob_disk_loaded_total"),
        (f::REPLACEMENTS_REFUSED_TOTAL, "replacements_refused_total"),
        (f::DS_PLAIN, "ds_plain_total"),
        (f::DS_DECODED, "ds_decoded_total"),
        (f::DS_STORED, "ds_stored_total"),
        (f::DS_FAILED, "ds_failed_total"),
        (f::DS_BYTES_PLAIN, "ds_bytes_plain_total"),
        (f::DS_BYTES_DECODED, "ds_bytes_decoded_total"),
        (f::DS_BYTES_STORED, "ds_bytes_stored_total"),
        (f::DS_READS, "ds_reads_total"),
        (f::DS_READ_BYTES, "ds_read_bytes_total"),
        (f::DS_READ_NS, "ds_read_ns_total"),
        (f::DS_READ_NS_MAX, "ds_read_ns_max"),
        (f::DS_QUEUE_NS, "ds_queue_ns_total"),
        (f::DS_QUEUED, "ds_queued_total"),
        (f::DS_QUEUE_NS_MAX, "ds_queue_ns_max"),
        (f::DS_STATUS_NS, "ds_status_ns_total"),
        (f::DS_STATUSES, "ds_statuses_total"),
        (f::DS_STATUS_NS_MAX, "ds_status_ns_max"),
        (f::DS_SLOW, "ds_slow_total"),
        (f::DS_DEPTH_MAX, "ds_depth_max"),
        (f::DS_STAGING_REFUSED, "ds_staging_refused_total"),
        (f::DS_INFLATE_NS, "ds_inflate_ns_total"),
        (f::DS_UNPACK_NS, "ds_unpack_ns_total"),
        (f::STORE_HITS_TOTAL, "store_hits_total"),
        (f::STORE_HIT_BYTES_TOTAL, "store_hit_bytes_total"),
        (f::STORE_MISSES_TOTAL, "store_misses_total"),
        (f::STORE_STORED_TOTAL, "store_stored_total"),
        (f::STORE_STORED_BYTES_TOTAL, "store_stored_bytes_total"),
        (f::STORE_DATA_BYTES, "store_data_bytes"),
        (f::INFLATE_CACHE_HITS_TOTAL, "inflate_cache_hits_total"),
        (f::INFLATE_CACHE_LOOKUPS_TOTAL, "inflate_cache_lookups_total"),
        (f::MIP_READS, "mip_reads_total"),
        (f::MIP_READ_BYTES, "mip_read_bytes_total"),
        (f::MIP_KEPT_HITS, "mip_kept_hits_total"),
        (f::MIP_KEPT_MISSES, "mip_kept_misses_total"),
        (f::MIP_KEPT_ENTERED, "mip_kept_entered_total"),
        (f::MIP_EVICTED, "mip_evicted_total"),
        (f::MIP_EVICTED_BYTES, "mip_evicted_bytes_total"),
        (f::MIP_WAIT_US, "mip_wait_us_total"),
        (f::FRAME_RECORDS_TOTAL, "frame_records_total"),
        (f::FRAMES_SKIPPED_TOTAL, "frames_skipped_total"),
        (f::FRAME_WRITE_SAMPLES_TOTAL, "frame_write_samples_total"),
        (f::FRAME_WRITE_TICKS_TOTAL, "frame_write_ticks_total"),
        (f::STATUS_COMPOSE_TICKS, "status_compose_ticks"),
    ]
    .into_iter()
    .map(|(i, n)| (i, n.to_string()))
    .collect();
    for (i, p) in POOLS.iter().enumerate() {
        v.push((f::POOL_CARD + i, format!("pool_card_{p}")));
        v.push((f::POOL_PC + i, format!("pool_pc_{p}")));
    }
    v.sort_by_key(|(i, _)| *i);
    v
}

/// Bytes of a channel: a live section, or a copy.
pub trait Bytes {
    fn len(&self) -> usize;
    /// Acquire load of the aligned u64 at `at` (0 out of bounds).
    fn u64_at(&self, at: usize) -> u64;
    fn u32_at(&self, at: usize) -> u32 {
        let w = self.u64_at(at & !7);
        if at & 4 == 0 { w as u32 } else { (w >> 32) as u32 }
    }
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// A copied image (tests, fixtures, saved snapshots).
#[derive(Clone)]
pub struct Image(pub Vec<u8>);

impl Bytes for Image {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn u64_at(&self, at: usize) -> u64 {
        self.0
            .get(at..at + 8)
            .map_or(0, |b| u64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
    }
}

impl Image {
    /// Builds an image from VODKA-RAGEFLOW's fixture text: `offset value` hex pairs.
    pub fn from_fixture(text: &str, len: usize) -> Result<Image> {
        let mut b = vec![0u8; len];
        for line in text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let (a, v) = line.split_once(' ').context("fixture line without a value")?;
            let at = usize::from_str_radix(a, 16)?;
            let v = u64::from_str_radix(v.trim(), 16)?;
            if at % 8 != 0 || at + 8 > len {
                bail!("fixture offset {at:#x} is not an aligned word in {len} bytes");
            }
            b[at..at + 8].copy_from_slice(&v.to_le_bytes());
        }
        Ok(Image(b))
    }

    pub fn set_u64(&mut self, at: usize, v: u64) {
        self.0[at..at + 8].copy_from_slice(&v.to_le_bytes());
    }
}

/// Why a channel cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FormatError {
    NotPublished,
    BadMagic,
    UnsupportedVersion { version: u32 },
    BadLayout { reason: String },
}

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FormatError::NotPublished => write!(f, "the channel has no header yet"),
            FormatError::BadMagic => write!(f, "not a VODKA-RAGEFLOW telemetry channel"),
            FormatError::UnsupportedVersion { version } => {
                write!(
                    f,
                    "telemetry format {version} is not supported (RAGEFLOW reads {VERSION})"
                )
            }
            FormatError::BadLayout { reason } => write!(f, "invalid telemetry layout: {reason}"),
        }
    }
}

impl std::error::Error for FormatError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Header {
    pub version: u32,
    pub pid: u32,
    pub frame_record_bytes: usize,
    pub frame_capacity: usize,
    pub frame_offset: usize,
    pub status_record_bytes: usize,
    pub status_capacity: usize,
    pub status_offset: usize,
    pub total_bytes: usize,
    pub qpc_frequency: u64,
    pub created_qpc: u64,
    pub frame_every: u32,
    pub period_ms: u32,
    pub runtime_version: String,
    pub fork_version: String,
    pub build_id: String,
    pub upstream: String,
}

fn text(b: &dyn Bytes, at: usize, len: usize) -> String {
    let mut out = Vec::with_capacity(len);
    'words: for w in (at..at + len).step_by(8) {
        for byte in b.u64_at(w).to_le_bytes() {
            if byte == 0 {
                break 'words;
            }
            out.push(byte);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Header {
    pub fn parse(b: &dyn Bytes) -> Result<Header, FormatError> {
        let magic = b.u64_at(hdr::MAGIC);
        if magic == 0 {
            return Err(FormatError::NotPublished);
        }
        if magic.to_le_bytes() != MAGIC {
            return Err(FormatError::BadMagic);
        }
        let version = b.u32_at(hdr::VERSION);
        if version != VERSION {
            return Err(FormatError::UnsupportedVersion { version });
        }
        let h = Header {
            version,
            pid: b.u32_at(hdr::PID),
            frame_record_bytes: b.u32_at(hdr::FRAME_RECORD_BYTES) as usize,
            frame_capacity: b.u32_at(hdr::FRAME_CAPACITY) as usize,
            frame_offset: b.u64_at(hdr::FRAME_OFFSET) as usize,
            status_record_bytes: b.u32_at(hdr::STATUS_RECORD_BYTES) as usize,
            status_capacity: b.u32_at(hdr::STATUS_CAPACITY) as usize,
            status_offset: b.u64_at(hdr::STATUS_OFFSET) as usize,
            total_bytes: b.u64_at(hdr::TOTAL_BYTES) as usize,
            qpc_frequency: b.u64_at(hdr::QPC_FREQUENCY),
            created_qpc: b.u64_at(hdr::CREATED_QPC),
            frame_every: b.u32_at(hdr::FRAME_EVERY),
            period_ms: b.u32_at(hdr::PERIOD_MS),
            runtime_version: text(b, hdr::RUNTIME_VERSION, 32),
            fork_version: text(b, hdr::FORK_VERSION, 32),
            build_id: text(b, hdr::BUILD_ID, 64),
            upstream: text(b, hdr::UPSTREAM, 64),
        };
        let bad = |reason: &str| Err(FormatError::BadLayout { reason: reason.into() });
        let header_bytes = b.u32_at(hdr::HEADER_BYTES) as usize;
        if header_bytes < 320 || !header_bytes.is_multiple_of(8) {
            return bad("header size");
        }
        if h.frame_record_bytes != 64 {
            return bad("frame record size is not 64");
        }
        if h.status_record_bytes < 8 * (f::STATUS_COMPOSE_TICKS + 1) || !h.status_record_bytes.is_multiple_of(8) {
            return bad("status record size");
        }
        if h.frame_capacity == 0 || h.status_capacity == 0 {
            return bad("empty ring");
        }
        let frame_end = h
            .frame_offset
            .checked_add(h.frame_capacity.saturating_mul(h.frame_record_bytes));
        let status_end = h
            .status_offset
            .checked_add(h.status_capacity.saturating_mul(h.status_record_bytes));
        match (frame_end, status_end) {
            (Some(fe), Some(se))
                if h.frame_offset >= header_bytes
                    && h.status_offset >= fe
                    && se <= h.total_bytes
                    && h.total_bytes <= b.len()
                    && h.frame_offset.is_multiple_of(8)
                    && h.status_offset.is_multiple_of(8) => {}
            _ => return bad("rings outside the section"),
        }
        if h.qpc_frequency == 0 {
            return bad("zero QPC frequency");
        }
        Ok(h)
    }
}

/// One present (TELEMETRY.md, "Frame record").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct FrameRecord {
    pub n: u64,
    pub qpc: u64,
    pub interval_us: u32,
    pub prep_us: u32,
    pub pre_prep_us: u32,
    pub gpu_wait_us: u32,
    pub present_us: u32,
    pub pso_wait_us: u32,
    pub residency_us: u32,
    pub thin_wait_us: u32,
    pub frame_wait_us: u32,
    pub heapfeed_us: u32,
    pub dlssfg_us: u32,
    pub draws: u32,
}

/// One status record: its index and all of its fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRecord {
    pub n: u64,
    pub fields: Vec<u64>,
}

impl StatusRecord {
    pub fn get(&self, i: usize) -> Option<u64> {
        self.fields.get(i).copied().filter(|&v| v != UNAVAILABLE)
    }
    pub fn raw(&self, i: usize) -> u64 {
        self.fields.get(i).copied().unwrap_or(UNAVAILABLE)
    }
}

/// What one [`Reader::poll`] found.
#[derive(Debug, Default, Clone)]
pub struct Poll {
    pub frames: Vec<FrameRecord>,
    pub statuses: Vec<StatusRecord>,
    /// Records overwritten before they could be read, or torn while reading.
    pub lost_frames: u64,
    pub lost_statuses: u64,
}

/// Reads records in order, remembering where it stopped.
pub struct Reader<B: Bytes> {
    bytes: B,
    pub header: Header,
    next_frame: u64,
    next_status: u64,
    pub lost_frames: u64,
    pub lost_statuses: u64,
}

fn seqlock<B: Bytes, T>(b: &B, at: usize, n: u64, read: impl FnOnce(&B) -> T) -> Option<T> {
    let want = (n + 1) * 2;
    if b.u64_at(at) != want {
        return None;
    }
    let v = read(b);
    std::sync::atomic::fence(Ordering::Acquire);
    (b.u64_at(at) == want).then_some(v)
}

impl<B: Bytes> Reader<B> {
    pub fn new(bytes: B) -> Result<Reader<B>, FormatError> {
        let header = Header::parse(&bytes)?;
        Ok(Reader {
            bytes,
            header,
            next_frame: 0,
            next_status: 0,
            lost_frames: 0,
            lost_statuses: 0,
        })
    }

    pub fn bytes(&self) -> &B {
        &self.bytes
    }

    /// Starts from the newest records instead of the oldest still in the rings (for a
    /// reader that attaches to a running game and only wants what comes next).
    pub fn skip_to_end(&mut self) {
        self.next_frame = self.bytes.u64_at(hdr::FRAME_SEQ);
        self.next_status = self.bytes.u64_at(hdr::STATUS_SEQ);
    }

    pub fn frames_written(&self) -> u64 {
        self.bytes.u64_at(hdr::FRAME_SEQ)
    }

    pub fn statuses_written(&self) -> u64 {
        self.bytes.u64_at(hdr::STATUS_SEQ)
    }

    /// Reads up to `max` new records of each kind.
    pub fn poll(&mut self, max: usize) -> Poll {
        let h = &self.header;
        let mut out = Poll::default();
        let written = self.bytes.u64_at(hdr::FRAME_SEQ);
        if written < self.next_frame {
            // A writer that went backwards is not this channel's: start over.
            self.next_frame = 0;
        }
        let oldest = written.saturating_sub(h.frame_capacity as u64);
        if self.next_frame < oldest {
            out.lost_frames += oldest - self.next_frame;
            self.next_frame = oldest;
        }
        while self.next_frame < written && out.frames.len() < max {
            let n = self.next_frame;
            let at = h.frame_offset + (n as usize % h.frame_capacity) * h.frame_record_bytes;
            let rec = seqlock(&self.bytes, at, n, |b| FrameRecord {
                n,
                qpc: b.u64_at(at + 8),
                interval_us: b.u32_at(at + 16),
                prep_us: b.u32_at(at + 20),
                pre_prep_us: b.u32_at(at + 24),
                gpu_wait_us: b.u32_at(at + 28),
                present_us: b.u32_at(at + 32),
                pso_wait_us: b.u32_at(at + 36),
                residency_us: b.u32_at(at + 40),
                thin_wait_us: b.u32_at(at + 44),
                frame_wait_us: b.u32_at(at + 48),
                heapfeed_us: b.u32_at(at + 52),
                dlssfg_us: b.u32_at(at + 56),
                draws: b.u32_at(at + 60),
            });
            match rec {
                Some(r) => out.frames.push(r),
                None => out.lost_frames += 1,
            }
            self.next_frame += 1;
        }
        let written = self.bytes.u64_at(hdr::STATUS_SEQ);
        if written < self.next_status {
            self.next_status = 0;
        }
        let oldest = written.saturating_sub(h.status_capacity as u64);
        if self.next_status < oldest {
            out.lost_statuses += oldest - self.next_status;
            self.next_status = oldest;
        }
        let fields = (h.status_record_bytes / 8).min(f::FIELDS);
        while self.next_status < written && out.statuses.len() < max {
            let n = self.next_status;
            let at = h.status_offset + (n as usize % h.status_capacity) * h.status_record_bytes;
            let rec = seqlock(&self.bytes, at, n, |b| StatusRecord {
                n,
                fields: (0..fields)
                    .map(|i| if i == 0 { 0 } else { b.u64_at(at + i * 8) })
                    .collect(),
            });
            match rec {
                Some(r) => out.statuses.push(r),
                None => out.lost_statuses += 1,
            }
            self.next_status += 1;
        }
        self.lost_frames += out.lost_frames;
        self.lost_statuses += out.lost_statuses;
        out
    }

    /// The runtime's state as the header shows it. `now_qpc` is this machine's QPC.
    pub fn health(&self, now_qpc: Option<u64>) -> Health {
        let state = match self.bytes.u32_at(hdr::STATE) {
            1 => ChannelState::Running,
            2 => ChannelState::Closed,
            _ => ChannelState::Unknown,
        };
        let heartbeat = self.bytes.u64_at(hdr::HEARTBEAT_QPC);
        let age = now_qpc.map(|now| now.saturating_sub(heartbeat) as f64 / self.header.qpc_frequency as f64);
        let stale_after = (f64::from(self.header.period_ms.max(100)) / 1000.0 * 3.0).max(3.0);
        Health {
            state,
            heartbeat_age_s: age,
            stale: age.is_some_and(|a| a > stale_after),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelState {
    Running,
    Closed,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Health {
    pub state: ChannelState,
    pub heartbeat_age_s: Option<f64>,
    /// No status record for three periods (at least 3 s): stuck, paused or gone.
    pub stale: bool,
}

/// This machine's QPC (Windows), the clock the runtime stamps records with.
pub fn now_qpc() -> Option<u64> {
    #[cfg(windows)]
    {
        let mut t = 0i64;
        // SAFETY: writes one i64.
        unsafe { windows::Win32::System::Performance::QueryPerformanceCounter(&mut t).ok()? };
        Some(t as u64)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The section's name for a process.
pub fn section_name(pid: u32) -> String {
    format!("Local\\VODKA-RAGEFLOW-{pid}")
}

/// Why a section could not be opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenError {
    /// No such section: the runtime is stock VODKA, telemetry is off, or it has not started.
    NotFound,
    Unsupported {
        reason: String,
    },
    Failed {
        reason: String,
    },
    Format(FormatError),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, fm: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::NotFound => write!(fm, "no telemetry channel for this process"),
            OpenError::Unsupported { reason } | OpenError::Failed { reason } => write!(fm, "{reason}"),
            OpenError::Format(e) => write!(fm, "{e}"),
        }
    }
}

/// A live section, mapped read-only.
#[cfg(windows)]
pub struct Section {
    handle: windows::Win32::Foundation::HANDLE,
    view: windows::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS,
    len: usize,
}

#[cfg(windows)]
// SAFETY: the view is only read through atomic loads; the handle is owned.
unsafe impl Send for Section {}

#[cfg(windows)]
impl Section {
    pub fn open(pid: u32) -> Result<Section, OpenError> {
        use windows::Win32::Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, GetLastError};
        use windows::Win32::System::Memory::{
            FILE_MAP_READ, MEMORY_BASIC_INFORMATION, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery,
        };
        use windows::core::HSTRING;
        let name = HSTRING::from(section_name(pid));
        // SAFETY: opens by name for reading; closed on every error path and in Drop.
        unsafe {
            let handle = match OpenFileMappingW(FILE_MAP_READ.0, false, &name) {
                Ok(h) => h,
                Err(e) => {
                    return Err(if GetLastError() == ERROR_FILE_NOT_FOUND {
                        OpenError::NotFound
                    } else {
                        OpenError::Failed {
                            reason: format!("OpenFileMappingW: {e}"),
                        }
                    });
                }
            };
            let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0);
            if view.Value.is_null() {
                let _ = CloseHandle(handle);
                return Err(OpenError::Failed {
                    reason: "MapViewOfFile failed".into(),
                });
            }
            let mut info = MEMORY_BASIC_INFORMATION::default();
            let got = VirtualQuery(
                Some(view.Value),
                &mut info,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            );
            if got == 0 {
                let _ = UnmapViewOfFile(view);
                let _ = CloseHandle(handle);
                return Err(OpenError::Failed {
                    reason: "VirtualQuery failed".into(),
                });
            }
            Ok(Section {
                handle,
                view,
                len: info.RegionSize,
            })
        }
    }
}

#[cfg(windows)]
impl Bytes for Section {
    fn len(&self) -> usize {
        self.len
    }
    fn u64_at(&self, at: usize) -> u64 {
        if !at.is_multiple_of(8) || at + 8 > self.len {
            return 0;
        }
        // SAFETY: aligned and inside the mapped view; the writer only stores whole words.
        unsafe {
            (*(self.view.Value.cast::<u8>().add(at) as *const std::sync::atomic::AtomicU64)).load(Ordering::Acquire)
        }
    }
}

#[cfg(windows)]
impl Drop for Section {
    fn drop(&mut self) {
        // SAFETY: the view and handle are ours.
        unsafe {
            let _ = windows::Win32::System::Memory::UnmapViewOfFile(self.view);
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// Opens a process's channel and checks its header.
#[cfg(windows)]
pub fn open(pid: u32) -> Result<Reader<Section>, OpenError> {
    let s = Section::open(pid)?;
    Reader::new(s).map_err(OpenError::Format)
}

#[cfg(not(windows))]
pub fn open(_pid: u32) -> Result<Reader<Image>, OpenError> {
    Err(OpenError::Unsupported {
        reason: "telemetry channels are Windows sections".into(),
    })
}

/// The type [`open`] returns on this platform.
#[cfg(windows)]
pub type LiveReader = Reader<Section>;
#[cfg(not(windows))]
pub type LiveReader = Reader<Image>;

/// Process ids of running `vodka.exe` processes (Windows), for attaching to a game
/// RAGEFLOW did not start.
pub fn vodka_processes() -> Vec<u32> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
        };
        let mut out = Vec::new();
        // SAFETY: a process snapshot, walked and closed here.
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return out;
            };
            let mut e = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut ok = Process32FirstW(snap, &mut e).is_ok();
            while ok {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(e.szExeFile.len());
                let name = String::from_utf16_lossy(&e.szExeFile[..len]);
                if name.eq_ignore_ascii_case("vodka.exe") {
                    out.push(e.th32ProcessID);
                }
                ok = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

// ------------------------------------------------------------------ derived views

fn delta(prev: Option<&StatusRecord>, cur: &StatusRecord, i: usize) -> Option<u64> {
    let p = prev?.get(i)?;
    let c = cur.get(i)?;
    c.checked_sub(p)
}

fn ratio(num: Option<u64>, den: Option<u64>) -> Option<f64> {
    match (num, den) {
        (Some(n), Some(d)) if d > 0 => Some(n as f64 / d as f64),
        _ => None,
    }
}

fn mib(v: Option<u64>) -> Option<f64> {
    v.map(|b| b as f64 / 1_048_576.0)
}

/// Seconds between two records by the runtime's own clock.
fn seconds(prev: Option<&StatusRecord>, cur: &StatusRecord, freq: u64) -> Option<f64> {
    let d = delta(prev, cur, f::QPC)?;
    (d > 0 && freq > 0).then(|| d as f64 / freq as f64)
}

/// The Memory page's figures from the newest status record and the one before.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MemoryView {
    pub system_ram_total_mib: Option<f64>,
    pub system_ram_available_mib: Option<f64>,
    pub system_ram_used_mib: Option<f64>,
    pub system_commit_used_mib: Option<f64>,
    pub system_commit_limit_mib: Option<f64>,
    pub process_working_set_mib: Option<f64>,
    pub process_private_mib: Option<f64>,
    pub process_peak_working_set_mib: Option<f64>,
    pub vram_used_mib: Option<f64>,
    pub vram_budget_mib: Option<f64>,
    pub vram_system_budget_mib: Option<f64>,
    pub vram_target_mib: Option<f64>,
    pub vram_reserve_mib: Option<f64>,
    /// Used over budget, percent.
    pub vram_budget_used_pct: Option<f64>,
    pub vram_figures_age_ms: Option<u64>,
    /// The layer's pressure level (0 none; higher asks pools to give memory back).
    pub pressure_level: Option<u64>,
    pub over_target: Option<bool>,
    /// Bytes by pool on the card and in system memory.
    pub pools: Vec<PoolBytes>,
    pub heaps_free_card_mib: Option<f64>,
    pub streamed_heaps_free_mib: Option<f64>,
    /// Kept streamed mips: the layer's RAM/VRAM texture cache.
    pub kept_mips_mib: Option<f64>,
    pub kept_mips_hit_rate: Option<f64>,
    pub kept_mips_hits_per_s: Option<f64>,
    pub kept_mips_misses_per_s: Option<f64>,
    pub evictions_per_s: Option<f64>,
    pub evicted_mib_per_s: Option<f64>,
    pub evictions_total: Option<u64>,
    pub pager_refusals_per_s: Option<f64>,
    pub inflate_cache_hit_rate: Option<f64>,
    pub store_hit_rate: Option<f64>,
    pub store_data_mib: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PoolBytes {
    pub pool: &'static str,
    pub card_mib: f64,
    pub pc_mib: f64,
}

impl MemoryView {
    pub fn from(prev: Option<&StatusRecord>, cur: &StatusRecord, freq: u64) -> MemoryView {
        let secs = seconds(prev, cur, freq);
        let per_s = |i: usize| match (delta(prev, cur, i), secs) {
            (Some(d), Some(s)) => Some(d as f64 / s),
            _ => None,
        };
        let total = cur.get(f::SYSTEM_RAM_TOTAL);
        let avail = cur.get(f::SYSTEM_RAM_AVAILABLE);
        let used = cur.get(f::VRAM_USED);
        let budget = cur.get(f::VRAM_BUDGET);
        let target = cur.get(f::VRAM_TARGET);
        let hits = delta(prev, cur, f::MIP_KEPT_HITS);
        let misses = delta(prev, cur, f::MIP_KEPT_MISSES);
        let store_hits = delta(prev, cur, f::STORE_HITS_TOTAL);
        let store_misses = delta(prev, cur, f::STORE_MISSES_TOTAL);
        MemoryView {
            system_ram_total_mib: mib(total),
            system_ram_available_mib: mib(avail),
            system_ram_used_mib: mib(total.zip(avail).map(|(t, a)| t.saturating_sub(a))),
            system_commit_used_mib: mib(cur.get(f::SYSTEM_COMMIT_USED)),
            system_commit_limit_mib: mib(cur.get(f::SYSTEM_COMMIT_LIMIT)),
            process_working_set_mib: mib(cur.get(f::PROCESS_WORKING_SET)),
            process_private_mib: mib(cur.get(f::PROCESS_PRIVATE_BYTES)),
            process_peak_working_set_mib: mib(cur.get(f::PROCESS_PEAK_WORKING_SET)),
            vram_used_mib: mib(used),
            vram_budget_mib: mib(budget),
            vram_system_budget_mib: mib(cur.get(f::VRAM_SYSTEM_BUDGET)),
            vram_target_mib: mib(target),
            vram_reserve_mib: mib(cur.get(f::VRAM_RESERVE)),
            vram_budget_used_pct: ratio(used, budget).map(|r| r * 100.0),
            vram_figures_age_ms: cur.get(f::VRAM_FIGURES_AGE_MS),
            pressure_level: cur.get(f::PRESSURE_LEVEL),
            over_target: used.zip(target).map(|(u, t)| u > t),
            pools: POOLS
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    let card = cur.get(f::POOL_CARD + i)?;
                    let pc = cur.get(f::POOL_PC + i)?;
                    Some(PoolBytes {
                        pool: p,
                        card_mib: card as f64 / 1_048_576.0,
                        pc_mib: pc as f64 / 1_048_576.0,
                    })
                })
                .collect(),
            heaps_free_card_mib: mib(cur.get(f::HEAPS_FREE_CARD)),
            streamed_heaps_free_mib: mib(cur.get(f::STREAMED_HEAPS_FREE)),
            kept_mips_mib: mib(cur.get(f::KEPT_MIP_BYTES)),
            kept_mips_hit_rate: ratio(hits, hits.zip(misses).map(|(h, m)| h + m)),
            kept_mips_hits_per_s: per_s(f::MIP_KEPT_HITS),
            kept_mips_misses_per_s: per_s(f::MIP_KEPT_MISSES),
            evictions_per_s: per_s(f::MIP_EVICTED),
            evicted_mib_per_s: per_s(f::MIP_EVICTED_BYTES).map(|b| b / 1_048_576.0),
            evictions_total: cur.get(f::MIP_EVICTED),
            pager_refusals_per_s: per_s(f::PAGER_REFUSALS_TOTAL),
            inflate_cache_hit_rate: ratio(
                delta(prev, cur, f::INFLATE_CACHE_HITS_TOTAL),
                delta(prev, cur, f::INFLATE_CACHE_LOOKUPS_TOTAL),
            ),
            store_hit_rate: ratio(store_hits, store_hits.zip(store_misses).map(|(h, m)| h + m)),
            store_data_mib: mib(cur.get(f::STORE_DATA_BYTES)),
        }
    }
}

/// The Streaming page's figures from the newest status record and the one before.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct StreamingView {
    pub interval_s: Option<f64>,
    pub requests_per_s: Option<f64>,
    pub plain_per_s: Option<f64>,
    pub decoded_per_s: Option<f64>,
    pub from_store_per_s: Option<f64>,
    pub failed_per_s: Option<f64>,
    /// Bytes delivered to the title (decoded size), MiB/s.
    pub delivered_mib_per_s: Option<f64>,
    /// Bytes read from files, MiB/s.
    pub disk_read_mib_per_s: Option<f64>,
    pub reads_per_s: Option<f64>,
    pub read_latency_avg_ms: Option<f64>,
    pub read_latency_max_ms: Option<f64>,
    pub queue_wait_avg_ms: Option<f64>,
    pub queue_wait_max_ms: Option<f64>,
    /// Submit to completion status, as the title sees a request.
    pub request_latency_avg_ms: Option<f64>,
    pub request_latency_max_ms: Option<f64>,
    /// Requests that took at least 50 ms from submit to status.
    pub slow_requests_per_s: Option<f64>,
    pub queue_depth_max: Option<u64>,
    pub staging_refusals_per_s: Option<f64>,
    /// CPU decode time per second of wall time (ms/s across workers).
    pub inflate_ms_per_s: Option<f64>,
    pub unpack_ms_per_s: Option<f64>,
    pub store_hit_rate: Option<f64>,
    pub inflate_cache_hit_rate: Option<f64>,
    pub mip_reads_per_s: Option<f64>,
    pub mip_read_mib_per_s: Option<f64>,
    pub mip_wait_ms_per_s: Option<f64>,
    pub pipelines_making: Option<u64>,
    pub pipelines_pending: Option<u64>,
    pub pipelines_made_per_s: Option<f64>,
    pub shader_translations_per_s: Option<f64>,
}

impl StreamingView {
    pub fn from(prev: Option<&StatusRecord>, cur: &StatusRecord, freq: u64) -> StreamingView {
        let secs = seconds(prev, cur, freq);
        let per_s = |i: usize| match (delta(prev, cur, i), secs) {
            (Some(d), Some(s)) => Some(d as f64 / s),
            _ => None,
        };
        let avg_ms = |ns: usize, n: usize| ratio(delta(prev, cur, ns), delta(prev, cur, n)).map(|v| v / 1e6);
        let max_ms = |i: usize| prev.and(cur.get(i)).map(|v| v as f64 / 1e6);
        let requests = [f::DS_PLAIN, f::DS_DECODED, f::DS_STORED, f::DS_FAILED]
            .iter()
            .map(|&i| per_s(i))
            .try_fold(0.0, |acc, v| v.map(|v| acc + v));
        let delivered = [f::DS_BYTES_PLAIN, f::DS_BYTES_DECODED, f::DS_BYTES_STORED]
            .iter()
            .map(|&i| per_s(i))
            .try_fold(0.0, |acc, v| v.map(|v| acc + v));
        let sh = delta(prev, cur, f::STORE_HITS_TOTAL);
        let sm = delta(prev, cur, f::STORE_MISSES_TOTAL);
        StreamingView {
            interval_s: secs,
            requests_per_s: requests,
            plain_per_s: per_s(f::DS_PLAIN),
            decoded_per_s: per_s(f::DS_DECODED),
            from_store_per_s: per_s(f::DS_STORED),
            failed_per_s: per_s(f::DS_FAILED),
            delivered_mib_per_s: delivered.map(|b| b / 1_048_576.0),
            disk_read_mib_per_s: per_s(f::DS_READ_BYTES).map(|b| b / 1_048_576.0),
            reads_per_s: per_s(f::DS_READS),
            read_latency_avg_ms: avg_ms(f::DS_READ_NS, f::DS_READS),
            read_latency_max_ms: max_ms(f::DS_READ_NS_MAX),
            queue_wait_avg_ms: avg_ms(f::DS_QUEUE_NS, f::DS_QUEUED),
            queue_wait_max_ms: max_ms(f::DS_QUEUE_NS_MAX),
            request_latency_avg_ms: avg_ms(f::DS_STATUS_NS, f::DS_STATUSES),
            request_latency_max_ms: max_ms(f::DS_STATUS_NS_MAX),
            slow_requests_per_s: per_s(f::DS_SLOW),
            queue_depth_max: prev.and(cur.get(f::DS_DEPTH_MAX)),
            staging_refusals_per_s: per_s(f::DS_STAGING_REFUSED),
            inflate_ms_per_s: per_s(f::DS_INFLATE_NS).map(|v| v / 1e6),
            unpack_ms_per_s: per_s(f::DS_UNPACK_NS).map(|v| v / 1e6),
            store_hit_rate: ratio(sh, sh.zip(sm).map(|(h, m)| h + m)),
            inflate_cache_hit_rate: ratio(
                delta(prev, cur, f::INFLATE_CACHE_HITS_TOTAL),
                delta(prev, cur, f::INFLATE_CACHE_LOOKUPS_TOTAL),
            ),
            mip_reads_per_s: per_s(f::MIP_READS),
            mip_read_mib_per_s: per_s(f::MIP_READ_BYTES).map(|b| b / 1_048_576.0),
            mip_wait_ms_per_s: per_s(f::MIP_WAIT_US).map(|v| v / 1e3),
            pipelines_making: cur.get(f::PIPELINES_MAKING),
            pipelines_pending: cur.get(f::PIPELINES_PENDING),
            pipelines_made_per_s: per_s(f::PIPELINES_FINISHED_TOTAL),
            shader_translations_per_s: per_s(f::SHADER_TRANSLATIONS_TOTAL),
        }
    }
}

/// Per-present figures over a set of frame records.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct FrameSummary {
    pub frames: usize,
    pub interval_avg_ms: Option<f64>,
    pub interval_p99_ms: Option<f64>,
    pub interval_max_ms: Option<f64>,
    pub prep_avg_ms: Option<f64>,
    pub gpu_wait_avg_ms: Option<f64>,
    /// Frames that waited for a pipeline, for residency, or for the deferred lists.
    pub pso_wait_frames: usize,
    pub pso_wait_ms: f64,
    pub residency_wait_frames: usize,
    pub residency_wait_ms: f64,
    pub thin_wait_ms: f64,
    pub frame_generation: bool,
}

impl FrameSummary {
    pub fn from(frames: &[FrameRecord]) -> FrameSummary {
        if frames.is_empty() {
            return FrameSummary::default();
        }
        let n = frames.len() as f64;
        let mut iv: Vec<u32> = frames.iter().map(|r| r.interval_us).collect();
        iv.sort_unstable();
        let p99 = iv[((iv.len() - 1) as f64 * 0.99).round() as usize];
        let sum = |g: fn(&FrameRecord) -> u32| frames.iter().map(|r| f64::from(g(r))).sum::<f64>();
        FrameSummary {
            frames: frames.len(),
            interval_avg_ms: Some(sum(|r| r.interval_us) / n / 1e3),
            interval_p99_ms: Some(f64::from(p99) / 1e3),
            interval_max_ms: iv.last().map(|&v| f64::from(v) / 1e3),
            prep_avg_ms: Some(sum(|r| r.prep_us) / n / 1e3),
            gpu_wait_avg_ms: Some(sum(|r| r.gpu_wait_us) / n / 1e3),
            pso_wait_frames: frames.iter().filter(|r| r.pso_wait_us > 0).count(),
            pso_wait_ms: sum(|r| r.pso_wait_us) / 1e3,
            residency_wait_frames: frames.iter().filter(|r| r.residency_us > 0).count(),
            residency_wait_ms: sum(|r| r.residency_us) / 1e3,
            thin_wait_ms: sum(|r| r.thin_wait_us) / 1e3,
            frame_generation: frames.iter().any(|r| r.dlssfg_us > 0),
        }
    }
}

/// The channel's own cost, as it reports it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Overhead {
    /// Average time of a frame record write, from the writer's 1-in-256 timed writes.
    pub frame_write_ns: Option<f64>,
    pub frame_write_samples: Option<u64>,
    /// Time to compose the newest status record, on the sampler thread.
    pub status_compose_us: Option<f64>,
    pub frames_skipped: Option<u64>,
}

impl Overhead {
    pub fn from(cur: &StatusRecord, freq: u64) -> Overhead {
        let ticks_to_ns = |t: u64| t as f64 * 1e9 / freq.max(1) as f64;
        let samples = cur.get(f::FRAME_WRITE_SAMPLES_TOTAL);
        Overhead {
            frame_write_ns: samples
                .filter(|&s| s > 0)
                .zip(cur.get(f::FRAME_WRITE_TICKS_TOTAL))
                .map(|(s, t)| ticks_to_ns(t) / s as f64),
            frame_write_samples: samples,
            status_compose_us: cur.get(f::STATUS_COMPOSE_TICKS).map(|t| ticks_to_ns(t) / 1e3),
            frames_skipped: cur.get(f::FRAMES_SKIPPED_TOTAL),
        }
    }
}

/// One live update for the app.
#[derive(Debug, Clone, Serialize)]
pub struct Update {
    /// Seconds since the run (or attach) began, by RAGEFLOW's clock.
    pub t_s: f64,
    pub pid: u32,
    pub uptime_s: Option<f64>,
    pub fps: Option<f64>,
    pub memory: MemoryView,
    pub streaming: StreamingView,
    pub frames: FrameSummary,
    pub overhead: Overhead,
    pub health: Health,
    pub lost_frames: u64,
    pub lost_statuses: u64,
}

/// Follows records and turns them into [`Update`]s, one per new status record.
pub struct Follower {
    prev: Option<StatusRecord>,
    frames: Vec<FrameRecord>,
}

impl Default for Follower {
    fn default() -> Self {
        Follower::new()
    }
}

impl Follower {
    pub fn new() -> Follower {
        Follower {
            prev: None,
            frames: Vec::new(),
        }
    }

    pub fn push<B: Bytes>(&mut self, r: &Reader<B>, p: &Poll, t_s: f64, health: Health) -> Vec<Update> {
        self.frames.extend_from_slice(&p.frames);
        let freq = r.header.qpc_frequency;
        let mut out = Vec::new();
        for s in &p.statuses {
            // Frames up to this status record belong to its interval.
            let qpc = s.raw(f::QPC);
            let split = self.frames.partition_point(|fr| fr.qpc <= qpc);
            let mine: Vec<FrameRecord> = self.frames.drain(..split).collect();
            out.push(Update {
                t_s,
                pid: r.header.pid,
                uptime_s: s.get(f::UPTIME_MS).map(|v| v as f64 / 1e3),
                fps: s.get(f::FPS_MILLI).map(|v| v as f64 / 1e3),
                memory: MemoryView::from(self.prev.as_ref(), s, freq),
                streaming: StreamingView::from(self.prev.as_ref(), s, freq),
                frames: FrameSummary::from(&mine),
                overhead: Overhead::from(s, freq),
                health,
                lost_frames: r.lost_frames,
                lost_statuses: r.lost_statuses,
            });
            self.prev = Some(s.clone());
        }
        // Keep memory bounded if status records stop while frames go on.
        if self.frames.len() > 65_536 {
            let cut = self.frames.len() - 65_536;
            self.frames.drain(..cut);
        }
        out
    }
}

// ------------------------------------------------------------------ files

pub const FRAMES_CSV: &str = "telemetry-frames.csv";
pub const STATUS_CSV: &str = "telemetry-status.csv";
pub const SUMMARY_JSON: &str = "telemetry.json";

const FRAME_HEADER: &str = "n,qpc,interval_us,prep_us,pre_prep_us,gpu_wait_us,present_us,pso_wait_us,residency_us,thin_wait_us,frame_wait_us,heapfeed_us,dlssfg_us,draws";

pub fn frame_row(r: &FrameRecord) -> String {
    format!(
        "{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
        r.n,
        r.qpc,
        r.interval_us,
        r.prep_us,
        r.pre_prep_us,
        r.gpu_wait_us,
        r.present_us,
        r.pso_wait_us,
        r.residency_us,
        r.thin_wait_us,
        r.frame_wait_us,
        r.heapfeed_us,
        r.dlssfg_us,
        r.draws
    )
}

pub fn status_header() -> String {
    let mut s = String::from("n");
    for (_, name) in status_names() {
        s.push(',');
        s.push_str(&name);
    }
    s
}

/// A status row; unavailable fields are empty cells.
pub fn status_row(r: &StatusRecord) -> String {
    let mut s = r.n.to_string();
    for (i, _) in status_names() {
        s.push(',');
        if let Some(v) = r.get(i) {
            let _ = write!(s, "{v}");
        }
    }
    s
}

/// Reads `telemetry-status.csv` back into records (for finished runs).
pub fn read_status_csv(path: &Path) -> Result<Vec<StatusRecord>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut lines = text.lines();
    let head: Vec<&str> = lines.next().context("empty telemetry file")?.split(',').collect();
    let names = status_names();
    let index: Vec<Option<usize>> = head
        .iter()
        .map(|h| names.iter().find(|(_, n)| n == h).map(|(i, _)| *i))
        .collect();
    let mut out = Vec::new();
    for line in lines.filter(|l| !l.trim().is_empty()) {
        let cells: Vec<&str> = line.split(',').collect();
        let mut fields = vec![UNAVAILABLE; f::FIELDS];
        fields[0] = 0;
        let n = cells.first().and_then(|c| c.parse().ok()).unwrap_or(0);
        for (c, i) in cells.iter().zip(&index).skip(1) {
            if let (Some(i), Ok(v)) = (i, c.parse::<u64>()) {
                fields[*i] = v;
            }
        }
        out.push(StatusRecord { n, fields });
    }
    Ok(out)
}

/// Reads `telemetry-frames.csv` back.
pub fn read_frames_csv(path: &Path) -> Result<Vec<FrameRecord>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut out = Vec::new();
    for line in text.lines().skip(1).filter(|l| !l.trim().is_empty()) {
        let v: Vec<u64> = line.split(',').map(|c| c.parse().unwrap_or(0)).collect();
        if v.len() < 14 {
            continue;
        }
        let u = |i: usize| v[i].min(u64::from(u32::MAX)) as u32;
        out.push(FrameRecord {
            n: v[0],
            qpc: v[1],
            interval_us: u(2),
            prep_us: u(3),
            pre_prep_us: u(4),
            gpu_wait_us: u(5),
            present_us: u(6),
            pso_wait_us: u(7),
            residency_us: u(8),
            thin_wait_us: u(9),
            frame_wait_us: u(10),
            heapfeed_us: u(11),
            dlssfg_us: u(12),
            draws: u(13),
        });
    }
    Ok(out)
}

/// The views of a finished run, one per status record (for the app's run view).
pub fn run_views(dir: &Path) -> Result<Vec<Update>> {
    let status = read_status_csv(&dir.join(STATUS_CSV))?;
    let frames = read_frames_csv(&dir.join(FRAMES_CSV)).unwrap_or_default();
    let summary: Option<Summary> = std::fs::read(dir.join(SUMMARY_JSON))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| serde_json::from_value(v).ok());
    let freq = summary.as_ref().and_then(|s| s.qpc_frequency).unwrap_or(10_000_000);
    let pid = summary.as_ref().and_then(|s| s.pid).unwrap_or(0);
    let first_qpc = status.first().map_or(0, |s| s.raw(f::QPC));
    let mut out = Vec::new();
    let mut prev: Option<&StatusRecord> = None;
    let mut fi = 0;
    for s in &status {
        let qpc = s.raw(f::QPC);
        let start = fi;
        while fi < frames.len() && frames[fi].qpc <= qpc {
            fi += 1;
        }
        out.push(Update {
            t_s: qpc.saturating_sub(first_qpc) as f64 / freq as f64,
            pid,
            uptime_s: s.get(f::UPTIME_MS).map(|v| v as f64 / 1e3),
            fps: s.get(f::FPS_MILLI).map(|v| v as f64 / 1e3),
            memory: MemoryView::from(prev, s, freq),
            streaming: StreamingView::from(prev, s, freq),
            frames: FrameSummary::from(&frames[start..fi]),
            overhead: Overhead::from(s, freq),
            health: Health {
                state: ChannelState::Unknown,
                heartbeat_age_s: None,
                stale: false,
            },
            lost_frames: 0,
            lost_statuses: 0,
        });
        prev = Some(s);
    }
    Ok(out)
}

/// What a run's telemetry came to (`telemetry.json`).
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize)]
pub struct Summary {
    pub requested: bool,
    pub attached: bool,
    pub attached_after_s: Option<f64>,
    pub pid: Option<u32>,
    pub format_version: Option<u32>,
    pub runtime_version: Option<String>,
    pub fork_version: Option<String>,
    pub build_id: Option<String>,
    pub qpc_frequency: Option<u64>,
    pub frame_every: Option<u32>,
    pub period_ms: Option<u32>,
    pub frames: u64,
    pub statuses: u64,
    pub lost_frames: u64,
    pub lost_statuses: u64,
    pub frame_write_ns: Option<f64>,
    pub status_compose_us: Option<f64>,
    pub reader_poll_us_avg: Option<f64>,
    pub closed_cleanly: Option<bool>,
    pub error: Option<String>,
}

/// Follows one process's channel on a thread while a run goes on.
pub struct Collector {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<Summary>>,
}

impl Collector {
    /// Starts following `pid`. Records go to `dir`; each update also to `live`.
    pub fn start(pid: u32, dir: PathBuf, t0: Instant, live: Option<Sender<Update>>) -> Collector {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = std::thread::Builder::new()
            .name("rageflow-telemetry".into())
            .spawn(move || collect(pid, &dir, t0, live, &flag))
            .ok();
        Collector { stop, handle }
    }

    /// Stops after one last read and writes `telemetry.json`.
    pub fn finish(mut self) -> Summary {
        self.stop.store(true, Ordering::SeqCst);
        self.handle
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_else(|| Summary {
                requested: true,
                error: Some("the telemetry reader stopped".into()),
                ..Summary::default()
            })
    }
}

fn collect(pid: u32, dir: &Path, t0: Instant, live: Option<Sender<Update>>, stop: &AtomicBool) -> Summary {
    let mut s = Summary {
        requested: true,
        pid: Some(pid),
        ..Summary::default()
    };
    let mut reader: Option<LiveReader> = None;
    let mut last_error: Option<String> = None;
    // The runtime creates the section before the title starts; wait for it.
    while reader.is_none() {
        match open(pid) {
            Ok(r) => {
                s.attached = true;
                s.attached_after_s = Some(t0.elapsed().as_secs_f64());
                reader = Some(r);
            }
            Err(OpenError::NotFound) => last_error = Some(OpenError::NotFound.to_string()),
            Err(e @ (OpenError::Unsupported { .. } | OpenError::Format(_))) => {
                s.error = Some(e.to_string());
                return write_summary(dir, s);
            }
            Err(e) => last_error = Some(e.to_string()),
        }
        if reader.is_none() {
            if stop.load(Ordering::SeqCst) {
                s.error = last_error.or(Some("no telemetry channel appeared".into()));
                return write_summary(dir, s);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    let Some(mut r) = reader else {
        return write_summary(dir, s);
    };
    let h = r.header.clone();
    s.format_version = Some(h.version);
    s.runtime_version = Some(h.runtime_version.clone());
    s.fork_version = Some(h.fork_version.clone());
    s.build_id = Some(h.build_id.clone());
    s.qpc_frequency = Some(h.qpc_frequency);
    s.frame_every = Some(h.frame_every);
    s.period_ms = Some(h.period_ms);
    let open_csv = |name: &str, head: &str| -> Option<std::io::BufWriter<std::fs::File>> {
        let mut w = std::io::BufWriter::new(std::fs::File::create(dir.join(name)).ok()?);
        writeln!(w, "{head}").ok()?;
        Some(w)
    };
    let mut frames_csv = open_csv(FRAMES_CSV, FRAME_HEADER);
    let mut status_csv = open_csv(STATUS_CSV, &status_header());
    let mut follower = Follower::new();
    let mut last: Option<StatusRecord> = None;
    let (mut polls, mut poll_us) = (0u64, 0f64);
    loop {
        let finishing = stop.load(Ordering::SeqCst);
        let t = Instant::now();
        let p = r.poll(100_000);
        poll_us += t.elapsed().as_secs_f64() * 1e6;
        polls += 1;
        s.frames += p.frames.len() as u64;
        s.statuses += p.statuses.len() as u64;
        if let Some(w) = frames_csv.as_mut() {
            for fr in &p.frames {
                let _ = writeln!(w, "{}", frame_row(fr));
            }
        }
        if let Some(w) = status_csv.as_mut() {
            for st in &p.statuses {
                let _ = writeln!(w, "{}", status_row(st));
            }
        }
        if let Some(st) = p.statuses.last() {
            last = Some(st.clone());
        }
        let health = r.health(now_qpc());
        for u in follower.push(&r, &p, t0.elapsed().as_secs_f64(), health) {
            if let Some(tx) = &live {
                let _ = tx.send(u);
            }
        }
        if finishing {
            break;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    for w in [frames_csv.as_mut(), status_csv.as_mut()].into_iter().flatten() {
        let _ = w.flush();
    }
    s.lost_frames = r.lost_frames;
    s.lost_statuses = r.lost_statuses;
    if let Some(st) = &last {
        let o = Overhead::from(st, h.qpc_frequency);
        s.frame_write_ns = o.frame_write_ns;
        s.status_compose_us = o.status_compose_us;
    }
    s.reader_poll_us_avg = (polls > 0).then(|| poll_us / polls as f64);
    s.closed_cleanly = Some(r.health(None).state == ChannelState::Closed);
    write_summary(dir, s)
}

fn write_summary(dir: &Path, s: Summary) -> Summary {
    if let Ok(text) = serde_json::to_string_pretty(&s) {
        let _ = std::fs::write(dir.join(SUMMARY_JSON), text + "\n");
    }
    s
}

#[cfg(test)]
mod tests;
