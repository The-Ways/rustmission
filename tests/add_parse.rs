//! Local metainfo parsing and the add request (T058; FR-075, FR-077, FR-082).
//!
//! Nothing here touches the network: the dialog has to show a torrent's name,
//! hash, size, trackers and files before the user decides to upload it.

use rustmission::domain::magnet::{link_kind, parse_magnet, LinkKind};
use rustmission::domain::metainfo::{
    decode_metainfo_base64, encode_metainfo_base64, is_torrent_bytes, parse_torrent_bytes,
    FilePriority, TorrentFileEntry, INVALID_METAINFO,
};
use rustmission::transmission::fetch::{classify, display_url, FetchOutcome};
use rustmission::transmission::map::{
    add_follow_up, add_metainfo_request, add_request, added_torrent_id, duplicate_torrent,
    is_duplicate, is_fetch_failure, unwanted_indexes, AddRequest,
};
use rustmission::transmission::types::{TorrentSource, UploadOptions};
use serde_json::{json, Value};

/// A single-file .torrent whose info dict is in bencode key order.
const SINGLE_FILE: &[u8] = b"d8:announce13:http://t.co/a4:infod6:lengthi1024e4:name4:testee";

/// A two-file .torrent with a nested directory in one path.
const TWO_FILES: &[u8] =
    b"d8:announce13:http://t.co/a4:infod5:filesld6:lengthi100e4:pathl1:a1:beee4:name4:testee";

/// The info hash of SINGLE_FILE.
const SINGLE_HASH: &str = "9adc798c9d4a42581adc95ea8abff3f8d2b4b409";

#[test]
fn a_magnet_yields_name_hash_and_trackers() {
    let link = concat!(
        "magnet:?xt=urn:btih:9ADC798C9D4A42581ADC95EA8ABFF3F8D2B4B409",
        "&dn=My%20Torrent",
        "&tr=http%3A%2F%2Ft.co%2Fa",
        "&tr=udp%3A%2F%2Ftracker.example.com%3A1337",
    );
    let view = parse_magnet(link).expect("a magnet link parses");
    assert_eq!(view.display_name, "My Torrent");
    assert_eq!(view.info_hash, SINGLE_HASH);
    assert_eq!(
        view.announce_urls,
        vec!["http://t.co/a", "udp://tracker.example.com:1337"]
    );
    // A magnet carries no size and no file list; the daemon only learns those
    // once it has fetched the metadata.
    assert_eq!(view.total_size, 0);
    assert!(view.files.is_empty());
}

#[test]
fn a_base32_magnet_hash_is_converted_to_hex() {
    let link = "magnet:?xt=urn:btih:TLOHTDE5JJBFQGW4SXVIVP7T7DJLJNAJ";
    let view = parse_magnet(link).expect("a base32 magnet parses");
    assert_eq!(view.info_hash, SINGLE_HASH);
}

#[test]
fn a_magnet_without_a_name_still_parses() {
    let view = parse_magnet("magnet:?xt=urn:btih:TLOHTDE5JJBFQGW4SXVIVP7T7DJLJNAJ")
        .expect("a nameless magnet parses");
    assert_eq!(view.display_name, "");
}

#[test]
fn torrent_bytes_yield_the_whole_summary() {
    let view = parse_torrent_bytes(SINGLE_FILE).expect("a single-file torrent parses");
    assert_eq!(view.display_name, "test");
    assert_eq!(view.info_hash, SINGLE_HASH);
    assert_eq!(view.total_size, 1024);
    assert_eq!(view.announce_urls, vec!["http://t.co/a"]);
    assert_eq!(view.files.len(), 1);
    assert_eq!(view.files[0].index, 0);
    assert_eq!(view.files[0].path, "test");
    assert_eq!(view.files[0].size, 1024);
}

#[test]
fn a_multi_file_torrent_yields_a_file_tree_with_indexes() {
    let view = parse_torrent_bytes(TWO_FILES).expect("a multi-file torrent parses");
    assert_eq!(view.display_name, "test");
    assert_eq!(view.total_size, 100);
    assert_eq!(view.files.len(), 1);
    assert_eq!(view.files[0].index, 0);
    assert_eq!(view.files[0].path, "a/b");
    // The name is the last path segment, which is what the tree shows.
    assert_eq!(view.files[0].name, "b");
}

#[test]
fn bytes_that_are_not_bencoded_are_rejected() {
    assert_eq!(
        parse_torrent_bytes(b"not a torrent").unwrap_err(),
        INVALID_METAINFO
    );
}

#[test]
fn bencoded_bytes_without_an_info_dict_are_rejected() {
    assert_eq!(
        parse_torrent_bytes(b"d8:announce13:http://t.co/aee").unwrap_err(),
        INVALID_METAINFO
    );
}

#[test]
fn unchecked_files_map_to_their_indexes() {
    let mut files: Vec<TorrentFileEntry> = (0..4)
        .map(|index| TorrentFileEntry {
            index,
            path: format!("dir/file{index}"),
            name: format!("file{index}"),
            size: 10,
            progress: 0.0,
            priority: FilePriority::Normal,
            wanted: true,
        })
        .collect();
    files[1].wanted = false;
    files[3].wanted = false;
    // The dialog sends the flat index of each unchecked leaf, in file order.
    assert_eq!(unwanted_indexes(&files), vec![1, 3]);
    for file in &mut files {
        file.wanted = true;
    }
    assert!(unwanted_indexes(&files).is_empty());
}

#[test]
fn a_magnet_add_sends_filename_and_never_a_metainfo_blob() {
    let source = TorrentSource::Magnet("magnet:?xt=urn:btih:abc".to_string());
    let request = add_request(&source, &UploadOptions::default());
    assert_eq!(request.method, "torrent-add");
    assert_eq!(
        request.arguments["filename"],
        json!("magnet:?xt=urn:btih:abc")
    );
    assert!(request.arguments.get("metainfo").is_none());
    // Starting immediately is the default, so paused is explicitly false.
    assert_eq!(request.arguments["paused"], json!(false));
    assert!(request.follow_up.is_none());
}

#[test]
fn a_url_add_travels_as_a_filename_too() {
    let source = TorrentSource::Url("https://example.com/a.torrent".to_string());
    let request = add_request(&source, &UploadOptions::default());
    assert_eq!(
        request.arguments["filename"],
        json!("https://example.com/a.torrent")
    );
}

#[test]
fn a_file_add_sends_base64_metainfo() {
    let source = TorrentSource::File {
        path: std::path::PathBuf::from("/tmp/a.torrent"),
        metainfo_base64: "ZDE6ZQ==".to_string(),
    };
    let request = add_request(&source, &UploadOptions::default());
    assert_eq!(request.arguments["metainfo"], json!("ZDE6ZQ=="));
    assert!(request.arguments.get("filename").is_none());
}

#[test]
fn optional_arguments_are_only_present_when_they_were_set() {
    let source = TorrentSource::Magnet("magnet:?xt=urn:btih:abc".to_string());

    let bare = add_request(&source, &UploadOptions::default());
    assert!(bare.arguments.get("download-dir").is_none());
    assert!(bare.arguments.get("labels").is_none());
    assert!(bare.arguments.get("files-unwanted").is_none());

    let full = add_request(
        &source,
        &UploadOptions {
            location: Some("/downloads".to_string()),
            label: Some("linux".to_string()),
            start_torrent: false,
            unwanted_indexes: vec![2, 5],
            ..UploadOptions::default()
        },
    );
    assert_eq!(full.arguments["download-dir"], json!("/downloads"));
    assert_eq!(full.arguments["labels"], json!(["linux"]));
    assert_eq!(full.arguments["paused"], json!(true));
    assert_eq!(full.arguments["files-unwanted"], json!([2, 5]));
}

#[test]
fn an_empty_location_or_label_is_left_out_entirely() {
    let source = TorrentSource::Magnet("magnet:?xt=urn:btih:abc".to_string());
    let request = add_request(
        &source,
        &UploadOptions {
            location: Some(String::new()),
            label: Some(String::new()),
            ..UploadOptions::default()
        },
    );
    assert!(request.arguments.get("download-dir").is_none());
    assert!(request.arguments.get("labels").is_none());
}

#[test]
fn the_follow_up_carries_both_sequential_spellings_and_both_limit_pairs() {
    let options = UploadOptions {
        sequential: true,
        peer_limit: Some(50),
        download_limit_kbps: Some(100),
        upload_limit_kbps: Some(20),
        ..UploadOptions::default()
    };
    let follow_up = add_follow_up(&options).expect("the options need a follow-up");
    assert_eq!(follow_up["peer-limit"], json!(50));
    assert_eq!(follow_up["sequentialDownload"], json!(true));
    assert_eq!(follow_up["sequential_download"], json!(true));
    assert_eq!(follow_up["downloadLimit"], json!(100));
    assert_eq!(follow_up["downloadLimited"], json!(true));
    assert_eq!(follow_up["uploadLimit"], json!(20));
    assert_eq!(follow_up["uploadLimited"], json!(true));
}

#[test]
fn no_follow_up_option_means_no_follow_up_request() {
    assert!(add_follow_up(&UploadOptions::default()).is_none());
    // start_torrent and the file tree travel on the add itself.
    let options = UploadOptions {
        start_torrent: false,
        unwanted_indexes: vec![1],
        ..UploadOptions::default()
    };
    assert!(add_follow_up(&options).is_none());
}

#[test]
fn the_added_id_is_read_from_either_spelling() {
    let dashed: Value = json!({"torrent-added": {"id": 42, "hashString": "abc"}});
    let underscored: Value = json!({"torrent_added": {"id": 7, "hashString": "abc"}});
    assert_eq!(added_torrent_id(&dashed), Some(42));
    assert_eq!(added_torrent_id(&underscored), Some(7));
    assert_eq!(added_torrent_id(&json!({})), None);
    assert_eq!(added_torrent_id(&json!({"torrent-added": {}})), None);
}

#[test]
fn an_add_request_never_asks_for_a_rename_or_a_hash_skip() {
    let source = TorrentSource::Magnet("magnet:?xt=urn:btih:abc".to_string());
    let request: AddRequest = add_request(&source, &UploadOptions::default());
    let arguments = request.arguments.as_object().expect("an object");
    for forbidden in ["name", "paused-false", "skip-hash-check", "priority-low"] {
        assert!(
            !arguments.contains_key(forbidden),
            "{forbidden} must not be sent"
        );
    }
    // Only the documented keys are ever present.
    for key in arguments.keys() {
        assert!(
            [
                "filename",
                "metainfo",
                "download-dir",
                "labels",
                "paused",
                "files-unwanted"
            ]
            .contains(&key.as_str()),
            "unexpected add argument {key}"
        );
    }
}

#[test]
fn a_duplicate_is_recognised_from_the_object_or_the_result() {
    // Transmission 4 answers "success" and puts a torrent-duplicate object in
    // the arguments, carrying the existing torrent's name and hash.
    let arguments = json!({
        "torrent-duplicate": { "id": 466, "name": "Foo", "hashString": "abc" }
    });
    assert!(is_duplicate("success", &arguments));
    assert_eq!(
        duplicate_torrent(&arguments),
        Some(("Foo".to_string(), "abc".to_string()))
    );
    // Older builds answered with a bare result and no object.
    assert!(is_duplicate("duplicate", &json!({})));
    assert!(is_duplicate("torrent-duplicate", &json!({})));
    // A fresh add is not a duplicate, whatever result spelling it uses.
    assert!(!is_duplicate(
        "success",
        &json!({ "torrent-added": { "id": 7 } })
    ));
    assert!(!is_duplicate("success", &json!({})));
    assert_eq!(duplicate_torrent(&json!({})), None);
}

#[test]
fn only_a_metadata_fetch_failure_asks_for_the_app_side_download() {
    assert!(is_fetch_failure(
        "gotMetadataFromURL: http error 0: No Response"
    ));
    assert!(!is_fetch_failure("invalid or corrupt torrent file"));
    assert!(!is_fetch_failure("success"));
    assert!(!is_fetch_failure(""));
}

#[test]
fn the_retry_request_sends_base64_metainfo_with_the_same_options() {
    let options = UploadOptions {
        location: Some("/data".to_string()),
        start_torrent: false,
        peer_limit: Some(50),
        ..UploadOptions::default()
    };
    let request = add_metainfo_request("ZDE6ZQ==", &options);
    assert_eq!(request.method, "torrent-add");
    assert_eq!(request.arguments["metainfo"], json!("ZDE6ZQ=="));
    assert!(request.arguments.get("filename").is_none());
    assert_eq!(request.arguments["download-dir"], json!("/data"));
    assert_eq!(request.arguments["paused"], json!(true));
    assert!(request.follow_up.is_some(), "the options still follow up");
}

#[test]
fn metainfo_base64_round_trips_and_torrents_are_sniffed() {
    let encoded = encode_metainfo_base64(SINGLE_FILE);
    assert_eq!(
        decode_metainfo_base64(&encoded).expect("decodes"),
        SINGLE_FILE
    );
    assert!(is_torrent_bytes(SINGLE_FILE));
    // The HTML page a link pointed at is not a torrent, and neither is a
    // bencoded document without an info dictionary.
    assert!(!is_torrent_bytes(
        b"<!DOCTYPE html><html><body>a topic</body></html>"
    ));
    assert!(!is_torrent_bytes(b"d8:announce13:http://t.co/aee"));

    assert_eq!(classify(SINGLE_FILE), FetchOutcome::Torrent(encoded));
    assert_eq!(
        classify(b"<html><body>a page</body></html>"),
        FetchOutcome::NotATorrent
    );
    assert_eq!(
        classify(b"  magnet:?xt=urn:btih:9adc798c9d4a42581adc95ea8abff3f8d2b4b409\n"),
        FetchOutcome::Magnet(
            "magnet:?xt=urn:btih:9adc798c9d4a42581adc95ea8abff3f8d2b4b409".to_string()
        )
    );
    assert_eq!(
        classify(b"MAGNET:?xt=urn:btih:9adc798c9d4a42581adc95ea8abff3f8d2b4b409"),
        FetchOutcome::Magnet(
            "MAGNET:?xt=urn:btih:9adc798c9d4a42581adc95ea8abff3f8d2b4b409".to_string()
        )
    );
    assert_eq!(
        classify(b"magnet:?xt=urn:btih:abc extra words"),
        FetchOutcome::NotATorrent
    );
    assert_eq!(classify(b"magnet:?"), FetchOutcome::NotATorrent);
    assert_eq!(
        classify("123456\u{1F600}tail".as_bytes()),
        FetchOutcome::NotATorrent
    );
    let oversized_magnet = format!("magnet:?xt={}", "a".repeat(70 * 1024));
    assert_eq!(
        classify(oversized_magnet.as_bytes()),
        FetchOutcome::NotATorrent
    );
}

#[test]
fn display_url_strips_query_secrets_fragments_and_credentials() {
    assert_eq!(
        display_url("http://cvault.home:9696/66/download?apikey=secret123&link=abc#frag"),
        "http://cvault.home:9696/66/download"
    );
    assert_eq!(
        display_url("https://alice:hunter2@tracker.example.org/get?passkey=xyz"),
        "https://tracker.example.org/get"
    );
    assert_eq!(
        display_url("http://alice:hunter2@bad host/get?apikey=secret"),
        "http://bad host/get"
    );
    assert_eq!(
        display_url("not-a-valid-url?apikey=secret"),
        "not-a-valid-url"
    );
}

#[test]
fn pasted_text_is_classified_before_any_rpc() {
    assert_eq!(link_kind("magnet:?xt=urn:btih:abc"), Some(LinkKind::Magnet));
    assert_eq!(
        link_kind("  https://example.com/a.torrent "),
        Some(LinkKind::Url)
    );
    assert_eq!(link_kind("ftp://example.com/a.torrent"), None);
    assert_eq!(link_kind("just some words"), None);
    assert_eq!(link_kind(""), None);
}
