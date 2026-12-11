//! Headless behaviour tests for the real rendered UI (PLAN §4 WP3.4, G12).
//!
//! Each test mounts real Dioxus components in a `VirtualDom` with the real
//! `AppState` and a real `SettingsStore`/`CommandSender`, pushes the same
//! `apply_event` messages the desktop shell pushes, and asserts on markup
//! produced by walking the rendered node tree.
//!
//! Event handlers are not dispatched. A dioxus-html listener converts a
//! `PlatformEventData` into `MouseData` through the renderer's global event
//! converter, which does not exist in a headless `VirtualDom`; the tab-switch
//! test therefore writes exactly the state its handler writes and re-renders.
//! The assertions are still on rendered DOM, not on internal fields.
//!
//! One brief item could not be mounted: the notice toast lives in the private
//! `NoticesHost` inside `App`, and the `App` root calls desktop-only tray and
//! titlebar APIs at render time. The closest reachable surface is the status
//! banner rendered by the torrent screen from a real connection event, which
//! `connection_events_render_status_banners` covers.

#![recursion_limit = "256"]

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::{AttributeValue, DynamicNode, NoOpMutations, TemplateAttribute, TemplateNode};
use dioxus::history::{provide_history_context, MemoryHistory};
use dioxus::prelude::*;
use rustmission::app::{apply_event, IndexerCommands, StartupConnection};
use rustmission::indexer::session as indexer_session;
use rustmission::indexer::types::{IndexerSearchState, Release, Truncation};
use rustmission::persist::settings::{ColumnKey, ServerProfile, SpeedUnit};
use rustmission::persist::{Settings, SettingsStore};
use rustmission::route::Route;
use rustmission::state::{AppState, Modal, Sort};
use rustmission::transmission::map;
use rustmission::transmission::session::{self, CommandSender, EventStream};
use rustmission::transmission::types::{
    ConnectionState, DetailsView, Event as WorkerEvent, ListSnapshot, TorrentId, TorrentSource,
};
use rustmission::ui::details::DetailsPanel;
use rustmission::ui::modals::ModalHost;
use rustmission::ui::search::SearchOverlay;
use rustmission::ui::table::toggle_sort;
use serde_json::{json, Value};
use tempfile::TempDir;

// --------------------------------------------------------------- the harness

/// Everything the test body needs to reach after the root component ran.
struct Harness {
    state: AppState,
    #[allow(dead_code)]
    commands: CommandSender,
    #[allow(dead_code)]
    store: SettingsStore,
    // Kept alive so the worker's event channel is not closed under it.
    #[allow(dead_code)]
    events: EventStream,
    // Kept alive so the settings writer thread's path stays valid.
    #[allow(dead_code)]
    dir: TempDir,
}

thread_local! {
    /// The harness the root component built, reachable from the test body.
    static HARNESS: RefCell<Option<Rc<Harness>>> = const { RefCell::new(None) };
}

/// Build the real application contexts once per mounted tree.
///
/// The root component cannot call `AppState::new` twice: the signals would be
/// rebuilt and the test body would hold a stale copy. `use_hook` gives the
/// tree one harness for its lifetime.
fn harness() -> Rc<Harness> {
    harness_at("/torrents")
}

fn harness_at(path: &'static str) -> Rc<Harness> {
    let harness = use_hook(|| {
        let dir = tempfile::tempdir().expect("a temporary settings directory");
        let settings = Settings {
            automatic_updates: false,
            ..Settings::default()
        };
        let store = SettingsStore::new(dir.path().join("settings.json"), settings.clone());
        let (commands, events) = session::start(store.clone());
        let state = AppState::new(settings);
        Rc::new(Harness {
            state,
            commands,
            store,
            events,
            dir,
        })
    });

    provide_context(harness.state);
    provide_context(harness.commands.clone());
    provide_context(harness.store.clone());
    // The torrent screen's header calls use_navigator(), so the router needs a
    // real history; the in-memory one lets us land on /torrents directly.
    provide_history_context(Rc::new(MemoryHistory::with_initial_path(path)));
    HARNESS.with(|slot| *slot.borrow_mut() = Some(harness.clone()));
    harness
}

/// The torrent screen, reached through the real router.
fn torrents_root() -> Element {
    harness();
    rsx! { Router::<Route> {} }
}

/// The launch screen with a startup server resolved.
fn start_with_server_root() -> Element {
    harness_at("/");
    provide_context(StartupConnection(Some(ServerProfile {
        id: "fixture-server".to_string(),
        host: "fixture.example.org".to_string(),
        ..ServerProfile::default()
    })));
    rsx! { Router::<Route> {} }
}

/// The launch screen with no startup server.
fn start_without_server_root() -> Element {
    harness_at("/");
    provide_context(StartupConnection(None));
    rsx! { Router::<Route> {} }
}

/// The docked details panel on its own.
fn details_root() -> Element {
    harness();
    rsx! { DetailsPanel {} }
}

/// The modal host on its own.
fn modal_root() -> Element {
    harness();
    rsx! { ModalHost {} }
}

// --------------------------------------------------------------- markup walk

/// The markup a renderer would commit for the current tree.
fn rendered_markup(dom: &VirtualDom) -> String {
    let mut out = String::new();
    render_vnode(dom.base_scope().root_node(), dom, &mut out);
    out
}

/// Render pending state changes, then return the markup.
fn render(dom: &mut VirtualDom) -> String {
    dom.render_immediate(&mut NoOpMutations);
    rendered_markup(dom)
}

fn render_vnode(vnode: &VNode, dom: &VirtualDom, out: &mut String) {
    for node in vnode.template.roots.iter() {
        render_template_node(node, vnode, dom, out);
    }
}

fn render_template_node(node: &TemplateNode, vnode: &VNode, dom: &VirtualDom, out: &mut String) {
    match node {
        TemplateNode::Element {
            tag,
            attrs,
            children,
            ..
        } => {
            out.push('<');
            out.push_str(tag);
            for attr in attrs.iter() {
                match attr {
                    TemplateAttribute::Static { name, value, .. } => {
                        render_pair(name, value, out);
                    }
                    TemplateAttribute::Dynamic { id } => {
                        for attr in vnode.dynamic_attrs[*id].iter() {
                            render_attribute(attr, out);
                        }
                    }
                }
            }
            out.push('>');
            for child in children.iter() {
                render_template_node(child, vnode, dom, out);
            }
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
        TemplateNode::Text { text } => escape_into(text, out),
        TemplateNode::Dynamic { id } => render_dynamic_node(*id, vnode, dom, out),
    }
}

fn render_dynamic_node(id: usize, vnode: &VNode, dom: &VirtualDom, out: &mut String) {
    match &vnode.dynamic_nodes[id] {
        DynamicNode::Text(text) => escape_into(&text.value, out),
        DynamicNode::Fragment(nodes) => {
            for node in nodes {
                render_vnode(node, dom, out);
            }
        }
        DynamicNode::Component(component) => {
            // The mounted scope id lives in the VirtualDom's mount table, so
            // this is the only way to reach a component's rendered root.
            if let Some(scope) = component.mounted_scope(id, vnode, dom) {
                render_vnode(scope.root_node(), dom, out);
            }
        }
        DynamicNode::Placeholder(_) => {}
    }
}

fn render_attribute(attr: &Attribute, out: &mut String) {
    let value = match &attr.value {
        AttributeValue::Text(value) => value.clone(),
        AttributeValue::Int(value) => value.to_string(),
        AttributeValue::Float(value) => value.to_string(),
        AttributeValue::Bool(true) => "true".to_string(),
        AttributeValue::Bool(false) | AttributeValue::Listener(_) | AttributeValue::None => return,
        AttributeValue::Any(any) => match any.as_any().downcast_ref::<String>() {
            Some(value) => value.clone(),
            None => return,
        },
    };
    render_pair(attr.name, &value, out);
}

fn render_pair(name: &str, value: &str, out: &mut String) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    escape_into(value, out);
    out.push('"');
}

fn escape_into(text: &str, out: &mut String) {
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(character),
        }
    }
}

// ------------------------------------------------------------------ fixtures

fn mount(root: fn() -> Element) -> VirtualDom {
    let mut dom = VirtualDom::new(root);
    dom.rebuild_in_place();
    dom
}

/// The harness the root component built during `mount`.
fn app_state() -> AppState {
    HARNESS.with(|slot| {
        slot.borrow()
            .as_ref()
            .expect("the root component built the harness")
            .state
    })
}

/// The slim wire row tests/budgets.rs already proves the mapper accepts.
fn row(index: usize, name: &str) -> Value {
    json!({
        "activityDate": 1_760_000_000i64 - index as i64,
        "addedDate": 1_690_000_000i64 + index as i64 * 3600,
        "bandwidthPriority": 0,
        "corruptEver": 0,
        "doneDate": 0,
        "downloadDir": "/tmp/downloads",
        "downloadedEver": 1_048_576,
        "downloadLimit": 100,
        "downloadLimited": false,
        "error": 0,
        "errorString": "",
        "eta": 900,
        "group": "",
        "hashString": format!("{:040x}", index + 1),
        "id": index + 1,
        "isPrivate": false,
        "isStalled": false,
        "labels": ["linux"],
        "leftUntilDone": 0,
        "name": name,
        "peersConnected": 0,
        "peersGettingFromUs": 0,
        "peersSendingToUs": 0,
        "percentDone": 1.0,
        "queuePosition": index,
        "rateDownload": 0,
        "rateUpload": 0,
        "recheckProgress": 0.0,
        "secondsDownloading": 0,
        "secondsSeeding": 0,
        "seedRatioLimit": 2.0,
        "seedRatioMode": 0,
        "startDate": 1_690_000_000i64,
        "status": 6,
        "totalSize": 1_048_576,
        "trackers": [{
            "announce": "https://tracker.example.org/announce",
            "id": 0,
            "scrape": "",
            "sitename": "tracker.example.org",
            "tier": 0,
        }],
        "uploadedEver": 2_097_152,
        "uploadLimit": 50,
        "uploadLimited": false,
        "uploadRatio": 2.0,
    })
}

fn snapshot(documents: &[Value]) -> ListSnapshot {
    ListSnapshot {
        generation: 1,
        full: true,
        rows: map::torrent_rows(&json!({ "torrents": documents }), true),
        removed: Vec::new(),
        free_disk_space: None,
        version: "4.0.6".to_string(),
    }
}

fn connect(state: AppState) {
    apply_event(
        state,
        WorkerEvent::ConnectionStateChanged(ConnectionState::Connected {
            server_id: "fixture-server".to_string(),
            version: "4.0.6".to_string(),
            free_disk_space: Some(4_000_000_000),
        }),
    );
}

// --------------------------------------------------------------------- tests

/// Before a list ever arrives, a connected screen says the list is empty and
/// shows the daemon version in the footer.
#[test]
fn empty_state_after_connect_before_any_snapshot() {
    let mut dom = mount(torrents_root);
    let state = app_state();

    connect(state);
    let markup = render(&mut dom);

    assert!(
        markup.contains("class=\"torrents__empty\""),
        "the empty state class is missing from:\n{markup}"
    );
    assert!(
        markup.contains("No torrents yet."),
        "the empty state text is missing from:\n{markup}"
    );
    assert!(
        markup.contains("Transmission 4.0.6"),
        "the connected footer does not name the daemon version:\n{markup}"
    );
    assert_eq!(
        markup.matches("class=\"ttable__row\"").count(),
        0,
        "no rows should be rendered before the first snapshot"
    );
}

/// A full snapshot of 2,000 torrents renders only the window the virtualized
/// table computes, not every row.
#[test]
fn windowed_row_count_renders_only_the_visible_slice() {
    let mut dom = mount(torrents_root);
    let state = app_state();
    connect(state);

    let documents: Vec<Value> = (0..2000)
        .map(|index| row(index, &format!("Torrent {index:04}")))
        .collect();
    apply_event(state, WorkerEvent::ListSnapshot(snapshot(&documents)));

    let markup = render(&mut dom);
    let rendered = markup.matches("class=\"ttable__row\"").count();

    // 480px viewport / 28px rows: visible = ceil(480/28) + 1 = 19, plus the
    // 8-row overscan on each side => 0..27 (src/state.rs `row_window`).
    assert_eq!(
        rendered, 27,
        "expected the virtualized window to render 27 rows, rendered {rendered}"
    );
    assert!(
        markup.contains("height: 56000px"),
        "the spacer should still describe all 2000 rows (56000px)"
    );
    assert!(
        !markup.contains("torrents__empty"),
        "a populated list must not show the empty state"
    );
}

/// Typing in search narrows the rendered rows to the matches.
#[test]
fn search_filter_narrows_the_rendered_rows() {
    let mut dom = mount(torrents_root);
    let mut state = app_state();

    connect(state);
    let documents = [
        row(0, "Debian Bookworm"),
        row(1, "Ubuntu Noble"),
        row(2, "Arch Linux"),
        row(3, "Fedora Workstation"),
        row(4, "Gentoo"),
    ];
    apply_event(state, WorkerEvent::ListSnapshot(snapshot(&documents)));

    let before = render(&mut dom);
    assert_eq!(
        before.matches("class=\"ttable__row\"").count(),
        5,
        "all five rows should render before filtering"
    );

    state.set_search("ubuntu");
    let after = render(&mut dom);

    assert!(
        after.contains("Ubuntu Noble"),
        "the matching torrent should stay in:\n{after}"
    );
    assert!(
        !after.contains("Debian Bookworm"),
        "the Debian torrent should be filtered out:\n{after}"
    );
    assert!(
        !after.contains("Arch Linux"),
        "the Arch torrent should be filtered out:\n{after}"
    );
    assert_eq!(
        after.matches("class=\"ttable__row\"").count(),
        1,
        "exactly one row should remain after filtering"
    );
}

/// Connection state events drive the status banner the user sees.
#[test]
fn connection_events_render_status_banners() {
    let mut dom = mount(torrents_root);
    let state = app_state();
    connect(state);

    apply_event(
        state,
        WorkerEvent::ConnectionStateChanged(ConnectionState::Connecting {
            server_id: "fixture-server".to_string(),
        }),
    );
    let connecting = render(&mut dom);
    assert!(
        connecting.contains("torrents__banner--syncing"),
        "the connecting banner is missing from:\n{connecting}"
    );
    assert!(
        connecting.contains("Synchronizing…"),
        "the connecting banner text is missing from:\n{connecting}"
    );

    apply_event(
        state,
        WorkerEvent::ConnectionStateChanged(ConnectionState::Lost {
            server_id: "fixture-server".to_string(),
            since: 1_760_000_000,
        }),
    );
    let lost = render(&mut dom);
    assert!(
        lost.contains("torrents__banner--lost"),
        "the lost banner is missing from:\n{lost}"
    );
    assert!(
        lost.contains("Connection lost!"),
        "the lost banner text is missing from:\n{lost}"
    );
    assert!(
        !lost.contains("Synchronizing…"),
        "the two banners must not stack:\n{lost}"
    );
    assert!(
        !lost.contains("No torrents yet."),
        "a lost connection is not an empty list:\n{lost}"
    );

    apply_event(
        state,
        WorkerEvent::ConnectionStateChanged(ConnectionState::Disconnected),
    );
    let offline = render(&mut dom);
    assert!(
        offline.contains("torrents__banner--offline"),
        "the disconnected banner is missing from:\n{offline}"
    );
    assert!(
        offline.contains("Connection problem"),
        "the disconnected banner must name the problem:\n{offline}"
    );
    assert!(
        !offline.contains("No torrents yet."),
        "a disconnected page is not an empty list:\n{offline}"
    );
}

/// A startup server keeps the full page when the attempt fails; the welcome
/// form is only for a preference that resolved to nothing.
#[test]
fn a_startup_server_renders_the_torrent_page_not_the_welcome_form() {
    let mut dom = mount(start_with_server_root);
    let markup = render(&mut dom);
    assert!(
        markup.contains("torrents__body"),
        "the torrent page is missing from:\n{markup}"
    );
    assert!(
        !markup.contains("Welcome to rustmission"),
        "the welcome form must not appear for a resolved startup server:\n{markup}"
    );
}

#[test]
fn a_missing_startup_server_renders_the_welcome_form() {
    let mut dom = mount(start_without_server_root);
    let markup = render(&mut dom);
    assert!(
        markup.contains("Welcome to rustmission"),
        "the welcome form is missing from:\n{markup}"
    );
}

/// A details payload renders the Info view; switching to Files clears the
/// stale payload, shows the loading state, and renders the Files view once the
/// Files payload arrives.
#[test]
fn details_payload_then_tab_switch_renders_the_files_view() {
    let mut dom = mount(details_root);
    let mut state = app_state();

    let id = TorrentId::new("7");
    state.details.write().open(&id, DetailsView::Info);

    let info_document = json!({
        "name": "Friendly Torrent Name",
        "hashString": "0123456789abcdef0123456789abcdef01234567",
        "status": 4,
        "percentDone": 1.0,
        "totalSize": 4096,
        "downloadDir": "/tmp/downloads",
        "uploadRatio": 1.5,
        "downloadedEver": 4096,
        "uploadedEver": 6144,
    });
    let info = map::details_payload(DetailsView::Info, &info_document, SpeedUnit::Bytes);
    apply_event(
        state,
        WorkerEvent::DetailsPayload {
            id: id.clone(),
            generation: 1,
            payload: info,
        },
    );

    let info_markup = render(&mut dom);
    assert!(
        info_markup.contains("Friendly Torrent Name"),
        "the Info view does not render the torrent name:\n{info_markup}"
    );
    assert!(
        info_markup.contains("class=\"details__tab details__tab--active\">Info"),
        "the Info tab is not the active tab:\n{info_markup}"
    );

    // This is exactly what the Info/Files tab button runs on click
    // (src/ui/details/mod.rs:163): drop the stale payload, go back to loading,
    // then select the new view.
    {
        let mut details = state.details.write();
        details.payload = None;
        details.loading = true;
        details.error = None;
        details.view = Some(DetailsView::Files);
    }
    let loading = render(&mut dom);
    assert!(
        loading.contains("details__loading"),
        "switching tabs should show the loading state:\n{loading}"
    );
    assert!(
        loading.contains("class=\"details__tab details__tab--active\">Files"),
        "the Files tab is not the active tab:\n{loading}"
    );
    assert!(
        !loading.contains("Friendly Torrent Name"),
        "the stale Info payload must not survive the switch:\n{loading}"
    );

    let files_document = json!({
        "files": [{
            "name": "Debian ISO/debian-12.1.0-amd64.iso",
            "length": 8192,
        }],
        "fileStats": [{
            "bytesCompleted": 4096,
            "priority": 0,
            "wanted": true,
        }],
    });
    let files = map::details_payload(DetailsView::Files, &files_document, SpeedUnit::Bytes);
    apply_event(
        state,
        WorkerEvent::DetailsPayload {
            id,
            generation: 1,
            payload: files,
        },
    );

    let files_markup = render(&mut dom);
    assert!(
        files_markup.contains("debian-12.1.0-amd64.iso"),
        "the Files view does not render the file name:\n{files_markup}"
    );
    assert!(
        files_markup.contains("dtable__head-cell"),
        "the Files view does not render its column headers:\n{files_markup}"
    );
    assert!(
        !files_markup.contains("Friendly Torrent Name"),
        "the Info view should be gone after the switch:\n{files_markup}"
    );
}

/// An unreadable `.torrent` file shows the mapper's error text in the dialog.
#[test]
fn add_modal_reports_an_unreadable_torrent_file() {
    let mut dom = mount(modal_root);
    let mut state = app_state();

    state.open_modal(Modal::Add {
        source: Some(TorrentSource::File {
            path: "/tmp/broken.torrent".into(),
            metainfo_base64: "not base64".to_string(),
        }),
        advanced: false,
    });

    let markup = render(&mut dom);
    assert!(
        markup.contains("Add Torrent"),
        "the add dialog title is missing from:\n{markup}"
    );
    assert!(
        markup.contains("/tmp/broken.torrent"),
        "the dialog does not show the source path:\n{markup}"
    );
    assert!(
        markup.contains("modal__error"),
        "the dialog does not render an error class:\n{markup}"
    );
    assert!(
        markup.contains("The selected .torrent file could not be read."),
        "the mapper's error text is missing from:\n{markup}"
    );
}

/// With no source at all there is nothing to validate and Add is disabled.
#[test]
fn add_modal_without_a_source_disables_the_add_button() {
    let mut dom = mount(modal_root);
    let mut state = app_state();

    state.open_modal(Modal::Add {
        source: None,
        advanced: false,
    });

    let markup = render(&mut dom);
    assert!(
        markup.contains("Add Torrent"),
        "the add dialog title is missing from:\n{markup}"
    );
    assert!(
        !markup.contains("modal__error"),
        "an absent source should not render an error:\n{markup}"
    );
    assert!(
        markup.contains("btn btn--primary"),
        "the primary Add button is missing from:\n{markup}"
    );
    assert!(
        markup.contains("disabled=\"true\""),
        "the Add button should be disabled without a source:\n{markup}"
    );
}

/// A garbage magnet is accepted (parse_magnet is lenient) and only shows the
/// placeholder name; the Add button stays enabled. This documents current
/// behaviour: there is no bad-magnet validation text to assert.
#[test]
fn bad_magnet_is_accepted_with_a_placeholder_name() {
    let mut dom = mount(modal_root);
    let mut state = app_state();

    state.open_modal(Modal::Add {
        source: Some(TorrentSource::Magnet(
            "magnet:?xt=urn:btih:not-a-valid-hash".to_string(),
        )),
        advanced: true,
    });

    let markup = render(&mut dom);
    assert!(
        markup.contains("Add Torrent (Advanced)"),
        "the advanced title is missing from:\n{markup}"
    );
    assert!(
        markup.contains("(no name in the link)"),
        "the placeholder name is missing from:\n{markup}"
    );
    assert!(
        !markup.contains("disabled=\"true\""),
        "the Add button stays enabled for a leniently parsed magnet:\n{markup}"
    );
}

/// A magnet whose `btih` is 40 characters but not hexadecimal is accepted
/// verbatim: `parse_magnet` (src/domain/magnet.rs:25-26) checks the length of
/// the `btih`, never that the characters are hex, so the dialog renders no
/// `modal__error` and Add stays enabled (`disabled: source.is_none()`,
/// src/ui/modals/add.rs:288). This pins the lenient behaviour that exists
/// today; there is no bad-magnet parse-error text to assert.
#[test]
fn malformed_magnet_renders_no_parse_error_and_stays_submittable() {
    let mut dom = mount(modal_root);
    let mut state = app_state();

    let not_hex = "z".repeat(40);
    state.open_modal(Modal::Add {
        source: Some(TorrentSource::Magnet(format!(
            "magnet:?xt=urn:btih:{not_hex}"
        ))),
        advanced: false,
    });

    let markup = render(&mut dom);
    assert!(
        markup.contains("Add Torrent"),
        "the add dialog title is missing from:\n{markup}"
    );
    assert!(
        !markup.contains("modal__error"),
        "a malformed magnet should not render parse-error text:\n{markup}"
    );
    assert!(
        markup.contains("(no name in the link)"),
        "the placeholder name is missing from:\n{markup}"
    );
    assert!(
        !markup.contains("disabled=\"true\""),
        "a parse error does not gate Add (`disabled: source.is_none()`):\n{markup}"
    );
}

fn harness_store() -> SettingsStore {
    HARNESS.with(|slot| {
        slot.borrow()
            .as_ref()
            .expect("the root component built the harness")
            .store
            .clone()
    })
}

fn search_overlay_root() -> Element {
    harness();
    let store = use_context::<SettingsStore>();
    use_context_provider(move || {
        let (commands, _events) = indexer_session::start(store);
        IndexerCommands(commands)
    });
    rsx! { SearchOverlay {} }
}

fn release(index: usize) -> Release {
    Release {
        guid: format!("guid-{index}"),
        title: format!("Release {index}"),
        indexer_id: "a".to_string(),
        indexer_name: "Alpha Tracker".to_string(),
        size_bytes: None,
        seeders: None,
        leechers: None,
        publish_unix: None,
        magnet: None,
        info_hash: None,
        download_url: None,
        info_url: None,
        categories: Vec::new(),
    }
}

fn assert_rows_in_order(markup: &str, names: &[&str]) {
    let mut previous: Option<usize> = None;
    for name in names {
        let Some(position) = markup.find(name) else {
            panic!("row {name} is missing from:\n{markup}");
        };
        if let Some(previous) = previous {
            assert!(
                position > previous,
                "row {name} is out of order in the rendered table:\n{markup}"
            );
        }
        previous = Some(position);
    }
}

fn assert_sorted_header(markup: &str, label: &str, arrow: char) {
    let start = markup
        .find("ttable__head-cell--sorted")
        .expect("a sorted header is rendered");
    let cell: String = markup[start..].chars().take(240).collect();
    assert!(
        cell.contains(label),
        "the sorted column is not {label}:\n{cell}"
    );
    assert!(
        cell.contains(arrow),
        "the {label} header does not show {arrow}:\n{cell}"
    );
}

/// Header clicks re-sort the rendered rows, flip on a second click, and the
/// choice is saved on the server profile so a reconnect restores it.
#[test]
fn column_headers_re_sort_the_rendered_rows_and_persist_per_server() {
    let mut dom = mount(torrents_root);
    let mut state = app_state();
    let store = harness_store();

    let mut settings = store.latest();
    settings.servers.push(ServerProfile {
        id: "fixture-server".to_string(),
        host: "fixture.example.org".to_string(),
        ..ServerProfile::default()
    });
    store.save(settings.clone());
    state.settings.set(settings);

    connect(state);

    let mut alpha = row(0, "Alpha");
    alpha["totalSize"] = json!(300);
    let mut beta = row(1, "Beta");
    beta["totalSize"] = json!(100);
    let mut gamma = row(2, "Gamma");
    gamma["totalSize"] = json!(200);
    apply_event(
        state,
        WorkerEvent::ListSnapshot(snapshot(&[beta, alpha, gamma])),
    );

    let initial = render(&mut dom);
    assert_rows_in_order(&initial, &["Alpha", "Beta", "Gamma"]);
    assert_sorted_header(&initial, "Name", '\u{25b4}');

    toggle_sort(&mut state, &store, ColumnKey::Name);
    let by_name_descending = render(&mut dom);
    assert_rows_in_order(&by_name_descending, &["Gamma", "Beta", "Alpha"]);
    assert_sorted_header(&by_name_descending, "Name", '\u{25be}');

    toggle_sort(&mut state, &store, ColumnKey::Size);
    let by_size_descending = render(&mut dom);
    assert_rows_in_order(&by_size_descending, &["Alpha", "Gamma", "Beta"]);
    assert_sorted_header(&by_size_descending, "Size", '\u{25be}');

    toggle_sort(&mut state, &store, ColumnKey::Size);
    let by_size_ascending = render(&mut dom);
    assert_rows_in_order(&by_size_ascending, &["Beta", "Gamma", "Alpha"]);
    assert_sorted_header(&by_size_ascending, "Size", '\u{25b4}');

    let saved = store.latest();
    let profile = saved.server("fixture-server").expect("the saved profile");
    assert_eq!(profile.sort_key, Some(ColumnKey::Size));
    assert!(!profile.sort_desc, "the saved size sort is ascending");

    state.sort.set(Sort::default());
    apply_event(
        state,
        WorkerEvent::ConnectionStateChanged(ConnectionState::Connected {
            server_id: "fixture-server".to_string(),
            version: "4.0.6".to_string(),
            free_disk_space: None,
        }),
    );
    assert_eq!(
        state.sort.read().clone(),
        Sort {
            key: ColumnKey::Size,
            desc: false,
        }
    );
    let restored = render(&mut dom);
    assert_rows_in_order(&restored, &["Beta", "Gamma", "Alpha"]);
    assert_sorted_header(&restored, "Size", '\u{25b4}');
}

/// The tracker status footer is a one-line summary plus a truncation note; the
/// per-indexer detail list only exists after the toggle is expanded.
#[test]
fn tracker_search_footer_stays_compact_until_expanded() {
    let mut dom = mount(search_overlay_root);
    let mut state = app_state();

    let before = render(&mut dom);
    assert!(
        !before.contains("tsearch__status"),
        "a closed overlay renders no status footer:\n{before}"
    );

    state.search_open.set(true);
    {
        let mut search = state.search.write();
        search.running = false;
        search.error = None;
        search.results = (0..7).map(release).collect();
        search.indexers = vec![
            IndexerSearchState {
                indexer_id: "a".to_string(),
                indexer_name: "Alpha Tracker".to_string(),
                count: 5,
                error: None,
            },
            IndexerSearchState {
                indexer_id: "b".to_string(),
                indexer_name: "Beta Tracker".to_string(),
                count: 0,
                error: None,
            },
            IndexerSearchState {
                indexer_id: "c".to_string(),
                indexer_name: "Gamma Tracker".to_string(),
                count: 0,
                error: Some("timed out".to_string()),
            },
        ];
        search.truncated = Some(Truncation {
            kept: 7,
            total: 1300,
        });
    }

    let markup = render(&mut dom);
    assert!(
        markup.contains("tsearch__status"),
        "the compact status footer is missing from:\n{markup}"
    );
    assert!(
        markup.contains("tsearch__status-bar"),
        "the status footer has no summary bar:\n{markup}"
    );
    assert!(
        markup.contains("7 results \u{b7} 1 of 3 trackers matched \u{b7} 1 failed"),
        "the summary does not count results, matches and failures:\n{markup}"
    );
    assert!(
        markup.contains("Showing the first 7 of 1300 releases."),
        "the truncation note is missing from:\n{markup}"
    );
    assert!(
        markup.contains("Tracker details \u{25be}"),
        "the collapsed details toggle is missing from:\n{markup}"
    );
    assert!(
        markup.contains("aria-expanded=\"false\""),
        "the details toggle does not start collapsed:\n{markup}"
    );
    assert!(
        !markup.contains("tsearch__status-list"),
        "the per-indexer list must not render until expanded:\n{markup}"
    );
    assert!(
        !markup.contains("Alpha Tracker: 5 results"),
        "per-indexer lines must stay out of the compact bar:\n{markup}"
    );
}
