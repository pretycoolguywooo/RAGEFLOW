//! Reader for PresentMon CSV captures (Intel, MIT licence, installed by the
//! user). PresentMon records one row per present from ETW, which gives exact
//! per-frame times; VODKA's own log only has 5-second summaries.
//!
//! Both column sets are accepted, matched by header name (case-insensitive):
//!
//! - PresentMon 1.x: `TimeInSeconds`, `msBetweenPresents`, optional `Dropped`.
//! - PresentMon 2.x: `CPUStartTime` (ms), `FrameTime` (ms), optional
//!   `FrameType`, `DisplayedTime`.
//!
//! Rows are kept for one process (by `ProcessID` or `Application`) and its
//! dominant swap chain (the one with the most presents), as VODKA's own VIrage
//! tooling does. A row whose `FrameType` names a frame-generation source is
//! marked `generated`; such frames are never counted as native.

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One present.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Present {
    /// Seconds since the start of the capture.
    pub t_s: f64,
    /// Time since the previous present of the same swap chain, in ms.
    pub frame_ms: f64,
    /// The frame came from frame generation (PresentMon 2.x `FrameType`).
    pub generated: bool,
    /// PresentMon reports that the frame was never displayed.
    pub dropped: bool,
}

/// Which process to keep.
#[derive(Debug, Clone)]
pub enum ProcessFilter {
    Any,
    Pid(u32),
    Name(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capture {
    pub presents: Vec<Present>,
    /// "1.x" or "2.x", from the columns found.
    pub format: String,
    pub swap_chain: Option<String>,
    pub rows_read: u64,
    pub rows_kept: u64,
}

impl Capture {
    pub fn native(&self) -> impl Iterator<Item = &Present> {
        self.presents.iter().filter(|p| !p.generated)
    }

    pub fn has_generated_frames(&self) -> bool {
        self.presents.iter().any(|p| p.generated)
    }

    /// Presents with `from_s <= t_s < to_s` (seconds since the first present).
    pub fn window(&self, from_s: f64, to_s: f64) -> Capture {
        let presents: Vec<Present> = self
            .presents
            .iter()
            .filter(|p| p.t_s >= from_s && p.t_s < to_s)
            .cloned()
            .collect();
        Capture {
            rows_kept: presents.len() as u64,
            presents,
            format: self.format.clone(),
            swap_chain: self.swap_chain.clone(),
            rows_read: self.rows_read,
        }
    }
}

/// Split one CSV record. PresentMon does not quote fields in practice, but
/// handle simple double-quoted fields anyway.
fn split_csv(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn is_generated(frame_type: &str) -> bool {
    let t = frame_type.trim();
    !(t.is_empty() || t.eq_ignore_ascii_case("Application") || t.eq_ignore_ascii_case("NotSet"))
}

pub fn parse(text: &str, filter: &ProcessFilter) -> Result<Capture> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header = lines.next().context("empty PresentMon capture")?;
    let cols: HashMap<String, usize> = split_csv(header)
        .into_iter()
        .enumerate()
        .map(|(i, name)| (name.trim().to_ascii_lowercase(), i))
        .collect();
    let col = |name: &str| cols.get(&name.to_ascii_lowercase()).copied();

    let (format, time_col, frame_col, time_in_ms) = if let (Some(t), Some(f)) = (col("CPUStartTime"), col("FrameTime"))
    {
        ("2.x", t, f, true)
    } else if let (Some(t), Some(f)) = (col("TimeInSeconds"), col("msBetweenPresents")) {
        ("1.x", t, f, false)
    } else {
        bail!("not a PresentMon CSV: expected CPUStartTime+FrameTime or TimeInSeconds+msBetweenPresents columns");
    };
    let pid_col = col("ProcessID");
    let app_col = col("Application");
    let swap_col = col("SwapChainAddress");
    let type_col = col("FrameType");
    let dropped_col = col("Dropped");
    let displayed_col = col("DisplayedTime");

    struct Row {
        swap: String,
        present: Present,
    }
    let mut rows = Vec::new();
    let mut rows_read = 0u64;
    for line in lines {
        rows_read += 1;
        let f = split_csv(line);
        let get = |i: Option<usize>| i.and_then(|i| f.get(i)).map(|s| s.trim());
        let keep = match filter {
            ProcessFilter::Any => true,
            ProcessFilter::Pid(pid) => get(pid_col).and_then(|s| s.parse::<u32>().ok()) == Some(*pid),
            ProcessFilter::Name(name) => get(app_col).is_some_and(|a| a.eq_ignore_ascii_case(name)),
        };
        if !keep {
            continue;
        }
        let (Some(t), Some(ms)) = (
            get(Some(time_col)).and_then(|s| s.parse::<f64>().ok()),
            get(Some(frame_col)).and_then(|s| s.parse::<f64>().ok()),
        ) else {
            continue; // "NA" or a truncated last row
        };
        if !t.is_finite() || !ms.is_finite() || ms < 0.0 {
            continue;
        }
        let dropped = get(dropped_col).is_some_and(|s| s == "1")
            || get(displayed_col).is_some_and(|s| s.parse::<f64>().is_ok_and(|v| v == 0.0));
        rows.push(Row {
            swap: get(swap_col).unwrap_or("").to_owned(),
            present: Present {
                t_s: if time_in_ms { t / 1000.0 } else { t },
                frame_ms: ms,
                generated: get(type_col).is_some_and(is_generated),
                dropped,
            },
        });
    }

    let mut counts: HashMap<&str, usize> = HashMap::new();
    for r in &rows {
        *counts.entry(r.swap.as_str()).or_default() += 1;
    }
    let dominant = counts
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(s, _)| (*s).to_owned());
    let mut presents: Vec<Present> = rows
        .into_iter()
        .filter(|r| dominant.as_deref() == Some(r.swap.as_str()))
        .map(|r| r.present)
        .collect();
    presents.sort_by(|a, b| a.t_s.total_cmp(&b.t_s));
    if let Some(first) = presents.first().map(|p| p.t_s) {
        for p in &mut presents {
            p.t_s -= first;
        }
    }
    Ok(Capture {
        rows_kept: presents.len() as u64,
        presents,
        format: format.to_owned(),
        swap_chain: dominant.filter(|s| !s.is_empty()),
        rows_read,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = "Application,ProcessID,SwapChainAddress,Runtime,SyncInterval,PresentFlags,AllowsTearing,PresentMode,Dropped,TimeInSeconds,msInPresentAPI,msBetweenPresents
vodka.exe,100,0xA,DXGI,0,0,1,Hardware: Independent Flip,0,10.000,0.1,33.3
vodka.exe,100,0xA,DXGI,0,0,1,Hardware: Independent Flip,1,10.033,0.1,33.4
vodka.exe,100,0xB,DXGI,0,0,1,Composed: Flip,0,10.040,0.1,500.0
other.exe,200,0xC,DXGI,0,0,1,Composed: Flip,0,10.050,0.1,16.6
vodka.exe,100,0xA,DXGI,0,0,1,Hardware: Independent Flip,0,10.066,0.1,NA
";

    const V2: &str = "Application,ProcessID,SwapChainAddress,PresentRuntime,SyncInterval,PresentFlags,AllowsTearing,PresentMode,FrameType,CPUStartTime,FrameTime,CPUBusy,CPUWait,GPULatency,GPUTime,GPUBusy,GPUWait,DisplayLatency,DisplayedTime
vodka.exe,100,0xA,DXGI,0,0,1,Hardware: Independent Flip,Application,1000.0,33.0,3,30,1,28,28,0,40,33.0
vodka.exe,100,0xA,DXGI,0,0,1,Hardware: Independent Flip,Intel XeSS-FG,1016.5,16.5,0,0,0,0,0,0,40,16.5
vodka.exe,100,0xA,DXGI,0,0,1,Hardware: Independent Flip,Application,1033.0,16.5,3,13,1,28,28,0,40,0
";

    #[test]
    fn v1_keeps_process_and_dominant_swap_chain() {
        let c = parse(V1, &ProcessFilter::Name("vodka.exe".into())).unwrap();
        assert_eq!(c.format, "1.x");
        assert_eq!(c.swap_chain.as_deref(), Some("0xA"));
        assert_eq!(c.presents.len(), 2, "NA row and other swap chain dropped");
        assert_eq!(c.presents[0].t_s, 0.0);
        assert!(c.presents[1].dropped);
        assert!(!c.has_generated_frames());
    }

    #[test]
    fn v2_marks_generated_frames() {
        let c = parse(V2, &ProcessFilter::Pid(100)).unwrap();
        assert_eq!(c.format, "2.x");
        assert!(c.has_generated_frames());
        assert_eq!(c.native().count(), 2);
        assert!((c.presents[2].t_s - 0.033).abs() < 1e-9);
        assert!(c.presents[2].dropped);
    }

    #[test]
    fn rejects_other_csv() {
        assert!(parse("a,b,c\n1,2,3\n", &ProcessFilter::Any).is_err());
        assert!(parse("", &ProcessFilter::Any).is_err());
    }

    #[test]
    fn quoted_fields() {
        assert_eq!(split_csv(r#"a,"b,c","d""e""#), vec!["a", "b,c", "d\"e"]);
    }
}
