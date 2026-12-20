//! Frame-time statistics.
//!
//! Conventions, stated once so reports can quote them:
//!
//! - **Average FPS** = frames / total frame time (that is, 1000 / mean frame ms),
//!   not the mean of per-second FPS values.
//! - **Percentiles** use the nearest-rank method on the sorted frame times.
//! - **1% low / 0.1% low FPS** = 1000 / mean of the slowest ⌈n·1%⌉ / ⌈n·0.1%⌉
//!   frame times (VODKA's `docs/development/performance.md` convention). The
//!   0.1% low is reported only with at least [`MIN_FRAMES_FOR_01_LOW`] frames.
//! - **Hitches per minute** count frames at or above 50 ms and 100 ms, divided
//!   by total frame time in minutes.

use serde::{Deserialize, Serialize};

/// Frames needed before a 0.1% low is reported (so its slowest set holds at
/// least two frames).
pub const MIN_FRAMES_FOR_01_LOW: usize = 2000;
/// Frames needed before a 1% low is reported.
pub const MIN_FRAMES_FOR_1_LOW: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrameStats {
    pub frames: usize,
    pub duration_s: f64,
    pub avg_fps: f64,
    pub mean_ms: f64,
    pub stdev_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub p999_ms: f64,
    pub max_ms: f64,
    pub low_1pct_fps: Option<f64>,
    pub low_01pct_fps: Option<f64>,
    pub hitches_per_min_50ms: f64,
    pub hitches_per_min_100ms: f64,
}

/// Nearest-rank percentile of an ascending slice (`q` in 0..=1).
pub fn percentile_sorted(sorted: &[f64], q: f64) -> f64 {
    assert!(!sorted.is_empty());
    let rank = (q * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn low_fps(sorted: &[f64], share: f64) -> f64 {
    let n = ((sorted.len() as f64) * share).ceil().max(1.0) as usize;
    let slowest = &sorted[sorted.len() - n..];
    1000.0 / (slowest.iter().sum::<f64>() / n as f64)
}

/// Statistics over per-frame times in milliseconds. Non-finite and
/// non-positive values are ignored. Returns `None` with no usable frames.
pub fn frame_stats(frame_ms: &[f64]) -> Option<FrameStats> {
    let mut v: Vec<f64> = frame_ms.iter().copied().filter(|x| x.is_finite() && *x > 0.0).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let total_ms: f64 = v.iter().sum();
    let mean = total_ms / n as f64;
    let var = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n as f64;
    let minutes = total_ms / 60_000.0;
    let per_min = |limit: f64| v.iter().filter(|&&x| x >= limit).count() as f64 / minutes;
    Some(FrameStats {
        frames: n,
        duration_s: total_ms / 1000.0,
        avg_fps: 1000.0 / mean,
        mean_ms: mean,
        stdev_ms: var.sqrt(),
        p50_ms: percentile_sorted(&v, 0.50),
        p95_ms: percentile_sorted(&v, 0.95),
        p99_ms: percentile_sorted(&v, 0.99),
        p999_ms: percentile_sorted(&v, 0.999),
        max_ms: v[n - 1],
        low_1pct_fps: (n >= MIN_FRAMES_FOR_1_LOW).then(|| low_fps(&v, 0.01)),
        low_01pct_fps: (n >= MIN_FRAMES_FOR_01_LOW).then(|| low_fps(&v, 0.001)),
        hitches_per_min_50ms: per_min(50.0),
        hitches_per_min_100ms: per_min(100.0),
    })
}

/// Median, spread and sample count of repeated values (e.g. one metric across
/// repeat runs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spread {
    pub n: usize,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    /// (max − min) / median, as a percentage.
    pub range_pct: f64,
}

pub fn spread(values: &[f64]) -> Option<Spread> {
    let mut v: Vec<f64> = values.iter().copied().filter(|x| x.is_finite()).collect();
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let median = if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    };
    let (min, max) = (v[0], v[n - 1]);
    Some(Spread {
        n,
        median,
        min,
        max,
        range_pct: if median != 0.0 {
            (max - min) / median.abs() * 100.0
        } else {
            0.0
        },
    })
}

/// Median of a slice (ignores non-finite values).
pub fn median(values: &[f64]) -> Option<f64> {
    spread(values).map(|s| s.median)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn constant_frames() {
        let s = frame_stats(&vec![20.0; 3000]).unwrap();
        assert!(close(s.avg_fps, 50.0));
        assert!(close(s.p99_ms, 20.0));
        assert!(close(s.low_1pct_fps.unwrap(), 50.0));
        assert!(close(s.low_01pct_fps.unwrap(), 50.0));
        assert!(close(s.stdev_ms, 0.0));
        assert_eq!(s.hitches_per_min_50ms, 0.0);
        assert!(close(s.duration_s, 60.0));
    }

    #[test]
    fn lows_use_mean_of_slowest_share() {
        // 990 frames at 25 ms and 10 at 50 ms: slowest 1% is exactly the ten 50 ms frames.
        let mut v = vec![25.0; 990];
        v.extend(vec![50.0; 10]);
        let s = frame_stats(&v).unwrap();
        assert!(close(s.low_1pct_fps.unwrap(), 20.0));
        assert_eq!(s.low_01pct_fps, None, "too few frames for a 0.1% low");
        // Average uses total time, not mean of FPS.
        assert!(close(s.avg_fps, 1000.0 / ((990.0 * 25.0 + 500.0) / 1000.0)));
        assert!(close(s.p99_ms, 25.0));
        assert!(close(s.p999_ms, 50.0));
        // 10 hitches >= 50 ms over 25.25 s.
        assert!(close(s.hitches_per_min_50ms, 10.0 / (25.25 / 60.0)));
        assert_eq!(s.hitches_per_min_100ms, 0.0);
    }

    #[test]
    fn rounds_slowest_count_up() {
        // 250 frames: 1% = 2.5, rounded up to 3 slowest.
        let mut v = vec![10.0; 247];
        v.extend([40.0, 40.0, 100.0]);
        let s = frame_stats(&v).unwrap();
        assert!(close(s.low_1pct_fps.unwrap(), 1000.0 / 60.0));
    }

    #[test]
    fn ignores_bad_values_and_empty() {
        assert_eq!(frame_stats(&[]), None);
        assert_eq!(frame_stats(&[f64::NAN, -1.0, 0.0]), None);
        let s = frame_stats(&[10.0, f64::INFINITY, 30.0]).unwrap();
        assert_eq!(s.frames, 2);
        assert_eq!(s.low_1pct_fps, None);
    }

    #[test]
    fn nearest_rank() {
        let v: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(percentile_sorted(&v, 0.5), 50.0);
        assert_eq!(percentile_sorted(&v, 0.99), 99.0);
        assert_eq!(percentile_sorted(&v, 1.0), 100.0);
        assert_eq!(percentile_sorted(&v, 0.0), 1.0);
    }

    #[test]
    fn spread_of_repeats() {
        let s = spread(&[30.0, 31.0, 29.0]).unwrap();
        assert_eq!(s.median, 30.0);
        assert!(close(s.range_pct, 2.0 / 30.0 * 100.0));
        assert_eq!(median(&[1.0, 2.0, 3.0, 4.0]), Some(2.5));
        assert_eq!(spread(&[]), None);
    }
}
