use super::*;

const FREQ: u64 = 10_000_000;

/// A writer for tests, written from TELEMETRY.md (not VODKA-RAGEFLOW's code), with small
/// rings so wrap-around is cheap to reach.
struct Synth {
    img: Image,
    frame_cap: usize,
    status_cap: usize,
    frame_off: usize,
    status_off: usize,
    frames: u64,
    statuses: u64,
}

impl Synth {
    fn new(frame_cap: usize, status_cap: usize) -> Synth {
        let frame_off = 512;
        let status_off = frame_off + 64 * frame_cap;
        let total = status_off + 1024 * status_cap;
        let mut s = Synth {
            img: Image(vec![0; total]),
            frame_cap,
            status_cap,
            frame_off,
            status_off,
            frames: 0,
            statuses: 0,
        };
        let w32 = |img: &mut Image, at: usize, v: u32| img.0[at..at + 4].copy_from_slice(&v.to_le_bytes());
        w32(&mut s.img, hdr::VERSION, 1);
        w32(&mut s.img, hdr::HEADER_BYTES, 512);
        w32(&mut s.img, hdr::FRAME_RECORD_BYTES, 64);
        w32(&mut s.img, hdr::FRAME_CAPACITY, frame_cap as u32);
        w32(&mut s.img, hdr::STATUS_RECORD_BYTES, 1024);
        w32(&mut s.img, hdr::STATUS_CAPACITY, status_cap as u32);
        s.img.set_u64(hdr::FRAME_OFFSET, frame_off as u64);
        s.img.set_u64(hdr::STATUS_OFFSET, status_off as u64);
        s.img.set_u64(hdr::TOTAL_BYTES, total as u64);
        w32(&mut s.img, hdr::PID, 99);
        s.img.set_u64(hdr::QPC_FREQUENCY, FREQ);
        w32(&mut s.img, hdr::STATE, 1);
        w32(&mut s.img, hdr::FRAME_EVERY, 1);
        w32(&mut s.img, hdr::PERIOD_MS, 1000);
        s.img.0[hdr::RUNTIME_VERSION..hdr::RUNTIME_VERSION + 5].copy_from_slice(b"0.8.1");
        s.img.0[hdr::MAGIC..hdr::MAGIC + 8].copy_from_slice(&MAGIC);
        s
    }

    fn frame(&mut self, r: &FrameRecord) {
        let n = self.frames;
        let at = self.frame_off + (n as usize % self.frame_cap) * 64;
        self.img.set_u64(at, n * 2 + 1);
        self.img.set_u64(at + 8, r.qpc);
        for (off, v) in [
            (16, r.interval_us),
            (20, r.prep_us),
            (24, r.pre_prep_us),
            (28, r.gpu_wait_us),
            (32, r.present_us),
            (36, r.pso_wait_us),
            (40, r.residency_us),
            (44, r.thin_wait_us),
            (48, r.frame_wait_us),
            (52, r.heapfeed_us),
            (56, r.dlssfg_us),
            (60, r.draws),
        ] {
            self.img.0[at + off..at + off + 4].copy_from_slice(&v.to_le_bytes());
        }
        self.img.set_u64(at, (n + 1) * 2);
        self.frames += 1;
        self.img.set_u64(hdr::FRAME_SEQ, self.frames);
    }

    fn status(&mut self, fields: &[u64]) {
        let n = self.statuses;
        let at = self.status_off + (n as usize % self.status_cap) * 1024;
        self.img.set_u64(at, n * 2 + 1);
        for (i, v) in fields.iter().enumerate().skip(1) {
            self.img.set_u64(at + i * 8, *v);
        }
        self.img.set_u64(at, (n + 1) * 2);
        self.statuses += 1;
        self.img.set_u64(hdr::STATUS_SEQ, self.statuses);
        self.img.set_u64(hdr::HEARTBEAT_QPC, fields[f::QPC]);
    }
}

fn frame(i: u32, qpc: u64) -> FrameRecord {
    FrameRecord {
        n: 0,
        qpc,
        interval_us: 16_000 + i,
        prep_us: 3000 + i,
        pre_prep_us: 10,
        gpu_wait_us: 9000,
        present_us: 200,
        pso_wait_us: i % 7,
        residency_us: i % 11,
        thin_wait_us: 5,
        frame_wait_us: 1,
        heapfeed_us: 2,
        dlssfg_us: 0,
        draws: 5000 + i,
    }
}

fn blank() -> Vec<u64> {
    let mut v = vec![0u64; f::FIELDS];
    v[f::GPU_BUSY_PERCENT] = UNAVAILABLE;
    v
}

fn fixture() -> Image {
    let text =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/telemetry-v1.txt")).unwrap();
    let mut img = Image::from_fixture(&text, 2_097_664).unwrap();
    // The fixture zeroes clock-dependent words; give it a frequency to parse.
    img.set_u64(hdr::QPC_FREQUENCY, FREQ);
    img
}

#[test]
fn reads_the_writers_fixture() {
    let mut r = Reader::new(fixture()).unwrap();
    let h = &r.header;
    assert_eq!((h.version, h.pid), (1, 4242));
    assert_eq!(
        (h.frame_capacity, h.status_capacity, h.status_record_bytes),
        (16_384, 1024, 1024)
    );
    assert_eq!(h.runtime_version, "0.8.1");
    assert_eq!(h.fork_version, "0.1.0");
    assert_eq!(h.build_id, "abc123def456-20261221000000");
    assert_eq!(h.upstream, "skuza-oss/vodka v0.8.1 da4549a");
    let p = r.poll(1000);
    assert_eq!(p.frames.len(), 5);
    for (i, fr) in p.frames.iter().enumerate() {
        let i = i as u32;
        assert_eq!(fr.interval_us, 16_000 + i);
        assert_eq!(fr.prep_us, 3000 + i);
        assert_eq!(fr.draws, 5000 + i);
        assert_eq!(fr.qpc, 1000 + u64::from(i));
        assert_eq!((fr.residency_us, fr.pso_wait_us), (i % 11, i % 7));
    }
    assert_eq!(p.statuses.len(), 1);
    let s = &p.statuses[0];
    assert_eq!(s.get(f::PRESENTS_TOTAL), Some(5));
    assert_eq!(s.get(f::FRAME_RECORDS_TOTAL), Some(5));
    assert_eq!(s.get(f::VRAM_USED), Some(f::VRAM_USED as u64 * 1000));
    assert_eq!(s.get(f::DS_READ_BYTES), Some(f::DS_READ_BYTES as u64 * 1000));
    assert_eq!(s.get(f::GPU_BUSY_PERCENT), None, "u64::MAX reads as unavailable");
    assert_eq!(r.health(None).state, ChannelState::Running);
}

#[test]
fn wraps_and_counts_lost_records() {
    let mut w = Synth::new(8, 4);
    for i in 0..5 {
        w.frame(&frame(i, 100 + u64::from(i)));
    }
    let mut r = Reader::new(w.img.clone()).unwrap();
    assert_eq!(r.poll(100).frames.len(), 5);
    // Thirteen more: the ring holds 8, so 5 are lost before the next poll.
    for i in 5..18 {
        w.frame(&frame(i, 100 + u64::from(i)));
    }
    r = Reader {
        bytes: w.img.clone(),
        next_frame: 5,
        ..r
    };
    let p = r.poll(100);
    assert_eq!(p.lost_frames, 5);
    assert_eq!(
        p.frames.iter().map(|f| f.n).collect::<Vec<_>>(),
        (10..18).collect::<Vec<_>>()
    );
    assert_eq!(p.frames[0].interval_us, 16_010);
    assert_eq!(r.lost_frames, 5);
}

#[test]
fn a_record_being_written_is_not_read() {
    let mut w = Synth::new(8, 4);
    w.frame(&frame(0, 1));
    w.frame(&frame(1, 2));
    // Record 1's sequence word is odd: the writer is in it.
    let at = w.frame_off + 64;
    w.img.set_u64(at, 3);
    let mut r = Reader::new(w.img).unwrap();
    let p = r.poll(100);
    assert_eq!(p.frames.len(), 1);
    assert_eq!(p.lost_frames, 1);
}

#[test]
fn refuses_what_it_cannot_read() {
    assert_eq!(
        Header::parse(&Image(vec![0; 4096])).unwrap_err(),
        FormatError::NotPublished
    );
    let mut w = Synth::new(8, 4);
    w.img.0[0] = b'X';
    assert_eq!(Header::parse(&w.img).unwrap_err(), FormatError::BadMagic);
    let mut w = Synth::new(8, 4);
    w.img.0[hdr::VERSION] = 2;
    assert_eq!(
        Header::parse(&w.img).unwrap_err(),
        FormatError::UnsupportedVersion { version: 2 }
    );
    let mut w = Synth::new(8, 4);
    w.img.set_u64(hdr::STATUS_OFFSET, 1 << 40);
    assert!(matches!(
        Header::parse(&w.img).unwrap_err(),
        FormatError::BadLayout { .. }
    ));
    let mut w = Synth::new(8, 4);
    w.img.0.truncate(1000);
    assert!(matches!(
        Header::parse(&w.img).unwrap_err(),
        FormatError::BadLayout { .. }
    ));
    let mut w = Synth::new(8, 4);
    w.img.0[hdr::FRAME_RECORD_BYTES] = 32;
    assert!(matches!(
        Header::parse(&w.img).unwrap_err(),
        FormatError::BadLayout { .. }
    ));
}

fn two_records() -> (StatusRecord, StatusRecord) {
    let mut a = blank();
    a[f::QPC] = 1_000 * FREQ;
    a[f::SYSTEM_RAM_TOTAL] = 32 << 30;
    a[f::SYSTEM_RAM_AVAILABLE] = 20 << 30;
    a[f::VRAM_BUDGET] = 11 << 30;
    a[f::VRAM_USED] = 9 << 30;
    a[f::VRAM_TARGET] = 10 << 30;
    a[f::MIP_KEPT_HITS] = 100;
    a[f::MIP_KEPT_MISSES] = 100;
    a[f::MIP_EVICTED] = 10;
    a[f::MIP_EVICTED_BYTES] = 0;
    a[f::DS_READS] = 1000;
    a[f::DS_READ_NS] = 1_000_000_000;
    a[f::DS_READ_BYTES] = 0;
    a[f::DS_PLAIN] = 10;
    a[f::DS_DECODED] = 10;
    a[f::DS_STORED] = 0;
    a[f::DS_FAILED] = 0;
    a[f::STORE_HITS_TOTAL] = 5;
    a[f::STORE_MISSES_TOTAL] = 5;
    a[f::INFLATE_CACHE_LOOKUPS_TOTAL] = 0;
    a[f::INFLATE_CACHE_HITS_TOTAL] = 0;
    a[f::POOL_CARD] = 1 << 30;
    a[f::POOL_PC] = 1 << 20;
    let mut b = a.clone();
    b[f::QPC] = 1_002 * FREQ; // two seconds later
    b[f::MIP_KEPT_HITS] = 190; // +90
    b[f::MIP_KEPT_MISSES] = 110; // +10
    b[f::MIP_EVICTED] = 30; // +20
    b[f::MIP_EVICTED_BYTES] = 64 << 20;
    b[f::DS_READS] = 1200; // +200
    b[f::DS_READ_NS] = 1_000_000_000 + 400_000_000; // +0.4 s over 200 reads
    b[f::DS_READ_NS_MAX] = 9_000_000;
    b[f::DS_READ_BYTES] = 200 << 20;
    b[f::DS_PLAIN] = 30; // +20
    b[f::DS_DECODED] = 50; // +40
    b[f::STORE_HITS_TOTAL] = 35; // +30
    b[f::STORE_MISSES_TOTAL] = 15; // +10
    b[f::INFLATE_CACHE_LOOKUPS_TOTAL] = 100;
    b[f::INFLATE_CACHE_HITS_TOTAL] = 25;
    b[f::DS_SLOW] = 4;
    b[f::DS_DEPTH_MAX] = 33;
    b[f::PIPELINES_MAKING] = 2;
    (StatusRecord { n: 0, fields: a }, StatusRecord { n: 1, fields: b })
}

#[test]
fn memory_view_from_two_records() {
    let (a, b) = two_records();
    let m = MemoryView::from(Some(&a), &b, FREQ);
    assert_eq!(m.system_ram_used_mib, Some(12.0 * 1024.0));
    assert_eq!(m.vram_used_mib, Some(9.0 * 1024.0));
    assert!((m.vram_budget_used_pct.unwrap() - 9.0 / 11.0 * 100.0).abs() < 1e-9);
    assert_eq!(m.over_target, Some(false));
    assert_eq!(m.kept_mips_hit_rate, Some(0.9));
    assert_eq!(m.evictions_per_s, Some(10.0));
    assert_eq!(m.evicted_mib_per_s, Some(32.0));
    assert_eq!(m.store_hit_rate, Some(0.75));
    assert_eq!(m.inflate_cache_hit_rate, Some(0.25));
    assert_eq!(
        m.pools[0],
        PoolBytes {
            pool: "streamed",
            card_mib: 1024.0,
            pc_mib: 1.0
        }
    );
    // Fields the runtime did not report stay unavailable, never zero.
    assert_eq!(
        MemoryView::from(
            None,
            &StatusRecord {
                n: 0,
                fields: vec![UNAVAILABLE; f::FIELDS]
            },
            FREQ
        ),
        MemoryView::default()
    );
    // A first record has no rates.
    assert_eq!(MemoryView::from(None, &b, FREQ).evictions_per_s, None);
}

#[test]
fn streaming_view_from_two_records() {
    let (a, b) = two_records();
    let s = StreamingView::from(Some(&a), &b, FREQ);
    assert_eq!(s.interval_s, Some(2.0));
    assert_eq!(s.requests_per_s, Some(30.0));
    assert_eq!(s.disk_read_mib_per_s, Some(100.0));
    assert_eq!(s.reads_per_s, Some(100.0));
    assert_eq!(s.read_latency_avg_ms, Some(2.0));
    assert_eq!(s.read_latency_max_ms, Some(9.0));
    assert_eq!(s.slow_requests_per_s, Some(2.0));
    assert_eq!(s.queue_depth_max, Some(33));
    assert_eq!(s.store_hit_rate, Some(0.75));
    assert_eq!(s.pipelines_making, Some(2));
}

#[test]
fn follower_gives_each_status_its_frames() {
    let mut w = Synth::new(64, 8);
    for i in 0..10 {
        w.frame(&frame(i, 100 + u64::from(i)));
    }
    let mut st = blank();
    st[f::QPC] = 104;
    st[f::FPS_MILLI] = 33_500;
    w.status(&st);
    st[f::QPC] = 200;
    w.status(&st);
    let mut r = Reader::new(w.img).unwrap();
    let p = r.poll(100);
    let ups = Follower::new().push(&r, &p, 1.0, r.health(None));
    assert_eq!(ups.len(), 2);
    assert_eq!(ups[0].frames.frames, 5, "frames up to qpc 104");
    assert_eq!(ups[1].frames.frames, 5);
    assert_eq!(ups[0].fps, Some(33.5));
    assert_eq!(ups[1].frames.interval_max_ms, Some(16.009));
}

#[test]
fn frame_summary_counts_stalls() {
    let frames: Vec<FrameRecord> = (0..100).map(|i| frame(i, u64::from(i))).collect();
    let s = FrameSummary::from(&frames);
    assert_eq!(s.frames, 100);
    assert_eq!(s.residency_wait_frames, 100 - 10, "i % 11 == 0 for 10 of 100");
    assert_eq!(s.pso_wait_frames, 100 - 15);
    assert!(!s.frame_generation);
    assert_eq!(s.interval_max_ms, Some(16.099));
}

#[test]
fn csv_round_trip() {
    let (a, b) = two_records();
    let dir = std::env::temp_dir().join(format!("rf-telemetry-csv-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let text = format!("{}\n{}\n{}\n", status_header(), status_row(&a), status_row(&b));
    std::fs::write(dir.join(STATUS_CSV), text).unwrap();
    let back = read_status_csv(&dir.join(STATUS_CSV)).unwrap();
    assert_eq!(back.len(), 2);
    for (i, _) in status_names() {
        assert_eq!(back[1].get(i), b.get(i), "field {i}");
    }
    let frames: Vec<FrameRecord> = (0..3)
        .map(|i| FrameRecord {
            n: u64::from(i),
            ..frame(i, u64::from(i))
        })
        .collect();
    let text = format!(
        "{FRAME_HEADER}\n{}\n",
        frames.iter().map(frame_row).collect::<Vec<_>>().join("\n")
    );
    std::fs::write(dir.join(FRAMES_CSV), text).unwrap();
    assert_eq!(read_frames_csv(&dir.join(FRAMES_CSV)).unwrap(), frames);
    let views = run_views(&dir).unwrap();
    assert_eq!(views.len(), 2);
    assert_eq!(views[1].memory.evictions_per_s, Some(10.0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn status_names_are_unique_and_in_range() {
    let names = status_names();
    let mut seen = std::collections::BTreeSet::new();
    for (i, n) in &names {
        assert!(*i > 0 && *i < f::FIELDS, "{n}");
        assert!(seen.insert(*i), "index {i} twice");
    }
    assert!(!names.iter().any(|(i, _)| *i == f::MIP_UNCOUNTED));
}

#[test]
fn health_turns_stale() {
    let mut w = Synth::new(8, 4);
    let mut st = blank();
    st[f::QPC] = 5 * FREQ;
    w.status(&st);
    let r = Reader::new(w.img).unwrap();
    assert!(!r.health(Some(6 * FREQ)).stale);
    let h = r.health(Some(10 * FREQ));
    assert!(h.stale);
    assert_eq!(h.heartbeat_age_s, Some(5.0));
}

#[test]
fn reading_is_cheap() {
    let mut w = Synth::new(16_384, 64);
    for i in 0..16_384 {
        w.frame(&frame(i % 1000, u64::from(i)));
    }
    let mut r = Reader::new(w.img).unwrap();
    let t = Instant::now();
    let p = r.poll(100_000);
    let us = t.elapsed().as_secs_f64() * 1e6;
    assert_eq!(p.frames.len(), 16_384);
    println!(
        "RAGEFLOW_READER_COST frames=16384 poll_us={us:.0} per_frame_ns={:.1}",
        us * 1e3 / 16_384.0
    );
}

#[cfg(not(windows))]
#[test]
fn off_windows_the_collector_says_why() {
    let dir = std::env::temp_dir().join(format!("rf-telemetry-col-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let c = Collector::start(1, dir.clone(), Instant::now(), None);
    let s = c.finish();
    assert!(s.requested && !s.attached);
    assert!(s.error.unwrap().contains("Windows"));
    assert!(dir.join(SUMMARY_JSON).is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The whole path on Windows: a real named section (made here with the layout the
/// runtime uses), opened by pid, followed by a [`Collector`] while records arrive.
#[cfg(windows)]
#[test]
fn collector_follows_a_live_section() {
    use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_WRITE, MapViewOfFile, PAGE_READWRITE, UnmapViewOfFile,
    };
    use windows::core::HSTRING;
    let pid = 0xFFFF_FE00 | (std::process::id() & 0xFF);
    let w0 = Synth::new(1024, 64);
    let len = w0.img.len();
    // SAFETY: a pagefile section of `len` bytes, written through `base` only by this test.
    let (mapping, view) = unsafe {
        let m = CreateFileMappingW(
            INVALID_HANDLE_VALUE,
            None,
            PAGE_READWRITE,
            0,
            len as u32,
            &HSTRING::from(section_name(pid)),
        )
        .unwrap();
        let v = MapViewOfFile(m, FILE_MAP_WRITE, 0, 0, len);
        assert!(!v.Value.is_null());
        (m, v)
    };
    let base = view.Value as *mut u8;
    let publish = |img: &Image| unsafe { std::ptr::copy_nonoverlapping(img.0.as_ptr(), base, img.0.len()) };
    let dir = std::env::temp_dir().join(format!("rf-telemetry-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut w = w0;
    publish(&w.img);
    let collector = Collector::start(pid, dir.clone(), Instant::now(), Some(tx));
    for k in 0..6u64 {
        for i in 0..60 {
            w.frame(&frame(i, k * 1000 + u64::from(i)));
        }
        let mut st = blank();
        st[f::QPC] = k * 1000 + 999;
        st[f::VRAM_USED] = (8 << 30) + k;
        st[f::DS_READS] = 10 * k;
        w.status(&st);
        publish(&w.img);
        std::thread::sleep(Duration::from_millis(300));
    }
    let s = collector.finish();
    assert!(s.attached, "{s:?}");
    assert_eq!(s.frames, 360);
    assert_eq!(s.statuses, 6);
    assert_eq!(s.lost_frames + s.lost_statuses, 0);
    let ups: Vec<Update> = rx.try_iter().collect();
    assert_eq!(ups.len(), 6);
    assert_eq!(
        ups[5].memory.vram_used_mib,
        Some((8u64 << 30) as f64 / 1_048_576.0 + 5.0 / 1_048_576.0)
    );
    assert_eq!(read_frames_csv(&dir.join(FRAMES_CSV)).unwrap().len(), 360);
    assert_eq!(read_status_csv(&dir.join(STATUS_CSV)).unwrap().len(), 6);
    assert!(dir.join(SUMMARY_JSON).is_file());
    // The process list finds no vodka.exe here, and a pid with no section is NotFound.
    assert!(matches!(open(0xFFFF_FD00), Err(OpenError::NotFound)));
    let _ = vodka_processes();
    // SAFETY: ours.
    unsafe {
        let _ = UnmapViewOfFile(view);
        let _ = CloseHandle(mapping);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
