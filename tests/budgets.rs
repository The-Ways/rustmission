//! The snapshot-application budget (T091, FR-135, SC-004).
//!
//! FR-135 asks that applying a refreshed list of 2,000 torrents takes under
//! 16 ms of main-thread work. `AppState::apply_snapshot` is main-thread work,
//! and its `Signal`s only exist inside a Dioxus runtime and an owner scope,
//! which a plain integration-test function cannot provide. The test therefore
//! runs a root component inside a headless `VirtualDom` - the same
//! `AppState::new` the real `src/app.rs` root component builds, only with
//! `NoOpMutations` instead of the desktop renderer - and times the real
//! methods there:
//!
//! - `apply_snapshot(full)`: the connect and 30-second reconcile path that
//!   replaces all 2,000 rows;
//! - `apply_snapshot(delta)`: the routine poll path that merges a small
//!   recently-active slice into the 2,000 rows already held;
//! - `visible()`: what `src/ui/table.rs` calls on the frame after a snapshot,
//!   cloned, filtered, and sorted for the table.
//!
//! The fixture rows are mapped through the same `transmission::map` the
//! worker runs, so the timed values are exactly the `TorrentRow`s that cross
//! the channel. The 16 ms bound is asserted in release builds only; a debug
//! build prints `budget:debug_build=1` and the numbers without the bound.

#![recursion_limit = "256"]

use std::hint::black_box;
use std::time::Instant;

use dioxus::core::VirtualDom;
use dioxus::prelude::Element;
use rustmission::persist::Settings;
use rustmission::state::AppState;
use rustmission::transmission::map;
use rustmission::transmission::types::{ListSnapshot, TorrentRow};
use serde_json::{json, Value};

/// The fixture size the budget is written for.
const TORRENTS: usize = 2000;
/// Timed iterations after a short warm-up.
const ITERATIONS: usize = 40;
/// The recently-active slice a routine poll merges.
const DELTA_ROWS: usize = 20;
/// The documented budget (FR-135).
const BUDGET_MS: f64 = 16.0;

/// One realistic slim row, keyed by exactly the SLIM_FIELDS names.
fn row_value(index: usize) -> Value {
    let status = [4, 6, 0][index % 3];
    let downloading = status == 4;
    let seeding = status == 6;
    let total = 700_000_000u64 + index as u64 * 13_000_000;
    let percent = if seeding {
        1.0
    } else if downloading {
        0.05 + (index % 80) as f64 * 0.01
    } else {
        0.4
    };
    let downloaded = (total as f64 * percent) as u64;
    let added = 1_690_000_000i64 + index as i64 * 3600;
    let eta: i64 = if downloading {
        900 + (index % 50) as i64 * 600
    } else {
        -1
    };
    json!({
        "activityDate": 1_760_000_000i64 - index as i64 * 60,
        "addedDate": added,
        "bandwidthPriority": 0,
        "corruptEver": 0,
        "doneDate": if seeding { added + 86_400 } else { 0 },
        "downloadDir": "/Users/fixture/Downloads",
        "downloadedEver": downloaded,
        "downloadLimit": 100,
        "downloadLimited": false,
        "error": 0,
        "errorString": "",
        "eta": eta,
        "file-count": 1 + index % 40,
        "group": "",
        "hashString": format!("{:040x}", index),
        "id": index,
        "isPrivate": index % 17 == 0,
        "isStalled": false,
        "labels": ["linux", "iso"],
        "leftUntilDone": total.saturating_sub(downloaded),
        "name": format!("Fixture Torrent {index:04} [budget]"),
        "peersConnected": index % 23,
        "peersGettingFromUs": index % 5,
        "peersSendingToUs": index % 7,
        "percentDone": percent,
        "queuePosition": index,
        "rateDownload": if downloading { (index % 9) * 131_072 } else { 0 },
        "rateUpload": (index % 7) * 65_536,
        "recheckProgress": 0.0,
        "secondsDownloading": index * 137,
        "secondsSeeding": if seeding { index * 911 } else { 0 },
        "seedRatioLimit": 2.0,
        "seedRatioMode": 0,
        "startDate": added + 60,
        "status": status,
        "totalSize": total,
        "trackers": [
            {
                "announce": "https://tracker.example.org/announce",
                "id": 0,
                "scrape": "https://tracker.example.org/scrape",
                "sitename": "tracker.example.org",
                "tier": 0,
            },
            {
                "announce": "udp://tracker2.example.org:6969/announce",
                "id": 1,
                "scrape": "",
                "sitename": "tracker2.example.org",
                "tier": 0,
            },
        ],
        "uploadedEver": index * 7919,
        "uploadLimit": 50,
        "uploadLimited": false,
        "uploadRatio": if seeding { 1.0 + (index % 5) as f64 * 0.5 } else { 0.0 },
    })
}

/// The wire document a full poll returns.
fn fixture_document(count: usize) -> Value {
    let rows: Vec<Value> = (0..count).map(row_value).collect();
    json!({ "torrents": rows })
}

/// The median of the samples, in milliseconds.
fn median_millis(samples: &mut [f64]) -> f64 {
    samples.sort_by(|left, right| left.partial_cmp(right).unwrap());
    samples[samples.len() / 2]
}

/// The nearest-rank percentile of the samples, in milliseconds.
fn percentile_millis(samples: &mut [f64], percentile: f64) -> f64 {
    samples.sort_by(|left, right| left.partial_cmp(right).unwrap());
    let rank = ((percentile / 100.0) * samples.len() as f64).ceil() as usize;
    samples[rank.saturating_sub(1).min(samples.len() - 1)]
}

/// The largest sample, in milliseconds.
fn max_millis(samples: &[f64]) -> f64 {
    samples.iter().copied().fold(0.0, f64::max)
}

/// Everything the root component measured.
struct Report {
    full_apply: Vec<f64>,
    delta_apply: Vec<f64>,
    frame: Vec<f64>,
}

impl Report {
    /// Print the numbers the measurement script captures.
    fn print(&mut self) {
        let full_max = max_millis(&self.full_apply);
        let full_median = median_millis(&mut self.full_apply);
        let full_p95 = percentile_millis(&mut self.full_apply, 95.0);
        let delta_median = median_millis(&mut self.delta_apply);
        let frame_max = max_millis(&self.frame);
        let frame_median = median_millis(&mut self.frame);
        let frame_p95 = percentile_millis(&mut self.frame, 95.0);
        println!("budget:torrents={TORRENTS}");
        println!("budget:iterations={ITERATIONS}");
        println!("budget:debug_build={}", u8::from(cfg!(debug_assertions)));
        println!("budget:snapshot_full_apply_ms_median={full_median:.3}");
        println!("budget:snapshot_full_apply_ms_p95={full_p95:.3}");
        println!("budget:snapshot_full_apply_ms_max={full_max:.3}");
        println!("budget:snapshot_delta_apply_ms_median={delta_median:.3}");
        println!("budget:snapshot_frame_ms_median={frame_median:.3}");
        println!("budget:snapshot_frame_ms_p95={frame_p95:.3}");
        println!("budget:snapshot_frame_ms_max={frame_max:.3}");
        println!(
            "budget:snapshot_apply_note=apply_snapshot is the merge alone; \
             frame is apply_snapshot plus the visible() clone/sort the table runs on that frame"
        );
        if cfg!(debug_assertions) {
            println!("budget:snapshot_apply_verdict=debug build, the {BUDGET_MS} ms bound is asserted only in release");
        } else if frame_median < BUDGET_MS {
            println!("budget:snapshot_apply_verdict=PASS");
        } else {
            println!("budget:snapshot_apply_verdict=FAIL");
        }
    }

    /// The hard bound, in release only.
    fn assert_budget(&self) {
        if cfg!(debug_assertions) {
            return;
        }
        let frame_median = median_millis(&mut self.frame.clone());
        assert!(
            frame_median < BUDGET_MS,
            "a 2,000-row snapshot frame took {frame_median:.2} ms of main-thread work (budget {BUDGET_MS} ms)"
        );
    }
}

/// Build the state and time the three operations.
fn measure() -> Report {
    let mut state = AppState::new(Settings::default());
    let rows = map::torrent_rows(&fixture_document(TORRENTS), true);
    assert_eq!(rows.len(), TORRENTS, "the fixture must map to 2,000 rows");
    let full = ListSnapshot {
        generation: 1,
        full: true,
        rows,
        removed: Vec::new(),
        free_disk_space: None,
        version: "4.0.6".to_string(),
    };
    let delta_rows: Vec<TorrentRow> = full.rows.iter().take(DELTA_ROWS).cloned().collect();
    let delta = ListSnapshot {
        full: false,
        rows: delta_rows,
        generation: 2,
        ..full.clone()
    };

    for _ in 0..3 {
        state.apply_snapshot(&full);
        black_box(state.visible());
    }

    let mut report = Report {
        full_apply: Vec::with_capacity(ITERATIONS),
        delta_apply: Vec::with_capacity(ITERATIONS),
        frame: Vec::with_capacity(ITERATIONS),
    };
    for _ in 0..ITERATIONS {
        let start = Instant::now();
        state.apply_snapshot(&full);
        report
            .full_apply
            .push(start.elapsed().as_secs_f64() * 1000.0);
        black_box(state.visible());
        report.frame.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    for _ in 0..ITERATIONS {
        let start = Instant::now();
        state.apply_snapshot(&delta);
        report
            .delta_apply
            .push(start.elapsed().as_secs_f64() * 1000.0);
    }
    assert_eq!(state.visible().len(), TORRENTS, "the merge kept 2,000 rows");
    report
}

/// The headless root component: measure, report, and render nothing.
fn budget_root() -> Element {
    let mut report = measure();
    report.print();
    report.assert_budget();
    dioxus::core::VNode::empty()
}

#[test]
fn snapshot_application_stays_within_the_frame_budget() {
    let mut dom = VirtualDom::new(budget_root);
    dom.rebuild_in_place();
}
