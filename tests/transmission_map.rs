//! Mapping rules (T033) - contracts/transmission-rpc.md 4-6, FR-030 - FR-036.

mod common;

use rustmission::domain::magnet::{link_kind, parse_magnet, LinkKind};
use rustmission::domain::metainfo::parse_torrent_bytes;
use rustmission::format::SpeedUnit;
use rustmission::transmission::map::{
    availability_percent, bytes_to_kb, file_count, file_entries, info_details, kb_to_bytes,
    status_text, torrent_row, torrent_rows, tracker_id_for_url, trackers, COMPLETE_THRESHOLD,
    MAX_ETA_SECONDS,
};
use rustmission::transmission::types::{Bucket, StatusText, TorrentStatus};
use serde_json::json;

/// The value of one row of one Info section, located by its label.
fn info_row(document: &serde_json::Value, section: &str, label: &str) -> Option<String> {
    info_details(document, SpeedUnit::Bytes)
        .sections
        .iter()
        .find(|item| item.title == section)
        .and_then(|item| item.rows.iter().find(|row| row.label == label))
        .and_then(|row| row.value.clone())
}

/// A torrent document for a mapping permutation.
///
/// The wire shape - every key a real `torrent-get` reply carries and its type -
/// comes from the recorded reply in `tests/fixtures/torrent-get.json`; only the
/// values are adjusted, so a permutation can never invent a shape the daemon
/// does not send. `extra` overrides individual fields.
fn row(extra: serde_json::Value) -> serde_json::Value {
    let mut base = common::fixture("torrent-get.json")["arguments"]["torrents"][0].clone();
    {
        let object = base.as_object_mut().expect("a torrent object");
        object.insert(
            "hashString".to_string(),
            json!("2de83208a51d20e9633b709b3ab31bd33b7ce9f4"),
        );
        object.insert("id".to_string(), json!(7));
        object.insert("name".to_string(), json!("Foo.Bar_[GRP]"));
        object.insert("status".to_string(), json!(0));
        object.insert("percentDone".to_string(), json!(0.5));
        object.insert("totalSize".to_string(), json!(2048));
        // The sampled torrent in the fixture carries a local error; the mapping
        // permutations below assume a clean torrent unless they override it.
        object.insert("error".to_string(), json!(0));
        object.insert("errorString".to_string(), json!(""));
    }
    if let (Some(base), Some(extra)) = (base.as_object_mut(), extra.as_object()) {
        for (key, value) in extra {
            base.insert(key.clone(), value.clone());
        }
    }
    base
}

#[test]
fn status_text_follows_the_documented_precedence() {
    assert_eq!(status_text(2, 0, 0.5), StatusText::Verifying);
    assert_eq!(status_text(1, 0, 0.5), StatusText::QueuedToVerify);
    assert_eq!(status_text(3, 0, 0.5), StatusText::Queued);
    assert_eq!(status_text(5, 0, 0.5), StatusText::Queued);
    assert_eq!(status_text(6, 0, 1.0), StatusText::Seeding);
    assert_eq!(status_text(4, 0, 0.5), StatusText::Downloading);
    assert_eq!(status_text(0, 1, 0.5), StatusText::Error);
    assert_eq!(status_text(0, 0, 0.5), StatusText::Stopped);
    assert_eq!(status_text(0, 0, 1.0), StatusText::Completed);
    assert_eq!(status_text(9, 0, 0.5), StatusText::Unknown);
    // A later rule never overrides an earlier one.
    assert_eq!(status_text(4, 3, 0.5), StatusText::Downloading);
    assert_eq!(status_text(6, 3, 1.0), StatusText::Seeding);
}

#[test]
fn verifying_shows_recheck_progress_instead_of_percent_done() {
    let document = row(json!({ "status": 2, "percentDone": 1.0, "recheckProgress": 0.42 }));
    let mapped = torrent_row(&document, false).expect("row");
    assert_eq!(mapped.percent_done, 0.42);
    assert_eq!(mapped.status_text, StatusText::Verifying);
    let normal = torrent_row(&row(json!({ "status": 4 })), false).expect("row");
    assert_eq!(normal.percent_done, 0.5);
}

#[test]
fn completeness_uses_the_999_threshold() {
    assert_eq!(COMPLETE_THRESHOLD, 0.999);
    let almost = torrent_row(&row(json!({ "percentDone": 0.998 })), false).expect("row");
    assert!(!almost.is_complete());
    let done = torrent_row(&row(json!({ "percentDone": 0.999 })), false).expect("row");
    assert!(done.is_complete());
}

#[test]
fn buckets_overlap_for_failed_torrents() {
    let failed = torrent_row(
        &row(json!({ "status": 4, "error": 2, "percentDone": 0.5 })),
        false,
    )
    .expect("row");
    assert!(failed.in_bucket(Bucket::Error));
    assert!(failed.in_bucket(Bucket::Downloading));
    assert!(failed.in_bucket(Bucket::All));
    assert!(!failed.in_bucket(Bucket::Finished));

    let seeding =
        torrent_row(&row(json!({ "status": 6, "percentDone": 1.0 })), false).expect("row");
    assert!(seeding.in_bucket(Bucket::Seeding));
    assert!(seeding.in_bucket(Bucket::Finished));
    assert!(!seeding.in_bucket(Bucket::Stopped));

    let stopped =
        torrent_row(&row(json!({ "status": 0, "percentDone": 0.5 })), false).expect("row");
    assert!(stopped.in_bucket(Bucket::Stopped));
    assert!(!stopped.in_bucket(Bucket::Finished));

    assert_eq!(Bucket::Error.label(), "Failed");
}

#[test]
fn speed_limits_convert_between_kb_and_bytes() {
    assert_eq!(kb_to_bytes(100), 102_400);
    assert_eq!(bytes_to_kb(102_400), 100);
    let limited = torrent_row(
        &row(json!({ "downloadLimited": true, "downloadLimit": 100 })),
        false,
    )
    .expect("row");
    assert_eq!(limited.download_limit, Some(102_400));
    let unlimited = torrent_row(
        &row(json!({ "downloadLimited": false, "downloadLimit": 100 })),
        false,
    )
    .expect("row");
    assert_eq!(unlimited.download_limit, None);
    let zero = torrent_row(
        &row(json!({ "uploadLimited": true, "uploadLimit": 0 })),
        false,
    )
    .expect("row");
    assert_eq!(zero.upload_limit, None);
}

#[test]
fn availability_is_the_share_of_pieces_a_peer_has() {
    assert_eq!(
        availability_percent(&[json!(1), json!(0), json!(2), json!(0)]),
        Some(50.0)
    );
    assert_eq!(availability_percent(&[json!(0), json!(0)]), Some(0.0));
    assert_eq!(availability_percent(&[]), None);
}

#[test]
fn the_file_count_comes_from_a_real_files_array_and_is_never_a_false_zero() {
    // A count is the length of the array a caller explicitly asked for.
    let document = row(json!({
        "files": [ { "name": "a" }, { "name": "b" }, { "name": "c" } ],
    }));
    assert_eq!(file_count(&document), Some(3));
    assert_eq!(
        torrent_row(&document, false).expect("row").file_count,
        Some(3)
    );

    // A legacy `file-count` key - the field the daemon zero-fills - is ignored
    // whatever it holds, so the count stays unknown and the cell renders blank
    // rather than `0` (FR-033).
    assert_eq!(file_count(&row(json!({ "file-count": 0 }))), None);
    assert_eq!(
        torrent_row(&row(json!({ "file-count": 7 })), false)
            .expect("row")
            .file_count,
        None
    );

    // An empty array is a real zero, and is kept as one.
    let empty = row(json!({ "files": [] }));
    assert_eq!(file_count(&empty), Some(0));
    assert_eq!(torrent_row(&empty, false).expect("row").file_count, Some(0));
}

#[test]
fn the_info_files_row_derives_from_the_files_array() {
    let with_files = row(json!({ "files": [ { "name": "a" }, { "name": "b" } ] }));
    assert_eq!(
        info_row(&with_files, "Content", "Files").as_deref(),
        Some("2")
    );

    // No `files` array means the row has no value, never a false `0`.
    let slim = row(json!({}));
    assert_eq!(info_row(&slim, "Content", "Files"), None);
}

#[test]
fn a_numeric_group_is_blank_not_a_number() {
    // RPC 16 answers `group` with the integer 0, which is not a group name.
    let numeric = row(json!({ "group": 0 }));
    assert_eq!(torrent_row(&numeric, false).expect("row").group, "");
    assert_eq!(info_row(&numeric, "Overview", "Bandwidth Group"), None);

    // A real name is kept for both the column and the row.
    let named = row(json!({ "group": "slow" }));
    assert_eq!(torrent_row(&named, false).expect("row").group, "slow");
    assert_eq!(
        info_row(&named, "Overview", "Bandwidth Group").as_deref(),
        Some("slow")
    );
}

#[test]
fn blank_rules_for_optional_values() {
    let document = row(json!({
        "uploadRatio": -1.0,
        "eta": 0,
        "doneDate": 0,
        "startDate": 0,
        "activityDate": 0,
        "queuePosition": -1,
        "seedRatioMode": 0,
        "seedRatioLimit": 2.0,
        "labels": [],
        "error": 0,
    }));
    let mapped = torrent_row(&document, false).expect("row");
    assert_eq!(mapped.upload_ratio, -1.0);
    assert_eq!(mapped.eta, None);
    assert_eq!(mapped.done_date, 0);
    assert_eq!(mapped.queue_position, -1);
    assert_eq!(mapped.seed_ratio_limit, None);
    assert_eq!(mapped.primary_label(), None);

    let per_torrent = torrent_row(
        &row(json!({ "seedRatioMode": 1, "seedRatioLimit": 2.5 })),
        false,
    )
    .expect("row");
    assert_eq!(per_torrent.seed_ratio_limit, Some(2.5));

    assert_eq!(MAX_ETA_SECONDS, 2_592_000);
    let long_eta = torrent_row(&row(json!({ "eta": 2_592_001 })), false).expect("row");
    assert_eq!(long_eta.eta, None);
    let short_eta = torrent_row(&row(json!({ "eta": 90 })), false).expect("row");
    assert_eq!(short_eta.eta, Some(90));
}

#[test]
fn a_row_without_a_hash_is_dropped() {
    assert!(torrent_row(&json!({ "name": "x" }), false).is_none());
    assert!(torrent_row(&json!({ "hashString": "" }), false).is_none());
    let list = json!({ "torrents": [
        { "hashString": "aa", "name": "one" },
        { "name": "no hash" },
        { "hashString": "bb", "name": "two" },
    ] });
    let rows = torrent_rows(&list, false);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].name, "one");
    assert_eq!(rows[1].name, "two");
}

#[test]
fn clean_names_apply_only_when_asked() {
    let document = row(json!({}));
    let cleaned = torrent_row(&document, true).expect("row");
    assert_eq!(cleaned.display_name, "Foo Bar [GRP]");
    let raw = torrent_row(&document, false).expect("row");
    assert_eq!(raw.display_name, "Foo.Bar_[GRP]");
    assert_eq!(raw.status, TorrentStatus::Stopped);
}

#[test]
fn tracker_lookup_resolves_by_announce_url() {
    let document = json!({ "trackers": [
        { "id": 3, "announce": "http://t.co/a" },
        { "id": 4, "announce": "http://t.co/b" },
    ] });
    assert_eq!(tracker_id_for_url(&document, "http://t.co/b"), Some(4));
    assert_eq!(tracker_id_for_url(&document, "http://t.co/c"), None);
}

#[test]
fn tracker_rows_drop_entries_without_a_url() {
    let document = json!({ "trackerStats": [
        { "id": 1, "announce": "http://t.co/a", "lastAnnounceResult": "Success",
          "tier": 0, "seederCount": 5, "lastAnnounceTime": 1_791_995_400 },
        { "host": "http://t.co/b", "lastScrapeResult": "Failure", "tier": -1,
          "lastAnnounceTime": -1 },
        { "id": 3 },
    ] });
    let rows = trackers(&document);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].url, "http://t.co/a");
    assert_eq!(rows[0].status, "Success");
    assert_eq!(rows[0].tier, Some(0));
    assert_eq!(rows[0].seeds, Some(5));
    assert_eq!(rows[0].last_announce, Some(1_791_995_400));
    assert_eq!(rows[1].url, "http://t.co/b");
    assert_eq!(rows[1].status, "Failure");
    assert_eq!(rows[1].tier, None);
    assert_eq!(rows[1].last_announce, None);
}

#[test]
fn file_entries_fall_back_through_the_documented_chain() {
    let document = json!({
        "files": [
            { "name": "dir/one.bin", "length": 1000 },
            { "name": "two.bin", "length": 0 },
        ],
        "fileStats": [ { "bytesCompleted": 250, "priority": 1, "wanted": false } ],
        "priorities": [ -1, 0 ],
        "wanted": [ true, false ],
    });
    let entries = file_entries(&document);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].path, "dir/one.bin");
    assert_eq!(entries[0].name, "one.bin");
    assert_eq!(entries[0].size, 1000);
    assert_eq!(entries[0].progress, 0.25);
    assert_eq!(entries[0].priority.label(), "High");
    assert!(!entries[0].wanted);
    assert_eq!(entries[1].name, "two.bin");
    assert_eq!(entries[1].size, 0);
    assert_eq!(entries[1].progress, 0.0);
    assert_eq!(entries[1].priority.label(), "Normal");
    assert!(!entries[1].wanted);
}

#[test]
fn torrent_bytes_yield_name_size_and_info_hash() {
    // Real .torrent files keep dictionary keys sorted, and so must a fixture.
    let bytes = b"d8:announce13:http://t.co/a4:infod6:lengthi1024e4:name4:testee";
    let view = parse_torrent_bytes(bytes).expect("parsed");
    assert_eq!(view.display_name, "test");
    assert_eq!(view.total_size, 1024);
    assert_eq!(view.info_hash, "9adc798c9d4a42581adc95ea8abff3f8d2b4b409");
    assert_eq!(view.announce_urls, vec!["http://t.co/a".to_string()]);
    assert_eq!(view.files.len(), 1);
    assert_eq!(view.files[0].name, "test");

    let multi =
        b"d8:announce13:http://t.co/a4:infod5:filesld6:lengthi100e4:pathl1:a1:beee4:name4:testee";
    let view = parse_torrent_bytes(multi).expect("parsed");
    assert_eq!(view.total_size, 100);
    assert_eq!(view.files.len(), 1);
    assert_eq!(view.files[0].path, "a/b");
    assert_eq!(view.files[0].name, "b");

    assert!(parse_torrent_bytes(b"not bencode").is_err());
}

#[test]
fn magnets_yield_name_hash_and_trackers() {
    let view = parse_magnet(
        "magnet:?xt=urn:btih:2DE83208A51D20E9633B709B3AB31BD33B7CE9F4&dn=My%20File&tr=http%3A%2F%2Ft.co%2Fa",
    )
    .expect("parsed");
    assert_eq!(view.display_name, "My File");
    assert_eq!(view.info_hash, "2de83208a51d20e9633b709b3ab31bd33b7ce9f4");
    assert_eq!(view.announce_urls, vec!["http://t.co/a".to_string()]);
    assert_eq!(view.total_size, 0);

    let base32 =
        parse_magnet("magnet:?xt=urn:btih:FXUDECFFDUQOSYZ3OCNTVMY32M5XZ2PU").expect("parsed");
    assert_eq!(base32.info_hash, "2de83208a51d20e9633b709b3ab31bd33b7ce9f4");
}

#[test]
fn pasted_text_is_classified_before_any_rpc() {
    assert_eq!(link_kind("magnet:?xt=urn:btih:aa"), Some(LinkKind::Magnet));
    assert_eq!(link_kind("http://t.co/a.torrent"), Some(LinkKind::Url));
    assert_eq!(link_kind("  https://t.co/a  "), Some(LinkKind::Url));
    assert_eq!(link_kind("just some text"), None);
    assert_eq!(link_kind(""), None);
}
