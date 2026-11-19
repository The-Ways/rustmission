//! Settings document behaviour: defaults merge, unknown-key tolerance,
//! corrupt-document recovery, column layout persistence, and the guarantee
//! that no password ever reaches the document (FR-008, FR-100 - FR-103).

// Several tests build a document field by field so the assertion diff shows
// exactly which key drifted; the struct-literal form hides that in a wall of
// `..Default::default()`.
#![allow(clippy::field_reassign_with_default)]

use std::collections::BTreeMap;

mod common;

use rustmission::persist::secrets::{
    account as account_of_server, indexer_account, MemorySecretStore, SecretStore, SERVICE,
};
use rustmission::persist::settings::{
    load_from, normalize_base_url, save_to, Column, ColumnKey, IndexerProfile, ServerProfile,
    Settings, TrustedCertificate, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, MIN_WINDOW_HEIGHT,
    MIN_WINDOW_WIDTH,
};

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rustmission-settings-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn missing_document_yields_defaults() {
    let dir = temp_dir("missing");
    let outcome = load_from(&dir.join("settings.json"));
    assert!(!outcome.reset_from_corrupt);
    assert_eq!(outcome.settings.refresh_rate_ms, 2000);
    assert!(outcome.settings.servers.is_empty());
    assert_eq!(outcome.settings.window.width, DEFAULT_WINDOW_WIDTH);
    assert_eq!(outcome.settings.window.height, DEFAULT_WINDOW_HEIGHT);
    assert_eq!(outcome.settings.ui.details_height_px, 280);
    assert_eq!(
        outcome.settings.ui.theme,
        rustmission::persist::settings::Theme::System
    );
}

#[test]
fn partial_document_merges_with_defaults_and_ignores_unknown_keys() {
    let dir = temp_dir("partial");
    let path = dir.join("settings.json");
    std::fs::write(
        &path,
        r#"{
            "refresh_rate_ms": 1000,
            "close_to_tray": false,
            "a_key_from_the_future": { "nested": [1, 2, 3] },
            "ui": { "theme": "dark", "not_a_setting": true },
            "window": { "width": 900 }
        }"#,
    )
    .expect("write");

    let outcome = load_from(&path);
    assert!(!outcome.reset_from_corrupt);
    let settings = outcome.settings;
    assert_eq!(settings.refresh_rate_ms, 1000);
    assert!(!settings.close_to_tray);
    assert_eq!(
        settings.ui.theme,
        rustmission::persist::settings::Theme::Dark
    );
    // The unknown key is dropped rather than kept.
    assert_eq!(
        settings.ui.display_size,
        rustmission::persist::settings::DisplaySize::Normal
    );
    // Window bounds merge per field.
    assert_eq!(settings.window.width, 900);
    assert_eq!(settings.window.height, DEFAULT_WINDOW_HEIGHT);
}

#[test]
fn corrupt_document_is_preserved_as_backup_and_replaced_by_defaults() {
    let dir = temp_dir("corrupt");
    let path = dir.join("settings.json");
    std::fs::write(&path, "{ this is not json").expect("write");

    let outcome = load_from(&path);
    assert!(outcome.reset_from_corrupt);
    assert_eq!(outcome.settings.refresh_rate_ms, 2000);

    let backup = dir.join("settings.json.bak");
    assert!(backup.exists(), "the unparsable document must be preserved");
    assert_eq!(
        std::fs::read_to_string(&backup).expect("read backup"),
        "{ this is not json"
    );
}

#[test]
fn save_then_load_round_trips_the_document() {
    let dir = temp_dir("round-trip");
    let path = dir.join("settings.json");

    let mut settings = Settings::default();
    settings.debug_mode = true;
    settings.ui.sidebar_collapsed = true;
    settings.ui.details_height_px = 340;
    settings.servers.push(ServerProfile {
        name: "Home".to_string(),
        host: "10.0.0.2".to_string(),
        username: "admin".to_string(),
        is_default: true,
        ..ServerProfile::default()
    });
    save_to(&path, &settings).expect("save");

    let loaded = load_from(&path).settings;
    assert!(loaded.debug_mode);
    assert!(loaded.ui.sidebar_collapsed);
    assert_eq!(loaded.ui.details_height_px, 340);
    assert_eq!(loaded.servers.len(), 1);
    assert_eq!(loaded.servers[0].host, "10.0.0.2");
    assert!(loaded.servers[0].is_default);
}

#[test]
fn column_layout_and_widths_persist_per_server() {
    let dir = temp_dir("columns");
    let path = dir.join("settings.json");

    let mut widths = BTreeMap::new();
    widths.insert(ColumnKey::Name, 420u32);
    widths.insert(ColumnKey::Eta, 90u32);
    let mut profile = ServerProfile::default();
    profile.columns = vec![
        Column {
            name: ColumnKey::Name,
            enabled: true,
        },
        Column {
            name: ColumnKey::Progress,
            enabled: true,
        },
        Column {
            name: ColumnKey::Eta,
            enabled: true,
        },
    ];
    profile.column_widths = widths;
    profile.sort_key = Some(ColumnKey::Progress);
    profile.sort_desc = false;

    let mut settings = Settings::default();
    settings.servers.push(profile);
    save_to(&path, &settings).expect("save");

    let loaded = load_from(&path).settings;
    let profile = &loaded.servers[0];
    let enabled: Vec<ColumnKey> = profile
        .resolved_columns()
        .into_iter()
        .filter(|column| column.enabled)
        .map(|column| column.name)
        .collect();
    assert_eq!(
        enabled,
        vec![ColumnKey::Name, ColumnKey::Progress, ColumnKey::Eta]
    );
    assert_eq!(profile.column_width(ColumnKey::Name), Some(420));
    assert_eq!(profile.column_width(ColumnKey::Eta), Some(90));
    assert_eq!(profile.sort_key, Some(ColumnKey::Progress));
    assert!(!profile.sort_desc);
    // Columns the profile never mentioned stay in the document as disabled.
    assert!(profile
        .resolved_columns()
        .iter()
        .any(|column| column.name == ColumnKey::Size && !column.enabled));
}

#[test]
fn unknown_column_names_are_dropped_not_fatal() {
    let dir = temp_dir("bad-column");
    let path = dir.join("settings.json");
    std::fs::write(
        &path,
        r#"{
            "servers": [{
                "id": "11111111-1111-4111-8111-111111111111",
                "host": "127.0.0.1",
                "columns": [
                    { "name": "Name", "enabled": true },
                    { "name": "Column From The Future", "enabled": true }
                ]
            }]
        }"#,
    )
    .expect("write");

    let outcome = load_from(&path);
    assert!(
        !outcome.reset_from_corrupt,
        "an unknown column is not corruption"
    );
    let names: Vec<ColumnKey> = outcome.settings.servers[0]
        .resolved_columns()
        .into_iter()
        .filter(|column| column.enabled)
        .map(|column| column.name)
        .collect();
    assert_eq!(names, vec![ColumnKey::Name]);
}

#[test]
fn certificates_round_trip_without_any_secret() {
    let dir = temp_dir("certs");
    let path = dir.join("settings.json");

    let mut settings = Settings::default();
    settings.certificates.push(TrustedCertificate {
        fingerprint_sha256: "aa:bb".to_string(),
        pem_path: "certs/aa.pem".to_string(),
        subject: "CN=nas".to_string(),
        issuer: "CN=nas".to_string(),
        not_before: 0,
        not_after: 0,
        self_signed: true,
    });
    save_to(&path, &settings).expect("save");

    let raw = std::fs::read_to_string(&path).expect("read");
    assert!(!raw.contains("password"));
    assert!(!raw.contains("secret"));
    let loaded = load_from(&path).settings;
    assert_eq!(loaded.certificates.len(), 1);
    assert_eq!(loaded.certificates[0].fingerprint_sha256, "aa:bb");
    assert!(loaded.certificates[0].self_signed);
}

#[test]
fn the_serialized_document_never_contains_a_password_field() {
    let mut settings = Settings::default();
    settings.servers.push(ServerProfile {
        username: "admin".to_string(),
        host: "nas.local".to_string(),
        ..ServerProfile::default()
    });
    let json = serde_json::to_string(&settings).expect("serialize");
    assert!(
        !json.contains("password"),
        "the schema has no password field: {json}"
    );
    assert!(!json.contains("token"));
}

#[test]
fn secrets_live_in_the_keychain_under_the_server_account() {
    let store = MemorySecretStore::default();
    let id = "22222222-2222-4222-8222-222222222222";
    let account = account_of_server(id);
    assert_eq!(account, "server:22222222-2222-4222-8222-222222222222");
    assert_eq!(SERVICE, "rustmission");

    assert_eq!(store.get(&account), None);
    store.set(&account, "hunter2").expect("set");
    assert_eq!(store.get(&account), Some("hunter2".to_string()));
    store.delete(&account).expect("delete");
    assert_eq!(store.get(&account), None);
    // Deleting twice is not an error.
    store.delete(&account).expect("delete again");
}

#[test]
fn a_tracker_key_gets_its_own_account_namespace() {
    let store = MemorySecretStore::default();
    let id = "33333333-3333-4333-8333-333333333333";
    let account = indexer_account(id);
    assert_eq!(account, "indexer:33333333-3333-4333-8333-333333333333");
    assert_ne!(account, account_of_server(id), "the two namespaces differ");

    assert_eq!(store.get(&account), None);
    store.set(&account, "tracker-key").expect("set");
    assert_eq!(store.get(&account), Some("tracker-key".to_string()));
    // A server under the same id keeps its own entry.
    let server = account_of_server(id);
    store.set(&server, "hunter2").expect("set server");
    store.delete(&account).expect("delete");
    assert_eq!(store.get(&account), None);
    assert_eq!(store.get(&server), Some("hunter2".to_string()));
}

#[test]
fn window_bounds_are_clamped_to_the_documented_minimum() {
    let mut settings = Settings::default();
    settings.window.width = 100;
    settings.window.height = 100;
    settings.normalize();
    assert_eq!(settings.window.width, MIN_WINDOW_WIDTH);
    assert_eq!(settings.window.height, MIN_WINDOW_HEIGHT);

    settings.window.width = 4000;
    settings.window.height = 3000;
    settings.normalize();
    assert_eq!(settings.window.width, 4000, "a large window is not shrunk");
    assert_eq!(settings.window.height, 3000);
}

#[test]
fn refresh_rate_accepts_only_the_three_offered_choices() {
    for (input, expected) in [
        (1000u64, 1000u64),
        (2000, 2000),
        (4000, 4000),
        (1234, 2000),
        (0, 2000),
    ] {
        let mut settings = Settings::default();
        settings.refresh_rate_ms = input;
        settings.normalize();
        assert_eq!(settings.refresh_rate_ms, expected, "input {input}");
    }
}

#[test]
fn exactly_one_server_stays_default() {
    let mut settings = Settings::default();
    settings.servers.push(ServerProfile {
        name: "a".into(),
        is_default: true,
        ..Default::default()
    });
    settings.servers.push(ServerProfile {
        name: "b".into(),
        is_default: true,
        ..Default::default()
    });
    settings.normalize();
    assert!(settings.servers[0].is_default);
    assert!(!settings.servers[1].is_default);
}

#[test]
fn removing_a_server_forgets_it() {
    let mut settings = Settings::default();
    let id = "33333333-3333-4333-8333-333333333333".to_string();
    settings.servers.push(ServerProfile {
        id: id.clone(),
        ..Default::default()
    });
    assert!(settings.server(&id).is_some());
    settings.remove_server(&id);
    assert!(settings.server(&id).is_none());
    assert!(settings.servers.is_empty());
}

// ---------------------------------------------------------------------------
// Server profile operations (FR-007, FR-009, FR-010, FR-011, FR-013)
// ---------------------------------------------------------------------------

fn profile(name: &str) -> ServerProfile {
    ServerProfile {
        name: name.to_string(),
        ..ServerProfile::default()
    }
}

#[test]
fn profiles_can_be_created_renamed_reordered_and_removed() {
    let mut settings = Settings::default();
    let first = profile("first");
    let first_id = first.id.clone();
    rustmission::state::add_profile(&mut settings, first);
    rustmission::state::add_profile(&mut settings, profile("second"));
    assert_eq!(settings.servers.len(), 2);

    assert!(rustmission::state::rename_profile(
        &mut settings,
        &first_id,
        "  Home NAS  "
    ));
    assert_eq!(
        settings.server(&first_id).expect("profile").name,
        "Home NAS"
    );
    assert_eq!(
        settings.server(&first_id).expect("profile").display_name(),
        "Home NAS"
    );
    // A blank name falls back to the host-derived label.
    assert!(rustmission::state::rename_profile(
        &mut settings,
        &first_id,
        "   "
    ));
    assert!(settings
        .server(&first_id)
        .expect("profile")
        .display_name()
        .starts_with("Transmission @ "));
    assert!(rustmission::state::rename_profile(
        &mut settings,
        &first_id,
        "Home NAS"
    ));

    // Reordering keeps every profile, in the new order.
    assert!(rustmission::state::reorder_profile(&mut settings, 1, 0));
    assert_eq!(settings.servers[0].name, "second");
    assert_eq!(settings.servers[1].name, "Home NAS");
    assert!(!rustmission::state::reorder_profile(&mut settings, 5, 0));

    // Removal reports what it dropped.
    let removed = rustmission::state::remove_profile(&mut settings, &first_id).expect("removed");
    assert_eq!(removed.id, first_id);
    assert_eq!(settings.servers.len(), 1);
    assert!(rustmission::state::remove_profile(&mut settings, &first_id).is_none());
}

#[test]
fn marking_a_new_default_clears_the_previous_one() {
    let mut settings = Settings::default();
    let first = profile("first");
    let second = profile("second");
    let (first_id, second_id) = (first.id.clone(), second.id.clone());
    rustmission::state::add_profile(&mut settings, first);
    rustmission::state::add_profile(&mut settings, second);

    assert!(rustmission::state::set_default_profile(
        &mut settings,
        &first_id
    ));
    assert!(settings.servers[0].is_default);
    assert!(!settings.servers[1].is_default);
    assert_eq!(settings.default_server().expect("default").id, first_id);

    assert!(rustmission::state::set_default_profile(
        &mut settings,
        &second_id
    ));
    assert!(!settings.servers[0].is_default);
    assert!(settings.servers[1].is_default);
    assert_eq!(settings.servers.iter().filter(|s| s.is_default).count(), 1);

    assert!(!rustmission::state::set_default_profile(
        &mut settings,
        "no-such-id"
    ));
    assert_eq!(settings.servers.iter().filter(|s| s.is_default).count(), 1);
}

#[test]
fn last_used_is_recorded_and_drives_the_latest_startup_preference() {
    let mut settings = Settings::default();
    let first = profile("first");
    let second = profile("second");
    let (first_id, second_id) = (first.id.clone(), second.id.clone());
    rustmission::state::add_profile(&mut settings, first);
    rustmission::state::add_profile(&mut settings, second);

    assert!(rustmission::state::mark_profile_used(
        &mut settings,
        &first_id,
        1_700_000_000_000
    ));
    assert!(rustmission::state::mark_profile_used(
        &mut settings,
        &second_id,
        1_800_000_000_000
    ));
    assert_eq!(
        settings
            .server(&first_id)
            .expect("profile")
            .last_used_unix_ms,
        1_700_000_000_000
    );
    assert_eq!(settings.latest_server().expect("latest").id, second_id);
    assert!(!rustmission::state::mark_profile_used(
        &mut settings,
        "no-such-id",
        0
    ));

    settings.startup = rustmission::persist::settings::StartupMode::Latest;
    match rustmission::state::resolve_startup(&settings) {
        rustmission::state::StartupDecision::Connect(selected) => {
            assert_eq!(selected.id, second_id)
        }
        other => panic!("expected a connect decision, got {other:?}"),
    }
}

#[test]
fn removing_the_active_profile_forgets_its_certificate_and_pem() {
    common::hermetic_config();
    let mut settings = Settings::default();
    let mut victim = profile("victim");
    victim.is_default = true;
    victim.certificate_fingerprint = Some("aa:bb:cc".to_string());
    let id = victim.id.clone();
    rustmission::state::add_profile(&mut settings, victim);
    settings.certificates.push(TrustedCertificate {
        fingerprint_sha256: "aa:bb:cc".to_string(),
        pem_path: "certs/aa:bb:cc.pem".to_string(),
        subject: "CN=nas".to_string(),
        issuer: "CN=nas".to_string(),
        not_before: 0,
        not_after: 0,
        self_signed: true,
    });

    // The PEM the profile pointed at exists before the removal and is gone
    // after it. No real trust decision can carry this fingerprint (the
    // fingerprint is always 64 hex characters), so the file cannot collide
    // with one the application wrote.
    let pem = rustmission::persist::settings::certs_dir().join("aa:bb:cc.pem");
    std::fs::create_dir_all(pem.parent().expect("the PEM has a parent"))
        .expect("the certificate directory can be made");
    std::fs::write(&pem, "test certificate").expect("the PEM can be written");

    // The keychain item is no longer this layer's to delete: the interface
    // sends `Command::ForgetStoredPassword` and the worker, which owns the
    // keychain, deletes the entry. That half is covered by
    // `session::tests::forgetting_a_password_deletes_the_worker_keychain_entry`.
    rustmission::state::remove_profile(&mut settings, &id).expect("removed");
    assert!(settings.servers.is_empty());
    assert!(!pem.exists(), "the trusted PEM is deleted with its profile");
    assert!(
        settings.certificates.is_empty(),
        "the trusted-certificate reference is deleted"
    );
    assert!(settings.default_server().is_none());

    // A PEM that is already gone is not an error: a removal succeeds either
    // way.
    rustmission::persist::settings::delete_certificate_file("settings-test-missing")
        .expect("a missing PEM is not an error");
}

#[test]
fn the_first_ten_profiles_get_accelerators_and_the_rest_do_not() {
    let mut settings = Settings::default();
    for index in 0..12 {
        rustmission::state::add_profile(&mut settings, profile(&format!("p{index}")));
    }
    let entries = rustmission::state::profile_menu_entries(&settings);
    assert_eq!(entries.len(), 12);
    let first_accelerator = if cfg!(target_os = "macos") {
        Some("Cmd+1")
    } else {
        Some("Ctrl+1")
    };
    assert_eq!(entries[0].2.as_deref(), first_accelerator);
    assert!(
        entries[9].2.is_some(),
        "the tenth profile is Cmd+0 / Ctrl+0"
    );
    assert!(entries[10].2.is_none());
    assert!(entries[11].2.is_none());

    let last = rustmission::state::profile_accelerator(9).expect("tenth");
    assert!(last.ends_with("+0"));
}

#[test]
fn a_server_switch_resolves_to_the_documented_startup_decision() {
    let mut settings = Settings::default();
    // No profiles at all: the welcome screen is the only option.
    assert!(matches!(
        rustmission::state::resolve_startup(&settings),
        rustmission::state::StartupDecision::Welcome
    ));

    let only = profile("only");
    let id = only.id.clone();
    rustmission::state::add_profile(&mut settings, only);
    assert!(matches!(
        rustmission::state::resolve_startup(&settings),
        rustmission::state::StartupDecision::Welcome
    ));

    rustmission::state::set_default_profile(&mut settings, &id);
    match rustmission::state::resolve_startup(&settings) {
        rustmission::state::StartupDecision::Connect(selected) => assert_eq!(selected.id, id),
        other => panic!("expected a connect decision, got {other:?}"),
    }

    settings.startup = rustmission::persist::settings::StartupMode::Ask;
    assert!(matches!(
        rustmission::state::resolve_startup(&settings),
        rustmission::state::StartupDecision::Welcome
    ));
}

// --- T075: every documented setting survives a restart (FR-103, FR-104, SC-007) ---

/// A document with every field pushed off its default, so a lost key is visible.
fn fully_customised() -> Settings {
    use rustmission::persist::settings::{
        DisplaySize, ResizeMode, SavedLocation, SpeedUnit, StartupMode, SystemStartup, Theme,
        TlsSecurity, UiSettings, UploadDefaults, WindowBounds,
    };

    let mut settings = Settings::default();
    settings.startup = StartupMode::Latest;
    settings.system_startup = SystemStartup::Background;
    settings.refresh_rate_ms = 4000;
    settings.close_to_tray = false;
    settings.debug_mode = true;
    settings.auto_remove_torrents = true;
    settings.always_prompt_upload_options = true;
    settings.confirm_torrent_deletion = false;
    settings.watch_directory = "/Users/example/Downloads/watch".to_string();
    settings.magnet_protocol = true;
    settings.automatic_updates = false;
    settings.ui = UiSettings {
        resize_mode: ResizeMode::Fixed,
        notifications: false,
        display_size: DisplaySize::Large,
        display_compact: true,
        clean_names: false,
        fixed_header: true,
        theme: Theme::Dark,
        sidebar_collapsed: true,
        speed_unit: SpeedUnit::Bits,
        details_height_px: 320,
        details_tab: "peers".to_string(),
    };
    settings.indexers = vec![IndexerProfile {
        id: "44444444-4444-4444-8444-444444444444".to_string(),
        name: "Example Tracker".to_string(),
        base_url: "https://tracker.example.org".to_string(),
        api_path: "/api/torznab/api".to_string(),
        enabled: false,
        priority: 7,
        categories: vec![2000, 5040],
        tls_security: TlsSecurity::Insecure,
    }];
    settings.window = WindowBounds {
        x: 240,
        y: 120,
        width: 1280,
        height: 800,
        maximized: true,
        fullscreen: false,
    };

    let mut first = profile("alpha");
    first.name = "Alpha".to_string();
    first.host = "seedbox.example.com".to_string();
    first.protocol = "https".to_string();
    first.port = 443;
    first.path = "/rpc".to_string();
    first.username = "alice".to_string();
    first.is_default = true;
    first.last_used_unix_ms = 1_700_000_000_000;
    first.tls_security = TlsSecurity::Insecure;
    first.certificate_fingerprint = Some("ab".repeat(32));
    first.columns = vec![
        Column {
            name: ColumnKey::Progress,
            enabled: true,
        },
        Column {
            name: ColumnKey::Name,
            enabled: true,
        },
        Column {
            name: ColumnKey::Eta,
            enabled: false,
        },
    ];
    first.column_widths.insert(ColumnKey::Progress, 222);
    first.column_widths.insert(ColumnKey::Name, 333);
    first.sort_key = Some(ColumnKey::Eta);
    first.sort_desc = false;
    first.saved_locations = vec![SavedLocation {
        path: "/Volumes/Media".to_string(),
        icon: "film".to_string(),
    }];
    first.default_upload_options_enabled = true;
    first.default_upload_options = UploadDefaults {
        location: Some("/Volumes/Media".to_string()),
        label: Some("movies".to_string()),
        start_torrent: false,
        sequential: true,
        download_limit_kbps: Some(2048),
        upload_limit_kbps: Some(256),
        peer_limit: Some(60),
    };
    first.label_colors.insert("movies".to_string(), 210);
    settings.servers.push(first);

    let mut second = profile("beta");
    second.name = "Beta".to_string();
    second.host = "10.0.0.9".to_string();
    second.columns = vec![Column {
        name: ColumnKey::Seeds,
        enabled: true,
    }];
    second.column_widths.insert(ColumnKey::Seeds, 71);
    settings.servers.push(second);

    settings.certificates.push(TrustedCertificate {
        fingerprint_sha256: "cd".repeat(32),
        pem_path: "certs/cdcd.pem".to_string(),
        subject: "CN=seedbox.example.com".to_string(),
        issuer: "CN=seedbox.example.com".to_string(),
        not_before: 1_600_000_000,
        not_after: 1_900_000_000,
        self_signed: true,
    });
    settings
}

#[test]
fn every_documented_setting_round_trips_through_save_and_reload() {
    let dir = temp_dir("round-trip-all");
    let path = dir.join("settings.json");

    let mut edited = fully_customised();
    edited.normalize();
    save_to(&path, &edited).expect("save");

    let loaded = load_from(&path).settings;
    assert!(!load_from(&path).reset_from_corrupt);
    assert_eq!(
        loaded, edited,
        "a documented setting did not survive the restart"
    );

    // And the loaded document is stable: saving it again changes nothing.
    let again = dir.join("settings-again.json");
    save_to(&again, &loaded).expect("save again");
    assert_eq!(load_from(&again).settings, loaded);
}

#[test]
fn the_watch_folder_and_the_automatic_update_flag_survive_a_restart() {
    let dir = temp_dir("watch-folder");
    let path = dir.join("settings.json");
    let mut settings = Settings::default();
    settings.watch_directory = "/tmp/incoming".to_string();
    settings.automatic_updates = false;
    settings.normalize();
    save_to(&path, &settings).expect("save");
    let loaded = load_from(&path).settings;
    assert_eq!(loaded.watch_directory, "/tmp/incoming");
    assert!(
        !loaded.automatic_updates,
        "automatic_updates defaults on, but off must persist"
    );
}

#[test]
fn per_server_column_layout_and_window_bounds_survive_a_restart() {
    let dir = temp_dir("layout-restart");
    let path = dir.join("settings.json");
    let mut edited = fully_customised();
    edited.normalize();
    save_to(&path, &edited).expect("save");

    let loaded = load_from(&path).settings;
    let alpha = loaded.server(&edited.servers[0].id).expect("alpha");
    assert_eq!(
        alpha.columns.iter().map(|c| c.name).collect::<Vec<_>>(),
        vec![ColumnKey::Progress, ColumnKey::Name, ColumnKey::Eta]
    );
    assert!(
        !alpha.columns[2].enabled,
        "a disabled column stays disabled"
    );
    assert_eq!(alpha.column_width(ColumnKey::Progress), Some(222));
    assert_eq!(alpha.sort_key, Some(ColumnKey::Eta));
    assert!(!alpha.sort_desc);
    assert_eq!(alpha.label_colors.get("movies"), Some(&210));

    let beta = loaded.server(&edited.servers[1].id).expect("beta");
    assert_eq!(beta.columns.len(), 1, "each server keeps its own layout");
    assert_eq!(beta.column_width(ColumnKey::Seeds), Some(71));

    assert_eq!(loaded.window.x, 240);
    assert_eq!(loaded.window.y, 120);
    assert_eq!(loaded.window.width, 1280);
    assert_eq!(loaded.window.height, 800);
    assert!(loaded.window.maximized);
    assert!(!loaded.window.fullscreen);
}

#[test]
fn a_change_reaches_disk_after_the_debounce_with_no_save_action() {
    use rustmission::persist::settings::SettingsStore;

    let dir = temp_dir("debounce");
    let path = dir.join("settings.json");
    let store = SettingsStore::new(path.clone(), Settings::default());

    let mut settings = Settings::default();
    settings.ui.details_height_px = 260;
    // One call, no explicit save step: the control writes straight through.
    store.save(settings.clone());

    // The writer coalesces for SAVE_DEBOUNCE before it touches the file.
    assert!(!path.exists(), "the write must be debounced, not immediate");
    assert_eq!(store.latest().ui.details_height_px, 260);

    let mut written = None;
    for _ in 0..60 {
        if path.exists() {
            written = Some(load_from(&path).settings);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let written = written.expect("the document appears after the debounce");
    assert_eq!(written.ui.details_height_px, 260);

    // A burst inside one window collapses to the newest document.
    for height in 270..=275 {
        let mut next = written.clone();
        next.ui.details_height_px = height;
        store.save(next);
    }
    let mut final_height = None;
    for _ in 0..60 {
        let now = load_from(&path).settings.ui.details_height_px;
        if now == 275 {
            final_height = Some(now);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(final_height, Some(275), "the last change in the burst wins");
    assert_eq!(store.latest().ui.details_height_px, 275);

    store.flush();
}

#[test]
fn a_flush_writes_the_document_immediately() {
    use rustmission::persist::settings::SettingsStore;

    let dir = temp_dir("flush");
    let path = dir.join("settings.json");
    let store = SettingsStore::new(path.clone(), Settings::default());
    let mut settings = Settings::default();
    settings.ui.sidebar_collapsed = true;
    store.save(settings);
    store.flush();
    let written = load_from(&path).settings;
    assert!(written.ui.sidebar_collapsed);
}

#[test]
fn the_theme_resolves_for_system_light_and_dark() {
    use rustmission::persist::settings::{DisplaySize, Theme};
    use rustmission::state::{size_attribute, theme_attribute};

    assert_eq!(theme_attribute(Theme::System), "system");
    assert_eq!(theme_attribute(Theme::Light), "light");
    assert_eq!(theme_attribute(Theme::Dark), "dark");

    // The stylesheet is what makes each attribute visible.
    let css = include_str!("../assets/app.css");
    assert!(css.contains("[data-theme=\"dark\"]"), "no dark token block");
    assert!(
        css.contains("@media (prefers-color-scheme: dark)"),
        "system must follow the operating system"
    );
    assert!(
        css.contains("[data-theme=\"system\"]"),
        "the system theme needs a hook"
    );

    assert_eq!(size_attribute(DisplaySize::Small, false), "small");
    assert_eq!(size_attribute(DisplaySize::Normal, false), "normal");
    assert_eq!(size_attribute(DisplaySize::Large, false), "large");
    // Compact listings force the small metrics whatever the display size says.
    assert_eq!(size_attribute(DisplaySize::Large, true), "small");
    assert!(css.contains("[data-size=\"small\"]"));
    assert!(css.contains("[data-size=\"large\"]"));
    assert!(css.contains("[data-sidebar=\"collapsed\"]"));
}

#[test]
fn a_document_written_by_an_older_release_still_loads() {
    let dir = temp_dir("older-release");
    let path = dir.join("settings.json");
    // Only two keys of a document that the schema has since grown.
    std::fs::write(
        &path,
        "{\"refresh_rate_ms\": 1000, \"ui\": {\"theme\": \"dark\"}}",
    )
    .expect("write");
    let outcome = load_from(&path);
    assert!(
        !outcome.reset_from_corrupt,
        "an older document is not corrupt"
    );
    assert_eq!(outcome.settings.refresh_rate_ms, 1000);
    assert_eq!(
        outcome.settings.ui.theme,
        rustmission::persist::settings::Theme::Dark
    );
    // Everything absent falls back to the documented default.
    assert!(outcome.settings.close_to_tray);
    assert!(outcome.settings.automatic_updates);
    assert_eq!(outcome.settings.ui.details_height_px, 280);
}

#[test]
fn an_indexer_round_trips_and_keeps_no_key_in_the_document() {
    let dir = temp_dir("indexers-round-trip");
    let path = dir.join("settings.json");

    let mut settings = Settings::default();
    settings.indexers = vec![IndexerProfile {
        id: "55555555-5555-4555-8555-555555555555".to_string(),
        name: "Anime Tosho".to_string(),
        base_url: "https://feed.animetosho.org".to_string(),
        api_path: "/api".to_string(),
        enabled: true,
        priority: 12,
        categories: vec![5070],
        tls_security: Default::default(),
    }];
    settings.normalize();
    save_to(&path, &settings).expect("save");

    let loaded = load_from(&path).settings;
    assert_eq!(loaded.indexers, settings.indexers);

    // The key belongs to the keychain, so no spelling of it may appear here.
    let text = std::fs::read_to_string(&path).expect("read");
    for forbidden in ["api_key", "apiKey", "apikey", "key", "secret", "password"] {
        assert!(
            !text.to_lowercase().contains(&forbidden.to_lowercase()),
            "the document mentions {forbidden}: {text}"
        );
    }
}

#[test]
fn an_indexer_with_no_usable_url_is_dropped_on_load() {
    let dir = temp_dir("indexers-dropped");
    let path = dir.join("settings.json");
    std::fs::write(
        &path,
        r#"{
            "indexers": [
                { "id": "keep", "name": "Good", "base_url": "tracker.example.org" },
                { "id": "drop", "name": "Bad", "base_url": "   " },
                { "id": "keep", "name": "Copy", "base_url": "https://copy.example.org" },
                { "id": "", "name": "Anonymous", "base_url": "https://anon.example.org" }
            ]
        }"#,
    )
    .expect("write");

    let settings = load_from(&path).settings;
    assert_eq!(settings.indexers.len(), 1, "{:?}", settings.indexers);
    let indexer = &settings.indexers[0];
    assert_eq!(indexer.id, "keep");
    assert_eq!(indexer.base_url, "https://tracker.example.org");
    assert_eq!(indexer.api_path, "/api", "the default path is filled in");
    assert!(indexer.enabled, "a new indexer is enabled");
    assert_eq!(indexer.priority, 25, "the default priority is filled in");
}

#[test]
fn a_base_url_keeps_only_the_origin_and_never_a_credential() {
    // The endpoint is "{base}{api_path}", so a query or fragment on the base
    // would land in the middle of the caps URL.
    assert_eq!(
        normalize_base_url("https://tracker.example.org/?x=1").as_deref(),
        Some("https://tracker.example.org")
    );
    assert_eq!(
        normalize_base_url("https://tracker.example.org/torznab#frag").as_deref(),
        Some("https://tracker.example.org/torznab")
    );
    // A credential in the URL would be written to settings.json in plain text
    // (SPEC.md non-negotiable 4), so the whole record is refused.
    assert_eq!(
        normalize_base_url("https://user:pass@tracker.example.org"),
        None
    );
    assert_eq!(normalize_base_url("https://user@tracker.example.org"), None);
    assert_eq!(
        normalize_base_url("https://:pass@tracker.example.org"),
        None
    );
}

#[test]
fn an_indexer_carrying_a_credential_in_its_url_is_dropped_on_load() {
    let dir = temp_dir("indexers-credential");
    let path = dir.join("settings.json");
    std::fs::write(
        &path,
        r#"{
            "indexers": [
                { "id": "creds", "base_url": "https://user:pass@tracker.example.org" },
                { "id": "query", "base_url": "https://tracker.example.org?x=1" }
            ]
        }"#,
    )
    .expect("write");

    let settings = load_from(&path).settings;
    assert_eq!(settings.indexers.len(), 1, "{:?}", settings.indexers);
    assert_eq!(settings.indexers[0].id, "query");
    assert_eq!(settings.indexers[0].base_url, "https://tracker.example.org");
}

#[test]
fn indexer_priorities_are_clamped_into_the_offered_range() {
    let dir = temp_dir("indexers-priority");
    let path = dir.join("settings.json");
    std::fs::write(
        &path,
        r#"{
            "indexers": [
                { "id": "low", "base_url": "https://a.example.org", "priority": 0 },
                { "id": "high", "base_url": "https://b.example.org", "priority": 51 }
            ]
        }"#,
    )
    .expect("write");

    let settings = load_from(&path).settings;
    let priorities: Vec<u32> = settings
        .indexers
        .iter()
        .map(|indexer| indexer.priority)
        .collect();
    assert_eq!(priorities, vec![1, 50]);
}

#[test]
fn only_enabled_indexers_are_searched_and_priority_orders_them() {
    let mut settings = Settings::default();
    settings.indexers = vec![
        IndexerProfile {
            id: "slow".to_string(),
            name: "Slow".to_string(),
            base_url: "https://slow.example.org".to_string(),
            enabled: true,
            priority: 40,
            ..IndexerProfile::default()
        },
        IndexerProfile {
            id: "off".to_string(),
            name: "Off".to_string(),
            base_url: "https://off.example.org".to_string(),
            enabled: false,
            priority: 1,
            ..IndexerProfile::default()
        },
        IndexerProfile {
            id: "first".to_string(),
            name: "First".to_string(),
            base_url: "https://first.example.org".to_string(),
            enabled: true,
            priority: 5,
            ..IndexerProfile::default()
        },
    ];
    settings.normalize();

    let ids: Vec<&str> = settings
        .searchable_indexers()
        .iter()
        .map(|indexer| indexer.id.as_str())
        .collect();
    assert_eq!(ids, vec!["first", "slow"], "priority order, enabled only");
}
