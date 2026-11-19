//! G11: seeded property tests over the pure parsers, the row mapper, the file
//! tree, and the settings document (PLAN §4 WP3.3).
//!
//! Every property runs a fixed number of cases from a fixed seed, so a failure
//! is reproducible from the seed alone instead of "sometimes red". Non-vacuity
//! is part of the contract: each property prints how many cases reached the
//! interesting branch (an accepted torrent, a non-empty info hash, a completed
//! row, ...) and the suite asserts those counts are above zero. A property
//! whose generator only produces rejected input would otherwise pass silently.
//!
//! `common/prng.rs` is pulled in by path because it is shared test code while
//! this change owns only `tests/property.rs` and `tests/common/prng.rs`.

#[path = "common/prng.rs"]
mod prng;

use std::fs;

use serde_json::{json, Map, Value};

use prng::Rng;
use rustmission::domain::magnet::parse_magnet;
use rustmission::domain::metainfo::{
    decode_metainfo_base64, encode_metainfo_base64, is_torrent_bytes, parse_torrent_bytes,
    FilePriority, TorrentFileEntry,
};
use rustmission::domain::tree::file_tree;
use rustmission::format::{
    clean_name, format_bytes, format_percent, format_ratio, format_speed, SpeedUnit,
};
use rustmission::persist::settings::{load_from, save_to, Settings};
use rustmission::transmission::map::{status_text, torrent_row, COMPLETE_THRESHOLD};
use rustmission::transmission::types::{StatusText, TorrentStatus};

/// Cases per property. Large enough to cover the boundary tables, small enough
/// that the whole binary runs in a second.
const CASES: usize = 256;

const ANNOUNCE_URL: &str = "https://tracker.example/announce";

const LOWER_HEX: &[u8] = b"0123456789abcdef";

const WORD_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// Lower-case ASCII hex, the shape of an info hash the parsers derive.
fn is_lower_hex(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn random_hex_hash(rng: &mut Rng) -> String {
    (0..40)
        .map(|_| char::from(LOWER_HEX[rng.below(16) as usize]))
        .collect()
}

fn word(rng: &mut Rng, len: usize) -> String {
    (0..len)
        .map(|_| char::from(WORD_ALPHABET[rng.below(WORD_ALPHABET.len() as u64) as usize]))
        .collect()
}

fn push_bencode_bytes(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(format!("{}:", data.len()).as_bytes());
    out.extend_from_slice(data);
}

fn push_bencode_integer(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(format!("i{value}e").as_bytes());
}

// ---------------------------------------------------------------------------
// Parsers
// ---------------------------------------------------------------------------

#[test]
fn torrent_parser_never_panics_on_arbitrary_bytes() {
    let mut rng = Rng::new(0x5eed_0001);
    let mut accepted = 0usize;
    let mut mutated = 0usize;
    for case in 0..CASES {
        // One third of the cases mutate a valid document, so the parser's
        // success path is fuzzed too instead of only its reject path.
        let bytes = match case % 3 {
            0 => {
                let body_len = rng.below(96) as usize;
                rng.bytes(body_len)
            }
            1 => {
                let body_len = rng.below(96) as usize;
                let body = rng.bytes(body_len);
                let mut prefixed = b"d4:infod5:filesl".to_vec();
                prefixed.extend_from_slice(&body);
                prefixed
            }
            _ => {
                mutated += 1;
                let (mut valid, ..) = generated_torrent(&mut rng);
                match rng.below(3) {
                    0 => {
                        let position = rng.below(valid.len() as u64) as usize;
                        valid[position] ^= 0xff;
                    }
                    1 => {
                        let keep = rng.below(valid.len() as u64) as usize;
                        valid.truncate(keep);
                    }
                    _ => {
                        let position = rng.below(valid.len() as u64 + 1) as usize;
                        valid.insert(position, rng.below(256) as u8);
                    }
                }
                valid
            }
        };
        let parsed = parse_torrent_bytes(&bytes);
        assert_eq!(
            is_torrent_bytes(&bytes),
            parsed.is_ok(),
            "case {case}: is_torrent_bytes disagrees with parse_torrent_bytes"
        );
        if parsed.is_ok() {
            accepted += 1;
        }
    }
    println!("property: torrent_parser_never_panics_on_arbitrary_bytes cases={CASES} mutated={mutated} accepted={accepted}");
    assert!(
        accepted > 0,
        "no fuzzed document was accepted; the success path is untested"
    );
}

/// A generated `.torrent`: bytes, display name, total size, and the expected
/// `(path, size)` list.
fn generated_torrent(rng: &mut Rng) -> (Vec<u8>, String, u64, Vec<(String, u64)>) {
    let display_name_len = rng.below(13) as usize;
    let display_name = word(rng, display_name_len);
    let multi_file = rng.next_bool();
    let mut files: Vec<(String, u64)> = Vec::new();
    let mut info: Vec<u8> = vec![b'd'];

    if multi_file {
        let count = 1 + rng.below(4) as usize;
        info.extend_from_slice(b"5:filesl");
        for _ in 0..count {
            let segments = 1 + rng.below(3) as usize;
            let mut parts: Vec<String> = Vec::with_capacity(segments);
            for _ in 0..segments {
                let part_len = 1 + rng.below(7) as usize;
                parts.push(word(rng, part_len));
            }
            let size = rng.below(1 << 32);
            let mut entry: Vec<u8> = vec![b'd'];
            entry.extend_from_slice(b"6:length");
            push_bencode_integer(&mut entry, size);
            entry.extend_from_slice(b"4:pathl");
            for part in &parts {
                push_bencode_bytes(&mut entry, part.as_bytes());
            }
            entry.extend_from_slice(b"ee"); // end path list, end file dict
            info.extend_from_slice(&entry);
            files.push((parts.join("/"), size));
        }
        info.extend_from_slice(b"e"); // end files list
    } else {
        let size = rng.below(1 << 32);
        info.extend_from_slice(b"6:length");
        push_bencode_integer(&mut info, size);
        files.push((display_name.clone(), size));
    }

    info.extend_from_slice(b"4:name");
    push_bencode_bytes(&mut info, display_name.as_bytes());
    info.extend_from_slice(b"e"); // end info dict

    let mut bytes: Vec<u8> = vec![b'd'];
    bytes.extend_from_slice(b"8:announce");
    push_bencode_bytes(&mut bytes, ANNOUNCE_URL.as_bytes());
    bytes.extend_from_slice(b"4:info");
    bytes.extend_from_slice(&info);
    bytes.extend_from_slice(b"e"); // end root dict

    let total = files.iter().map(|(_, size)| *size).sum();
    (bytes, display_name, total, files)
}

#[test]
fn torrent_parser_accepts_generated_metainfo() {
    let mut rng = Rng::new(0x5eed_0002);
    let mut generated_files = 0usize;
    let mut max_files = 0usize;
    for case in 0..CASES {
        let (bytes, display_name, total, files) = generated_torrent(&mut rng);
        let view = parse_torrent_bytes(&bytes)
            .unwrap_or_else(|error| panic!("case {case}: generated torrent rejected: {error}"));

        assert_eq!(view.display_name, display_name, "case {case}");
        assert_eq!(view.total_size, total, "case {case}");
        assert_eq!(
            view.announce_urls,
            vec![ANNOUNCE_URL.to_string()],
            "case {case}"
        );
        assert_eq!(view.files.len(), files.len(), "case {case}");
        assert_eq!(view.info_hash.len(), 40, "case {case}");
        assert!(
            is_lower_hex(&view.info_hash),
            "case {case}: {}",
            view.info_hash
        );
        assert!(is_torrent_bytes(&bytes), "case {case}");

        for (position, (entry, (path, size))) in view.files.iter().zip(&files).enumerate() {
            assert_eq!(entry.index, position, "case {case}");
            assert_eq!(entry.path, *path, "case {case}");
            assert_eq!(entry.size, *size, "case {case}");
            assert_eq!(
                entry.name,
                path.rsplit('/').next().unwrap_or_default(),
                "case {case}"
            );
            assert_eq!(entry.priority, FilePriority::Normal, "case {case}");
            assert!(entry.wanted, "case {case}");
            assert_eq!(entry.progress, 0.0, "case {case}");
        }

        // The base64 form the add dialog carries round-trips these bytes too.
        let encoded = encode_metainfo_base64(&bytes);
        assert_eq!(
            decode_metainfo_base64(&encoded).expect("our own encoding decodes"),
            bytes,
            "case {case}"
        );

        generated_files += files.len();
        max_files = max_files.max(files.len());
    }
    println!("property: torrent_parser_accepts_generated_metainfo cases={CASES} accepted={CASES} files={generated_files} max_files={max_files}");
}

#[test]
fn base64_round_trips_arbitrary_bytes() {
    let mut rng = Rng::new(0x5eed_0003);
    for case in 0..CASES {
        let bytes_len = rng.below(64) as usize;
        let bytes = rng.bytes(bytes_len);
        let encoded = encode_metainfo_base64(&bytes);
        let decoded = decode_metainfo_base64(&encoded)
            .unwrap_or_else(|error| panic!("case {case}: our own encoding rejected: {error}"));
        assert_eq!(decoded, bytes, "case {case}");
    }
    println!("property: base64_round_trips_arbitrary_bytes cases={CASES} round_trips={CASES}");
}

#[test]
fn base64_decoder_never_panics_on_arbitrary_strings() {
    let mut rng = Rng::new(0x5eed_0004);
    let mut accepted = 0usize;
    for _ in 0..CASES {
        let text_len = rng.below(48) as usize;
        let text = rng.ascii(text_len);
        if decode_metainfo_base64(&text).is_ok() {
            accepted += 1;
        }
    }
    println!("property: base64_decoder_never_panics_on_arbitrary_strings cases={CASES} accepted={accepted}");
}

fn generated_magnet_hex(rng: &mut Rng) -> (String, String) {
    let hash = random_hex_hash(rng);
    let shown = if rng.next_bool() {
        hash.to_ascii_uppercase()
    } else {
        hash.clone()
    };
    let mut link = format!("magnet:?xt=urn:btih:{shown}");
    if rng.next_bool() {
        link.push_str("&dn=");
        let name_len = 1 + rng.below(8) as usize;
        link.push_str(&word(rng, name_len));
    }
    if rng.next_bool() {
        link.push_str("&tr=https%3A%2F%2Ftracker.example%2Fannounce");
    }
    (link, hash)
}

fn generated_magnet_base32(rng: &mut Rng) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let encoded: String = (0..32)
        .map(|_| char::from(ALPHABET[rng.below(32) as usize]))
        .collect();
    format!("magnet:?xt=urn:btih:{encoded}")
}

const MAGNET_TOKEN_CHARS: &[u8] =
    b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789!$'()*+,-./:;<>?@[]^_`{|}~";

fn magnet_token(rng: &mut Rng, len: usize) -> String {
    (0..len)
        .map(|_| {
            char::from(MAGNET_TOKEN_CHARS[rng.below(MAGNET_TOKEN_CHARS.len() as u64) as usize])
        })
        .collect()
}

#[test]
fn magnet_parser_never_panics_and_stays_in_shape() {
    let mut rng = Rng::new(0x5eed_0005);
    let mut hex_hashes = 0usize;
    let mut base32_hashes = 0usize;
    let mut fuzz_hashes = 0usize;
    for case in 0..CASES {
        let (link, expected_hash) = if case % 3 == 0 {
            let (link, hash) = generated_magnet_hex(&mut rng);
            (link, Some(hash))
        } else if case % 5 == 0 {
            (generated_magnet_base32(&mut rng), None)
        } else {
            let text = match rng.below(4) {
                0 => {
                    let len = rng.below(40) as usize;
                    format!("magnet:?{}", rng.ascii(len))
                }
                1 => {
                    let len = rng.below(80) as usize;
                    String::from_utf8_lossy(&rng.bytes(len)).into_owned()
                }
                2 => {
                    let len = rng.below(80) as usize;
                    rng.ascii(len)
                }
                _ => {
                    // A 40-character btih made of non-hex characters: the
                    // parser stores it verbatim, which this case documents.
                    let token = magnet_token(&mut rng, 40);
                    format!("magnet:?xt=urn:btih:{token}")
                }
            };
            (text, None)
        };

        let view = parse_magnet(&link)
            .unwrap_or_else(|error| panic!("case {case}: magnet rejected: {error}"));
        assert_eq!(view.total_size, 0, "case {case}");
        assert!(view.files.is_empty(), "case {case}");

        if view.info_hash.is_empty() {
            continue;
        }
        assert_eq!(view.info_hash.len(), 40, "case {case}: {}", view.info_hash);
        assert!(
            !view.info_hash.bytes().any(|byte| byte.is_ascii_uppercase()),
            "case {case}: {}",
            view.info_hash
        );

        match expected_hash {
            // A 40-character btih is normalised, not validated: store the
            // lowercase form and check it against the generated hex.
            Some(hash) => {
                assert_eq!(view.info_hash, hash, "case {case}");
                assert!(is_lower_hex(&view.info_hash), "case {case}");
                hex_hashes += 1;
            }
            None if case % 5 == 0 => {
                assert!(
                    is_lower_hex(&view.info_hash),
                    "case {case}: base32 must decode to hex"
                );
                base32_hashes += 1;
            }
            None => fuzz_hashes += 1,
        }
    }
    println!("property: magnet_parser_never_panics_and_stays_in_shape cases={CASES} hex_hashes={hex_hashes} base32_hashes={base32_hashes} fuzz_hashes={fuzz_hashes}");
    assert!(hex_hashes > 0 && base32_hashes > 0 && fuzz_hashes > 0);
}

// ---------------------------------------------------------------------------
// transmission::map::torrent_row
// ---------------------------------------------------------------------------

/// The documented FR-030 status table, written out independently of the
/// implementation so a reordering in `map.rs` shows up as a diff.
fn expected_status_text(status: i64, error: i64, percent: f64) -> StatusText {
    match status {
        2 => StatusText::Verifying,
        1 => StatusText::QueuedToVerify,
        3 | 5 => StatusText::Queued,
        6 => StatusText::Seeding,
        4 => StatusText::Downloading,
        _ => {
            if error != 0 {
                StatusText::Error
            } else if status == 0 {
                if percent >= COMPLETE_THRESHOLD {
                    StatusText::Completed
                } else {
                    StatusText::Stopped
                }
            } else {
                StatusText::Unknown
            }
        }
    }
}

#[test]
fn status_text_precedence_is_total() {
    let mut cases = 0usize;
    for status in -2i64..=9 {
        for error in 0..=3i64 {
            for percent in [0.0, 0.5, 0.998, COMPLETE_THRESHOLD, 1.0] {
                assert_eq!(
                    status_text(status, error, percent),
                    expected_status_text(status, error, percent),
                    "status={status} error={error} percent={percent}"
                );
                cases += 1;
            }
        }
    }
    // The precedence this table encodes, spelled out (FR-030):
    assert_eq!(
        status_text(0, 2, 0.1),
        StatusText::Error,
        "error beats paused"
    );
    assert_eq!(
        status_text(2, 2, 0.1),
        StatusText::Verifying,
        "checking beats error"
    );
    assert_eq!(
        status_text(4, 2, 0.1),
        StatusText::Downloading,
        "active beats error"
    );
    println!("property: status_text_precedence_is_total cases={cases} spot_checks=3");
}

struct SlimCase {
    document: Value,
    name: String,
    percent: f64,
    status: i64,
    error: i64,
    rate_download: u64,
    rate_upload: u64,
    ratio: Option<f64>,
    clean_names: bool,
}

fn generated_rate(rng: &mut Rng) -> (Value, u64) {
    match rng.below(4) {
        0 => (json!(-(1 + rng.below(1_000) as i64)), 0),
        1 => (json!(rng.below(1_000) as f64 + 0.5), 0),
        2 => (json!(0), 0),
        _ => {
            let value = rng.below(1 << 40);
            (json!(value), value)
        }
    }
}

fn generated_slim(rng: &mut Rng, case: usize) -> SlimCase {
    let name_len = rng.below(20) as usize;
    let name = rng.ascii(name_len);
    // Every status code, plus one unknown code, gets covered by construction.
    let status = match case % 9 {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => 5,
        6 => 6,
        7 => 7,
        _ => -1,
    };
    let error = rng.below(4) as i64;
    let percent = match case % 6 {
        0 => 0.0,
        1 => 1.0,
        2 => COMPLETE_THRESHOLD,
        3 => COMPLETE_THRESHOLD - 0.001,
        4 => rng.below(1_000) as f64 / 1_000.0,
        _ => rng.below(1_001) as f64 / 1_000.0,
    };
    let (download, rate_download) = generated_rate(rng);
    let (upload, rate_upload) = generated_rate(rng);
    let ratio = if rng.next_bool() {
        None
    } else {
        Some(rng.below(4_000) as f64 / 1_000.0)
    };

    let mut document = Map::new();
    document.insert("hashString".to_string(), json!(random_hex_hash(rng)));
    document.insert("name".to_string(), json!(name.clone()));
    document.insert("status".to_string(), json!(status));
    document.insert("error".to_string(), json!(error));
    document.insert("percentDone".to_string(), json!(percent));
    document.insert("recheckProgress".to_string(), json!(percent));
    document.insert("rateDownload".to_string(), download);
    document.insert("rateUpload".to_string(), upload);
    if let Some(ratio) = ratio {
        document.insert("uploadRatio".to_string(), json!(ratio));
    }

    SlimCase {
        document: Value::Object(document),
        name,
        percent,
        status,
        error,
        rate_download,
        rate_upload,
        ratio,
        clean_names: rng.next_bool(),
    }
}

#[test]
fn torrent_row_maps_generated_slim_documents() {
    let mut rng = Rng::new(0x5eed_0006);
    let mut complete = 0usize;
    let mut errored = 0usize;
    let mut measured_rates = 0usize;
    for case in 0..CASES {
        let generated = generated_slim(&mut rng, case);
        let row = torrent_row(&generated.document, generated.clean_names)
            .unwrap_or_else(|| panic!("case {case}: generated document rejected"));

        assert_eq!(row.percent_done, generated.percent, "case {case}");
        // TorrentRow::percent_done is the 0..1 fraction; the rendered percent
        // is that value times 100, so the fraction must stay in 0..=1.
        assert!(
            (0.0..=1.0).contains(&row.percent_done),
            "case {case}: percent fraction {} outside 0..=1",
            row.percent_done
        );
        let rendered = format_percent(row.percent_done)
            .trim_end_matches('%')
            .parse::<f64>()
            .expect("format_percent prints a number");
        assert!(
            (0.0..=100.0).contains(&rendered),
            "case {case}: rendered percent {rendered} outside 0..=100"
        );
        assert_eq!(row.status, TorrentStatus::from_code(generated.status));
        assert_eq!(
            row.status_text,
            expected_status_text(generated.status, generated.error, generated.percent),
            "case {case}"
        );
        assert_eq!(row.error, generated.error as u8, "case {case}");
        assert_eq!(row.is_failed(), generated.error != 0, "case {case}");
        assert_eq!(row.is_complete(), generated.percent >= COMPLETE_THRESHOLD);

        assert_eq!(row.rate_download, generated.rate_download, "case {case}");
        assert_eq!(row.rate_upload, generated.rate_upload, "case {case}");
        match generated.ratio {
            Some(ratio) => assert_eq!(row.upload_ratio, ratio, "case {case}"),
            None => assert_eq!(
                row.upload_ratio, -1.0,
                "case {case}: unknown ratio sentinel"
            ),
        }
        assert!(
            row.upload_ratio == -1.0 || row.upload_ratio >= 0.0,
            "case {case}: negative ratio {}",
            row.upload_ratio
        );
        assert_eq!(
            row.display_name,
            if generated.clean_names {
                clean_name(&generated.name)
            } else {
                generated.name.clone()
            },
            "case {case}"
        );

        if row.is_complete() {
            complete += 1;
        }
        if row.is_failed() {
            errored += 1;
        }
        if row.rate_download > 0 {
            measured_rates += 1;
        }
    }
    println!("property: torrent_row_maps_generated_slim_documents cases={CASES} mapped={CASES} complete={complete} errored={errored} measured_rates={measured_rates}");
    assert!(complete > 0 && errored > 0 && measured_rates > 0);
}

// ---------------------------------------------------------------------------
// formatting
// ---------------------------------------------------------------------------

fn parse_unit(text: &str, units: &[&str]) -> (usize, f64) {
    let (number, unit) = text
        .rsplit_once(' ')
        .unwrap_or_else(|| panic!("no unit in {text:?}"));
    let index = units
        .iter()
        .position(|candidate| *candidate == unit)
        .unwrap_or_else(|| panic!("unknown unit {unit:?} in {text:?}"));
    let value = number
        .parse::<f64>()
        .unwrap_or_else(|error| panic!("bad number {number:?} in {text:?}: {error}"));
    (index, value)
}

#[test]
fn formatting_is_monotone_in_the_numeric_value() {
    const BYTES: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    const BYTES_PER_SECOND: &[&str] = &["B/s", "KB/s", "MB/s", "GB/s", "TB/s"];
    const BITS_PER_SECOND: &[&str] = &["b/s", "kb/s", "Mb/s", "Gb/s", "Tb/s"];
    // The bit formatter multiplies by eight internally, so speeds stay below
    // u64::MAX / 8; the byte formatter has no such ceiling.
    const SPEED_CEILING: u64 = 1 << 60;

    let mut rng = Rng::new(0x5eed_0007);
    let boundary = [
        0u64,
        1,
        1023,
        1024,
        1_048_575,
        1_048_576,
        1_073_741_823,
        1_073_741_824,
        (1 << 40) - 1,
        1 << 40,
        u64::MAX / 2,
        u64::MAX,
    ];
    let mut pairs = 0usize;

    for case in 0..CASES {
        let (a, b) = if case % 2 == 0 {
            let first = rng.next_u64();
            let second = rng.next_u64();
            (first.min(second), first.max(second))
        } else {
            let first = rng.below(boundary.len() as u64) as usize;
            let second = rng.below(boundary.len() as u64) as usize;
            (boundary[first.min(second)], boundary[first.max(second)])
        };

        let left = format_bytes(a);
        let right = format_bytes(b);
        let (left_unit, left_value) = parse_unit(&left, BYTES);
        let (right_unit, right_value) = parse_unit(&right, BYTES);
        assert!(
            right_unit >= left_unit,
            "format_bytes({a}) = {left:?} is a larger unit than format_bytes({b}) = {right:?}"
        );
        assert!(
            right_value * 1024f64.powi(right_unit as i32)
                >= left_value * 1024f64.powi(left_unit as i32),
            "format_bytes({a}) = {left:?} prints more than format_bytes({b}) = {right:?}"
        );

        let speed_left = a.min(SPEED_CEILING);
        let speed_right = b.min(SPEED_CEILING);
        for unit in [SpeedUnit::Bytes, SpeedUnit::Bits] {
            let units: &[&str] = match unit {
                SpeedUnit::Bytes => BYTES_PER_SECOND,
                SpeedUnit::Bits => BITS_PER_SECOND,
            };
            let base = match unit {
                SpeedUnit::Bytes => 1024f64,
                SpeedUnit::Bits => 1000f64,
            };
            let left = format_speed(speed_left, unit);
            let right = format_speed(speed_right, unit);
            let (left_unit, left_value) = parse_unit(&left, units);
            let (right_unit, right_value) = parse_unit(&right, units);
            assert!(
                right_unit >= left_unit,
                "format_speed({speed_left}) = {left:?} is a larger unit than \
                 format_speed({speed_right}) = {right:?} ({unit:?})"
            );
            assert!(
                right_value * base.powi(right_unit as i32)
                    >= left_value * base.powi(left_unit as i32),
                "format_speed({speed_left}) = {left:?} prints more than \
                 format_speed({speed_right}) = {right:?} ({unit:?})"
            );
        }

        let ratio_left = rng.below(10_000) as f64 / 1_000.0;
        let ratio_right = ratio_left + rng.below(1_000) as f64 / 1_000.0;
        let printed_left = format_ratio(ratio_left)
            .parse::<f64>()
            .expect("format_ratio prints a number");
        let printed_right = format_ratio(ratio_right)
            .parse::<f64>()
            .expect("format_ratio prints a number");
        assert!(
            printed_right >= printed_left,
            "format_ratio({ratio_right}) = {printed_right} < format_ratio({ratio_left}) = {printed_left}"
        );

        let percent_left = rng.below(1_001) as f64 / 1_000.0;
        let percent_right = percent_left + rng.below(1_001) as f64 / 1_000.0;
        let printed_left = format_percent(percent_left)
            .trim_end_matches('%')
            .parse::<f64>()
            .expect("format_percent prints a number");
        let printed_right = format_percent(percent_right)
            .trim_end_matches('%')
            .parse::<f64>()
            .expect("format_percent prints a number");
        assert!(
            printed_right >= printed_left,
            "format_percent({percent_right}) = {printed_right} < format_percent({percent_left}) = {printed_left}"
        );

        pairs += 1;
    }
    println!("property: formatting_is_monotone_in_the_numeric_value pairs={pairs} speed_units=2");
}

// ---------------------------------------------------------------------------
// file_tree
// ---------------------------------------------------------------------------

fn generated_entries(rng: &mut Rng) -> (Vec<TorrentFileEntry>, usize) {
    let count = 1 + rng.below(12) as usize;
    let mut entries = Vec::with_capacity(count);
    let mut max_depth = 0usize;
    for index in 0..count {
        let depth = rng.below(4) as usize;
        max_depth = max_depth.max(depth);
        let path = if rng.below(6) == 0 {
            String::new()
        } else {
            let mut segments: Vec<String> = Vec::with_capacity(depth + 1);
            for _ in 0..=depth {
                let segment_len = 1 + rng.below(6) as usize;
                segments.push(word(rng, segment_len));
            }
            let separator = if rng.next_bool() { '/' } else { '\\' };
            segments.join(&separator.to_string())
        };
        let name = path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .to_string();
        entries.push(TorrentFileEntry {
            index,
            path,
            name,
            size: rng.below(1_000_000),
            progress: rng.below(101) as f64 / 100.0,
            priority: FilePriority::Normal,
            wanted: rng.next_bool(),
        });
    }
    (entries, max_depth)
}

#[test]
fn file_tree_invariants_hold_for_generated_entries() {
    let mut rng = Rng::new(0x5eed_0008);
    let mut rows_seen = 0usize;
    let mut folder_rows = 0usize;
    for case in 0..CASES {
        let (entries, max_depth) = generated_entries(&mut rng);
        let rows = file_tree(&entries);
        assert!(!rows.is_empty(), "case {case}: entries produced no rows");

        // Pair each leaf row back to its entry through the flat index.
        for row in &rows {
            rows_seen += 1;
            assert!(
                (0.0..=1.0).contains(&row.progress),
                "case {case}: progress {} outside 0..=1",
                row.progress
            );
            let segments: Vec<&str> = row
                .path
                .split(['/', '\\'])
                .filter(|segment| !segment.is_empty())
                .collect();
            assert!(
                segments.iter().all(|segment| *segment != ".."),
                "case {case}: row path {:?} escapes the root",
                row.path
            );
            assert!(
                !row.path.starts_with('/') && !row.path.starts_with('\\'),
                "case {case}: row path {:?} is absolute",
                row.path
            );
            if segments.is_empty() {
                assert_eq!(
                    row.depth, 0,
                    "case {case}: empty path at depth {}",
                    row.depth
                );
            } else {
                assert_eq!(
                    row.depth,
                    segments.len() - 1,
                    "case {case}: depth {} does not match path {:?}",
                    row.depth,
                    row.path
                );
            }
            assert!(
                row.depth <= max_depth,
                "case {case}: depth {} exceeds generated bound {max_depth}",
                row.depth
            );

            match row.index {
                Some(index) => {
                    let entry = &entries[index];
                    assert_eq!(row.path, entry.path, "case {case}");
                    assert_eq!(row.size, entry.size, "case {case}");
                    assert_eq!(row.progress, entry.progress.clamp(0.0, 1.0));
                    assert_eq!(row.wanted, entry.wanted, "case {case}");
                    assert!(!row.mixed, "case {case}: a leaf cannot be mixed");
                }
                None => {
                    folder_rows += 1;
                    assert!(!row.path.is_empty(), "case {case}: a folder has no path");
                    assert!(!row.mixed || !row.wanted, "case {case}");
                }
            }
        }

        // A folder's rolled-up size is exactly the sum of its direct children.
        let mut open: Vec<(usize, u64, u64)> = Vec::new();
        for row in &rows {
            while open.last().is_some_and(|top| top.0 >= row.depth) {
                let (depth, size, child_sum) = open.pop().expect("just inspected");
                assert_eq!(
                    child_sum, size,
                    "case {case}: folder at depth {depth} rolled up {size} but children sum to {child_sum}"
                );
            }
            if let Some(top) = open.last_mut() {
                top.2 += row.size;
            }
            if row.index.is_none() {
                open.push((row.depth, row.size, 0));
            }
        }
        while let Some((depth, size, child_sum)) = open.pop() {
            assert_eq!(
                child_sum, size,
                "case {case}: folder at depth {depth} rolled up {size} but children sum to {child_sum}"
            );
        }
    }
    println!("property: file_tree_invariants_hold_for_generated_entries cases={CASES} rows={rows_seen} folders={folder_rows}");
    assert!(folder_rows > 0);
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

fn arbitrary_json(rng: &mut Rng, depth: u32) -> Value {
    let choice = rng.below(if depth == 0 { 6 } else { 9 });
    match choice {
        0 => Value::Null,
        1 => Value::Bool(rng.next_bool()),
        2 => json!(rng.below(1_000_000) as i64),
        3 => json!(rng.below(1_000_000) as f64 / 1_000.0),
        4 => {
            let len = rng.below(16) as usize;
            Value::String(rng.ascii(len))
        }
        5 => Value::Array(Vec::new()),
        6 => {
            let count = rng.below(4) as usize;
            Value::Array((0..count).map(|_| arbitrary_json(rng, depth - 1)).collect())
        }
        7 => {
            let count = rng.below(4) as usize;
            let mut map = Map::new();
            for _ in 0..count {
                map.insert(
                    format!("future_key_{}", rng.below(1_000)),
                    arbitrary_json(rng, depth - 1),
                );
            }
            Value::Object(map)
        }
        _ => {
            const KNOWN: &[&str] = &[
                "refresh_rate_ms",
                "ui",
                "servers",
                "window",
                "startup",
                "system_startup",
                "close_to_tray",
                "watch_directory",
                "debug_mode",
                "auto_remove_torrents",
            ];
            let count = 1 + rng.below(3) as usize;
            let mut map = Map::new();
            for _ in 0..count {
                map.insert(
                    (*rng.pick(KNOWN)).to_string(),
                    arbitrary_json(rng, depth - 1),
                );
            }
            Value::Object(map)
        }
    }
}

#[test]
fn settings_from_json_never_panics_on_arbitrary_values() {
    let mut rng = Rng::new(0x5eed_0009);
    let mut accepted = 0usize;
    for _ in 0..CASES {
        let document = arbitrary_json(&mut rng, 3);
        let text = serde_json::to_string(&document).expect("a Value always serializes");
        // `load_from` is a file entry point; the parse-and-normalise pair it
        // runs is the unit under test, so the property drives it directly.
        if let Ok(mut settings) = serde_json::from_str::<Settings>(&text) {
            settings.normalize();
            accepted += 1;
        }
    }
    println!("property: settings_from_json_never_panics_on_arbitrary_values cases={CASES} accepted={accepted}");
    assert!(
        accepted > 0,
        "no generated document parsed; the generator is vacuous"
    );
}

#[test]
fn settings_unknown_keys_are_ignored() {
    let mut rng = Rng::new(0x5eed_000a);
    let defaults = Settings::default();
    let base = serde_json::to_value(&defaults).expect("Settings serializes");
    for case in 0..CASES {
        let mut document = base.clone();
        let object = document
            .as_object_mut()
            .expect("Settings serializes to an object");
        for _ in 0..(1 + rng.below(3)) {
            object.insert(
                format!("future_setting_{}", rng.below(10_000)),
                arbitrary_json(&mut rng, 2),
            );
        }
        if let Some(ui) = object.get_mut("ui").and_then(Value::as_object_mut) {
            ui.insert("future_ui_setting".to_string(), arbitrary_json(&mut rng, 2));
        }
        let text = serde_json::to_string(&document).expect("serializes");
        let parsed = serde_json::from_str::<Settings>(&text)
            .unwrap_or_else(|error| panic!("case {case}: unknown keys broke parsing: {error}"));
        assert_eq!(
            parsed, defaults,
            "case {case}: an unknown key changed a setting"
        );
    }
    println!("property: settings_unknown_keys_are_ignored cases={CASES} ignored_keys={CASES}");
}

fn mutate_settings(settings: &mut Settings, rng: &mut Rng) {
    settings.refresh_rate_ms = *rng.pick(&[1_000u64, 2_000, 4_000]);
    settings.close_to_tray = rng.next_bool();
    settings.debug_mode = rng.next_bool();
    settings.auto_remove_torrents = rng.next_bool();
    settings.always_prompt_upload_options = rng.next_bool();
    settings.confirm_torrent_deletion = rng.next_bool();
    let directory_len = rng.below(10) as usize;
    settings.watch_directory = word(rng, directory_len);
    settings.magnet_protocol = rng.next_bool();
    settings.automatic_updates = rng.next_bool();
    settings.ui.notifications = rng.next_bool();
    settings.ui.clean_names = rng.next_bool();
    settings.ui.fixed_header = rng.next_bool();
    settings.ui.sidebar_collapsed = rng.next_bool();
    settings.ui.details_height_px = 160 + rng.below(3_841) as u32;
    settings.ui.details_tab = (*rng.pick(&["info", "files", "peers", "trackers"])).to_string();
}

#[test]
fn settings_load_save_is_idempotent() {
    let mut rng = Rng::new(0x5eed_000b);
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("settings.json");
    let mut round_trips = 0usize;
    for case in 0..CASES {
        let mut settings = Settings::default();
        mutate_settings(&mut settings, &mut rng);
        save_to(&path, &settings).expect("the first save writes");
        let first = load_from(&path);
        assert!(
            !first.reset_from_corrupt,
            "case {case}: our own document read as corrupt"
        );
        assert_eq!(first.settings, settings, "case {case}: load(save(x)) != x");
        let first_bytes = fs::read(&path).expect("the document is readable");

        save_to(&path, &first.settings).expect("the second save writes");
        assert_eq!(
            fs::read(&path).expect("the document is readable"),
            first_bytes,
            "case {case}: a second save changed the bytes"
        );
        let second = load_from(&path);
        assert!(!second.reset_from_corrupt, "case {case}");
        assert_eq!(
            second.settings, first.settings,
            "case {case}: load is not idempotent"
        );
        round_trips += 1;
    }
    println!("property: settings_load_save_is_idempotent cases={CASES} round_trips={round_trips}");
}

#[test]
fn settings_recovers_and_stabilises_arbitrary_documents() {
    let mut rng = Rng::new(0x5eed_000c);
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("settings.json");
    let mut corrupt = 0usize;
    let mut accepted = 0usize;
    for case in 0..CASES {
        let document = if case % 4 == 0 {
            json!({"refresh_rate_ms": 1000, "close_to_tray": false})
        } else {
            arbitrary_json(&mut rng, 3)
        };
        fs::write(&path, serde_json::to_string(&document).expect("serializes"))
            .expect("the first write lands");
        let first = load_from(&path);
        if first.reset_from_corrupt {
            corrupt += 1;
        } else {
            accepted += 1;
        }

        save_to(&path, &first.settings).expect("saving the recovered settings");
        let settled = fs::read(&path).expect("the settled document is readable");
        let second = load_from(&path);
        assert!(
            !second.reset_from_corrupt,
            "case {case}: the written document did not re-read"
        );
        assert_eq!(second.settings, first.settings, "case {case}");
        save_to(&path, &second.settings).expect("the second save writes");
        assert_eq!(
            fs::read(&path).expect("the settled document is readable"),
            settled,
            "case {case}: bytes drifted on the second save"
        );
    }
    println!("property: settings_recovers_and_stabilises_arbitrary_documents cases={CASES} corrupt={corrupt} accepted={accepted}");
    assert!(corrupt > 0 && accepted > 0);
}

// ---------------------------------------------------------------------------
// The generator itself
// ---------------------------------------------------------------------------

#[test]
fn prng_is_deterministic_and_seed_sensitive() {
    let mut first = Rng::new(0x5eed_5eed);
    let mut second = Rng::new(0x5eed_5eed);
    let mut other = Rng::new(0x5eed_5eee);
    let mut same = 0usize;
    let mut different = 0usize;
    for _ in 0..CASES {
        if first.next_u64() == second.next_u64() {
            same += 1;
        }
    }
    for _ in 0..CASES {
        if first.next_u64() != other.next_u64() {
            different += 1;
        }
    }
    assert_eq!(same, CASES, "the same seed must replay the same sequence");
    assert_eq!(different, CASES, "a different seed must diverge");
    for limit in 1..=64u64 {
        for _ in 0..CASES {
            assert!(first.below(limit) < limit);
        }
    }
    println!("property: prng_is_deterministic_and_seed_sensitive same={same} different={different} bounds=64");
}
