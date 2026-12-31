use std::collections::HashSet;

use dioxus::core::spawn_forever;
use indexmap::IndexSet;
use jskit::time::now_ms;
use shared_protocol::intents::{SessionsRegistryClose, SessionsRegistryHandoff, SessionsRegistryWatch};
use shared_protocol::{
    ExternalSessionRow, ExternalSessionStatus, Intent, LiveSessionsState, RegistryState, RegistryViewer, SESSIONS_ATTENTION_TOPIC, SESSIONS_LIST_TOPIC,
    SESSIONS_LIVE_TOPIC, SESSIONS_REGISTRY_TOPIC, SessionAttentionState, SessionListRow, SessionListState, SessionOpened, SessionRowTarget,
    SessionsRegistryCloseArgs, SessionsRegistryHandoffArgs, SessionsRegistryWatchArgs,
};
use shared_session::{SessionRowIndicator, SessionSearchHit, agent_label};
use ui_base::icons::{ArrowDown, ArrowDownToLine, ChevronRight, PanelLeftClose, Search, Settings, SquarePen, Terminal, X};
use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::TouchEvent;

use super::app_mark::AppMark;
use super::icons::{Glyph, Icon};
use super::sheet::{ConfirmTone, Sheet, use_sheet_close};
use super::toast::toast_error;
use crate::device::touch_point;
use crate::hooks::{ConnectionState, Route, navigate, relative_time, route_href, use_connection};
use crate::storage::storage_key;

const GROUP_PREVIEW: usize = 6;
const REMEMBERED_GROUPS: usize = 200;
const NOW_INTERVAL_MS: u32 = 30_000;
const RECONNECT_CHECK_MS: u32 = 150;
const RECONNECT_LIMIT_MS: i64 = 6_000;
const PULL_LIMIT: f64 = 90.0;
const PULL_THRESHOLD: f64 = 60.0;
const REFRESHING_HEIGHT: f64 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidebarPlace {
    New,
    Settings,
}

fn connection_text(connection: ConnectionState) -> String {
    match connection {
        ConnectionState::Connecting => t!("Connecting to the Mac"),
        ConnectionState::Connected => t!("Connected to the Mac"),
        ConnectionState::Reconnecting => t!("Reconnecting"),
        ConnectionState::Unreachable => t!("Can't reach the Mac"),
    }
}

pub fn row_session_id(row: &SessionListRow) -> Option<&str> {
    match &row.target {
        SessionRowTarget::Live { id } => Some(id),
        SessionRowTarget::Past { hit, .. } => Some(&hit.session_id),
        SessionRowTarget::Registry { .. } => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CollapsedGroups(IndexSet<String>);

impl CollapsedGroups {
    pub fn parse(stored: Option<&str>) -> Self {
        let stored = stored.and_then(jskit::json::parse);
        let keys = stored.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
        CollapsedGroups(keys.map(str::to_owned).collect())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.0.contains(key)
    }

    pub fn toggle(&mut self, key: &str) {
        if !self.0.shift_remove(key) {
            self.0.insert(key.to_owned());
        }
    }

    pub fn encode(&self) -> String {
        let older = self.0.len().saturating_sub(REMEMBERED_GROUPS);
        jskit::json::stringify(&self.0.iter().skip(older).collect::<Vec<_>>())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShownGroup {
    pub key: String,
    pub title: String,
    pub warning: bool,
    pub rows: Vec<SessionListRow>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShownRows {
    pub groups: Vec<ShownGroup>,
    pub elsewhere: Vec<ExternalSessionRow>,
    pub total: usize,
}

fn has_needle(needle: &str, texts: [&str; 2]) -> bool {
    needle.is_empty() || texts.iter().any(|text| text.to_lowercase().contains(needle))
}

fn row_matches(needle: &str, row: &SessionListRow) -> bool {
    has_needle(needle, [&row.title, row.meta.as_deref().unwrap_or_default()])
}

pub fn shown_rows(list: Option<&SessionListState>, registry: Option<&RegistryState>, needle: &str) -> ShownRows {
    let (pinned, recent) = list.map(|list| (list.pinned.as_slice(), list.groups.as_slice())).unwrap_or_default();
    let everywhere = registry.map(|registry| registry.rows.as_slice()).unwrap_or_default();
    let all = || pinned.iter().chain(recent.iter().flat_map(|group| &group.rows));
    let waiting: Vec<_> = all().filter(|row| row.indicator == SessionRowIndicator::NeedsInput && row_matches(needle, row)).cloned().collect();
    let waiting_keys: HashSet<&str> = waiting.iter().map(|row| row.key.as_str()).collect();
    let rest = |rows: &[SessionListRow]| -> Vec<_> {
        rows.iter().filter(|row| !waiting_keys.contains(row.key.as_str()) && row_matches(needle, row)).cloned().collect()
    };

    let pinned_group = ShownGroup { key: "pinned".to_owned(), title: t!("Pinned"), warning: false, rows: rest(pinned) };
    let recent_groups = recent.iter().map(|group| {
        let title = if group.title.is_empty() { t!("Recent") } else { group.title.clone() };
        ShownGroup { key: group.key.clone(), title, warning: false, rows: rest(&group.rows) }
    });
    let following: Vec<_> = std::iter::once(pinned_group).chain(recent_groups).collect();
    let waiting_group = ShownGroup { key: "waiting".to_owned(), title: t!("Waiting for you"), warning: true, rows: waiting.clone() };
    ShownRows {
        groups: std::iter::once(waiting_group).chain(following).filter(|group| !group.rows.is_empty()).collect(),
        elsewhere: everywhere.iter().filter(|row| has_needle(needle, [&row.display_name, &row.directory_label])).cloned().collect(),
        total: all().count() + everywhere.len(),
    }
}

pub fn shown_archive(live: Option<&LiveSessionsState>, needle: &str) -> Vec<SessionSearchHit> {
    let archived = live.and_then(|live| live.archived.as_deref()).unwrap_or_default();
    archived.iter().filter(|hit| has_needle(needle, [&hit.title, &hit.directory_label])).cloned().collect()
}

pub fn preview_length(total: usize, whole: bool) -> usize {
    if whole { total } else { total.min(GROUP_PREVIEW) }
}

pub fn pull_distance(delta: f64) -> f64 {
    if delta > 0.0 { (delta * 0.5).min(PULL_LIMIT) } else { 0.0 }
}

fn joined(parts: [&str; 2]) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[derive(Clone, Copy, PartialEq)]
struct Pull {
    distance: Signal<f64>,
    refreshing: Signal<bool>,
}

fn use_pull_to_refresh(area: ElementRef) -> Pull {
    let core = use_core();
    let mut start = use_hook(|| CopyValue::new(None::<f64>));
    let mut distance = use_signal(|| 0.0);
    let mut refreshing = use_signal(|| false);
    let passive = ListenerOptions { capture: false, passive: Some(true) };
    let touch_y = |event: &web_sys::Event| Some(touch_point(&event.dyn_ref::<TouchEvent>()?.touches().get(0)?).1);
    let set_distance = move |next: f64| {
        let mut distance = distance;
        if *distance.peek() != next {
            distance.set(next);
        }
    };

    use_listener_with(Target::Element(area), "touchstart", passive, move |event| {
        let at_top = area.get().is_some_and(|area| area.scroll_y() <= 0.0);
        start.set(touch_y(&event).filter(|_| at_top));
    });
    use_listener_with(Target::Element(area), "touchmove", passive, move |event| {
        let Some(from) = start.cloned().filter(|_| !*refreshing.peek()) else { return };
        set_distance(pull_distance(touch_y(&event).unwrap_or(0.0) - from));
    });
    use_listener_with(Target::Element(area), "touchend", passive, move |_| {
        start.set(None);
        if *distance.peek() <= PULL_THRESHOLD {
            set_distance(0.0);
            return;
        }
        refreshing.set(true);
        distance.set(REFRESHING_HEIGHT);
        if let Some(client) = core.daemon_client() {
            client.drop_connection();
        }
        spawn(async move {
            let started = now_ms();
            loop {
                sleep(RECONNECT_CHECK_MS).await;
                if core.status() == ConnectionStatus::Open || now_ms() - started > RECONNECT_LIMIT_MS {
                    break;
                }
            }
            refreshing.set(false);
            distance.set(0.0);
        });
    });
    Pull { distance, refreshing }
}

fn watch_registry(core: Core, on: bool) {
    drop(core.intent(SessionsRegistryWatch::NAME, SessionsRegistryWatchArgs { viewer: RegistryViewer::Phone, on }, None));
}

#[component]
pub fn Sidebar(selected_id: Option<String>, current: Option<SidebarPlace>, on_hide: Option<EventHandler<()>>) -> Element {
    let core = use_core();
    let list = use_topic::<SessionListState>(SESSIONS_LIST_TOPIC);
    let live = use_topic::<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
    let registry = use_topic::<RegistryState>(SESSIONS_REGISTRY_TOPIC);
    let attention = use_topic::<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC);
    let connection = use_connection();
    let mut query = use_signal(String::new);
    let mut search_open = use_signal(|| false);
    let mut show_archived = use_signal(|| false);
    let more = use_signal(HashSet::<String>::new);
    let mut external = use_signal(|| None::<ExternalSessionRow>);
    let mut collapsed = use_signal(|| CollapsedGroups::parse(storage::get(&storage_key("collapsedGroups")).as_deref()));
    let now = use_now(NOW_INTERVAL_MS)();
    let search = use_element();
    let area = use_element();
    let pull = use_pull_to_refresh(area);

    use_layout(search_open(), move || {
        if *search_open.peek() {
            search.focus();
        }
    });
    let connected = connection == ConnectionState::Connected;
    use_layout(connected, move || {
        connected.then(|| {
            watch_registry(core, true);
            move || watch_registry(core, false)
        })
    });

    let needle = use_memo(move || jskit::text::trim(&query.read()).to_lowercase());
    let shown = use_memo(move || shown_rows(list.read().as_ref(), registry.read().as_ref(), &needle.read()));
    let archive = use_memo(move || shown_archive(live.read().as_ref(), &needle.read()));
    let toggle = use_callback(move |key: String| {
        let mut collapsed = collapsed.write();
        collapsed.toggle(&key);
        storage::set(&storage_key("collapsedGroups"), &collapsed.encode());
    });
    let mut close_search = move || {
        query.set(String::new());
        search_open.set(false);
    };

    let searching = !needle.read().is_empty();
    let is_collapsed = |key: &str| !searching && collapsed.read().contains(key);
    let count_of = |key: &str, total: usize| preview_length(total, searching || more.read().contains(key));
    let loaded = list.read().is_some();
    let shown = shown.read();
    let archive = archive.read();
    let registry = registry.read();
    let live = live.read();
    let unseen: HashSet<&str> = HashSet::new();
    let attention = attention.read();
    let unseen = attention.iter().flat_map(|attention| &attention.unseen).fold(unseen, |mut unseen, id| {
        unseen.insert(id);
        unseen
    });
    let archived_count = live.as_ref().and_then(|live| live.archived.as_ref()).map_or(0, Vec::len);
    let open_count = live.as_ref().map_or(0, |live| live.sessions.iter().filter(|session| session.is_running).count());
    let found = shown.groups.len() + shown.elsewhere.len() + if show_archived() { archive.len() } else { 0 };
    let nothing_found = loaded && shown.total > 0 && searching && found == 0;
    let trimmed = jskit::text::trim(&query.read()).to_owned();
    let pending_key = registry.as_ref().and_then(|registry| registry.pending_key.clone());
    let is_waiting = shown.groups.iter().any(|group| group.key == "waiting");
    let status = connection_text(connection);
    let open_text = if loaded && open_count > 0 {
        t!(" · {openCount, plural, one {# open session} other {# open sessions}}", openCount = open_count)
    } else {
        String::new()
    };
    let status_tone = match connection {
        ConnectionState::Connected => "success",
        ConnectionState::Unreachable => "danger",
        _ => "warning pulse",
    };
    let place = |own: SidebarPlace| if current == Some(own) { ("side-item selected", Some("page")) } else { ("side-item ", None) };
    let (new_class, new_current) = place(SidebarPlace::New);
    let (settings_class, settings_current) = place(SidebarPlace::Settings);
    let opened = external.read().as_ref().map(|opened| {
        let rows = registry.iter().flat_map(|registry| &registry.rows);
        rows.clone().find(|row| row.key == opened.key).unwrap_or(opened).clone()
    });

    rsx! {
        div { class: "side",
            div { class: "side-top",
                div { class: "side-brand",
                    AppMark { alert: is_waiting }
                    span { class: "side-brand-name", "soguem" }
                }
                nav { class: "side-nav", "aria-label": t!("Navigation"),
                    a { class: new_class, href: route_href(&Route::New), "aria-current": new_current,
                        Icon { icon: Glyph(SquarePen) }
                        span { class: "side-item-label", {t!("New session")} }
                        kbd { class: "side-item-key", "⌥N" }
                    }
                    a { class: settings_class, href: route_href(&Route::Settings), "aria-current": settings_current,
                        Icon { icon: Glyph(Settings) }
                        span { class: "side-item-label", {t!("Settings")} }
                    }
                }
            }

            div { onmounted: area.mount(), class: "side-scroll",
                div { class: "pull", height: "{pull.distance}px", "aria-hidden": "true",
                    if (pull.refreshing)() {
                        span { class: "spinner" }
                    } else {
                        Icon { icon: Glyph(ArrowDown), class_name: if (pull.distance)() > PULL_THRESHOLD { "armed" } else { "" } }
                    }
                }
                div { class: "side-head",
                    h2 { class: "side-head-title", {t!("Sessions")} }
                    button {
                        r#type: "button",
                        class: "icon-btn xs",
                        "aria-label": if search_open() { t!("Close search") } else { t!("Search sessions") },
                        "aria-expanded": "{search_open}",
                        onclick: move |_| {
                            if search_open() {
                                close_search();
                            } else {
                                search_open.set(true);
                            }
                        },
                        Icon { icon: Glyph(if search_open() { X } else { Search }) }
                    }
                }
                if search_open() {
                    div { class: "side-search",
                        div { class: "search",
                            Icon { icon: Glyph(Search) }
                            input {
                                onmounted: search.mount(),
                                r#type: "search",
                                placeholder: t!("Title or subtitle"),
                                value: "{query}",
                                "enterkeyhint": "search",
                                "aria-label": t!("Search sessions"),
                                oninput: move |event| query.set(event.value()),
                                onkeydown: move |event| {
                                    if event.key() != Key::Escape {
                                        return;
                                    }
                                    event.halt();
                                    if query.peek().is_empty() {
                                        close_search();
                                    } else {
                                        query.set(String::new());
                                    }
                                },
                            }
                            if !query.read().is_empty() {
                                button {
                                    r#type: "button",
                                    class: "icon-btn",
                                    "aria-label": t!("Clear search"),
                                    onclick: move |_| {
                                        query.set(String::new());
                                        search.focus();
                                    },
                                    Icon { icon: Glyph(X) }
                                }
                            }
                        }
                    }
                }

                if !loaded {
                    ListSkeleton {}
                }
                if loaded && shown.total == 0 {
                    div { class: "side-empty",
                        p { {t!("No sessions yet. Start a new session, or use soguem or Claude Code on the Mac, and they appear here.")} }
                    }
                }
                if nothing_found {
                    div { class: "side-empty",
                        p { {t!("No sessions match “{query}”. Search looks in titles and subtitles.", query = trimmed)} }
                        button { r#type: "button", class: "btn btn-ghost small", onclick: move |_| query.set(String::new()), {t!("Clear search")} }
                    }
                }

                for group in &shown.groups {
                    Group {
                        key: "{group.key}",
                        id: group.key.clone(),
                        title: group.title.clone(),
                        warning: group.warning,
                        collapsed: is_collapsed(&group.key),
                        on_toggle: toggle,
                        badge: group.rows.iter().map(|row| row.badge).sum::<i64>(),
                        working: group.rows.iter().any(|row| row.indicator == SessionRowIndicator::Working),
                        for row in &group.rows[..count_of(&group.key, group.rows.len())] {
                            SessionRow {
                                key: "{row.key}",
                                selected: row_session_id(row) == selected_id.as_deref(),
                                unseen: row.live_id.as_deref().is_some_and(|id| unseen.contains(id)),
                                row: row.clone(),
                            }
                        }
                        MoreRow { id: group.key.clone(), hidden: group.rows.len() - count_of(&group.key, group.rows.len()), more }
                    }
                }

                if !shown.elsewhere.is_empty() {
                    Group { id: "elsewhere", title: t!("Running elsewhere"), collapsed: is_collapsed("elsewhere"), on_toggle: toggle,
                        for row in &shown.elsewhere[..count_of("elsewhere", shown.elsewhere.len())] {
                            ExternalRow {
                                key: "{row.key}",
                                pending: pending_key.as_ref() == Some(&row.key),
                                now,
                                on_open: move |row| external.set(Some(row)),
                                row: row.clone(),
                            }
                        }
                        MoreRow { id: "elsewhere", hidden: shown.elsewhere.len() - count_of("elsewhere", shown.elsewhere.len()), more }
                    }
                }

                if show_archived() && !archive.is_empty() {
                    Group { id: "archived", title: tc!("pwa", "Archive"), collapsed: is_collapsed("archived"), on_toggle: toggle,
                        for hit in &archive[..count_of("archived", archive.len())] {
                            ArchivedRow { key: "{hit.session_id}", selected: selected_id.as_ref() == Some(&hit.session_id), now, hit: hit.clone() }
                        }
                        MoreRow { id: "archived", hidden: archive.len() - count_of("archived", archive.len()), more }
                    }
                }

                if archived_count > 0 {
                    div { class: "side-foot-actions",
                        button {
                            r#type: "button",
                            class: "btn btn-ghost small",
                            onclick: move |_| show_archived.toggle(),
                            "aria-pressed": "{show_archived}",
                            if show_archived() {
                                {t!("Hide archived sessions")}
                            } else {
                                {t!("Show {archivedCount, plural, one {# archived session} other {# archived sessions}}", archivedCount = archived_count)}
                            }
                        }
                    }
                }
                if let Some(message) = registry.as_ref().and_then(|registry| registry.error_message.as_ref()) {
                    p { class: "field-error", role: "alert", "{message}" }
                }
            }

            div { class: "side-foot",
                if let Some(on_hide) = on_hide {
                    button { r#type: "button", class: "icon-btn", onclick: move |_| on_hide.call(()), "aria-label": t!("Hide sidebar"), Icon { icon: Glyph(PanelLeftClose) } }
                }
                p { class: "side-status",
                    span { class: "dot {status_tone}", "aria-hidden": "true" }
                    span { "{status}" "{open_text}" }
                }
            }

            if let Some(row) = opened {
                ExternalSheet { pending: pending_key.as_ref() == Some(&row.key), row, on_close: move |()| external.set(None) }
            }
        }
    }
}

#[component]
fn MoreRow(#[props(into)] id: String, hidden: usize, more: Signal<HashSet<String>>) -> Element {
    let mut more = more;
    if hidden == 0 {
        return VNode::empty();
    }
    rsx! {
        button {
            r#type: "button",
            class: "side-row more",
            onclick: move |_| {
                more.write().insert(id.clone());
            },
            span { class: "side-row-line",
                span { class: "side-row-title", {t!("Show {hidden} more", hidden = hidden)} }
            }
        }
    }
}

#[component]
fn Group(
    #[props(into)] id: String,
    title: String,
    #[props(default)] warning: bool,
    collapsed: bool,
    on_toggle: EventHandler<String>,
    #[props(default)] badge: i64,
    #[props(default)] working: bool,
    children: Element,
) -> Element {
    let head_id = format!("group-{id}");
    let tone = if warning { "warning" } else { "" };
    rsx! {
        section { class: "side-group", "aria-labelledby": "{head_id}",
            div { class: "side-group-head",
                button { r#type: "button", class: "side-group-toggle {tone}", "aria-expanded": "{!collapsed}", onclick: move |_| on_toggle.call(id.clone()),
                    Icon { icon: Glyph(ChevronRight), class_name: "side-group-chevron" }
                    span { class: "side-group-title", id: "{head_id}", "{title}" }
                }
                if collapsed && (badge > 0 || working) {
                    span { class: "side-group-summary",
                        if badge > 0 {
                            span { class: "badge", "{badge}" }
                        } else {
                            span { class: "dot accent pulse", "aria-label": tc!("pwa", "Working") }
                        }
                    }
                }
            }
            div { class: "side-group-rows", hidden: collapsed, {children} }
        }
    }
}

fn row_indicator(row: &SessionListRow) -> Element {
    match row.indicator {
        SessionRowIndicator::NeedsInput => rsx! { span { class: "badge", "{row.badge.max(1)}" } },
        SessionRowIndicator::Working => rsx! { span { class: "dot accent pulse" } },
        SessionRowIndicator::Failed => rsx! { span { class: "dot danger" } },
        SessionRowIndicator::None if matches!(row.target, SessionRowTarget::Live { .. }) => rsx! { span { class: "dot open" } },
        SessionRowIndicator::Ended | SessionRowIndicator::None => VNode::empty(),
    }
}

pub fn row_label(row: &SessionListRow, unseen: bool) -> String {
    let mut label = format!("{}, {}", row.title, row.status_label);
    if let Some(meta) = &row.meta {
        label.push_str(", ");
        label.push_str(meta);
    }
    if row.archived == Some(true) {
        label.push_str(&t!(", archived"));
    }
    if unseen {
        label.push_str(&t!(", unread reply"));
    }
    label
}

#[component]
fn SessionRow(row: SessionListRow, selected: bool, unseen: bool) -> Element {
    let strong = if row.indicator == SessionRowIndicator::NeedsInput || unseen { "strong" } else { "" };
    let tone = if selected { "selected" } else { "" };
    let dim = if row.archived == Some(true) || matches!(row.target, SessionRowTarget::Past { .. }) { "dim" } else { "" };
    rsx! {
        a {
            href: row_session_id(&row).map(|id| route_href(&Route::session(id))),
            class: "side-row {tone} {dim}",
            "aria-current": selected.then_some("page"),
            "aria-label": row_label(&row, unseen),
            span { class: "side-row-line", "aria-hidden": "true",
                span { class: "side-row-title {strong}", "{row.title}" }
                if let Some(meta) = &row.meta {
                    RowMeta { meta: meta.clone() }
                }
            }
            span { class: "side-row-end", "aria-hidden": "true", {row_indicator(&row)} }
        }
    }
}

#[component]
fn RowMeta(meta: String) -> Element {
    rsx! {
        span { class: "side-row-meta",
            span { class: "side-row-meta-text", "{meta}" }
        }
    }
}

#[component]
fn ArchivedRow(hit: SessionSearchHit, selected: bool, now: i64) -> Element {
    let meta = joined([&hit.directory_label, &relative_time(hit.modified_at.0 as i64, now)]);
    let tone = if selected { "selected" } else { "" };
    rsx! {
        a {
            href: route_href(&Route::session(&hit.session_id)),
            class: "side-row dim {tone}",
            "aria-current": selected.then_some("page"),
            "aria-label": t!("{title}, archived, {meta}", title = hit.title, meta = meta.clone()),
            span { class: "side-row-line", "aria-hidden": "true",
                span { class: "side-row-title", "{hit.title}" }
                RowMeta { meta: meta.clone() }
            }
        }
    }
}

#[component]
fn ExternalRow(row: ExternalSessionRow, pending: bool, now: i64, on_open: EventHandler<ExternalSessionRow>) -> Element {
    let busy = row.status == Some(ExternalSessionStatus::Busy);
    let started = row.started_at.map(|at| relative_time(at, now)).unwrap_or_default();
    let meta = joined([&row.directory_label, &started]);
    let state = if busy { t!("running") } else { t!("idle") };
    let label = format!("{}, {} {state}, {meta}", row.display_name, agent_label(row.agent));
    let name = row.display_name.clone();
    rsx! {
        button { r#type: "button", class: "side-row", onclick: move |_| on_open.call(row.clone()), "aria-label": "{label}",
            span { class: "side-row-line", "aria-hidden": "true",
                span { class: "side-row-title", "{name}" }
                RowMeta { meta }
            }
            span { class: "side-row-end", "aria-hidden": "true",
                if pending {
                    span { class: "spinner" }
                } else {
                    span { class: if busy { "dot accent pulse" } else { "dot open" } }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExternalStep {
    Handoff,
    Close,
}

fn run_step(core: Core, step: ExternalStep, key: String) {
    spawn_forever(async move {
        match step {
            ExternalStep::Handoff => {
                let args = SessionsRegistryHandoffArgs { key: key.clone() };
                match core.intents().call_keyed::<SessionOpened>(SessionsRegistryHandoff::NAME, args, &format!("sessions.registry.handoff:{key}")).await {
                    Ok(SessionOpened { id }) => navigate(&Route::session(id), false),
                    Err(error) => toast_error(&error, t!("Couldn't take over the session. Make sure the Mac is awake and tap again.")),
                }
            }
            ExternalStep::Close => {
                let args = SessionsRegistryCloseArgs { key: key.clone() };
                if let Err(error) = core.intent(SessionsRegistryClose::NAME, args, Some(&format!("sessions.registry.close:{key}"))).await {
                    toast_error(&error, t!("Couldn't end the session. Tap again."));
                }
            }
        }
    });
}

#[component]
fn ExternalSheet(row: ExternalSessionRow, pending: bool, on_close: EventHandler<()>) -> Element {
    let core = use_core();
    let mut confirm = use_signal(|| None::<ExternalStep>);
    let title = match confirm() {
        Some(ExternalStep::Handoff) => t!("Take over in the app?"),
        Some(ExternalStep::Close) => t!("End the original session?"),
        None => row.display_name.clone(),
    };
    let body = match confirm() {
        None => {
            let place = if row.cwd.is_empty() { &row.directory_label } else { &row.cwd };
            let note = if row.pid.is_some() {
                t!(
                    "It's running outside the app, for example in a terminal. Taking it over ends the original process and continues the conversation in this app."
                )
            } else {
                t!("It's active outside the app. Taking it over continues the conversation in this app.")
            };
            rsx! {
                div { class: "menu-summary",
                    p { class: "menu-title", {t!("{agent} session running elsewhere", agent = agent_label(row.agent))} }
                    p { class: "menu-path",
                        bdi { "{place}" }
                    }
                }
                p { class: "sheet-note", "{note}" }
                ExternalActions { pending, on_confirm: move |step| confirm.set(Some(step)), row }
            }
        }
        Some(step) => {
            let (text, label, tone) = match step {
                ExternalStep::Handoff => (row.handoff_confirmation, t!("Take over"), ConfirmTone::Primary),
                ExternalStep::Close => (row.close_confirmation, t!("End"), ConfirmTone::Danger),
            };
            let key = row.key;
            rsx! {
                ExternalConfirm {
                    text: text.unwrap_or_default(),
                    label,
                    tone,
                    on_confirm: move |()| run_step(core, step, key.clone()),
                    on_cancel: move |()| confirm.set(None),
                }
            }
        }
    };
    rsx! {
        Sheet { title, on_close, {body} }
    }
}

#[component]
fn ExternalActions(row: ExternalSessionRow, pending: bool, on_confirm: EventHandler<ExternalStep>) -> Element {
    let core = use_core();
    let close = use_sheet_close();
    let (can_handoff, can_close) = (row.can_handoff, row.can_close);
    let start = use_callback(move |step: ExternalStep| {
        let confirmation = match step {
            ExternalStep::Handoff => &row.handoff_confirmation,
            ExternalStep::Close => &row.close_confirmation,
        };
        if pending {
        } else if confirmation.is_some() {
            on_confirm.call(step);
        } else {
            run_step(core, step, row.key.clone());
            close.call(());
        }
    });
    rsx! {
        div { class: "group",
            if can_handoff {
                button { r#type: "button", class: "group-row", "aria-disabled": pending.then_some("true"), onclick: move |_| start.call(ExternalStep::Handoff),
                    span { class: "row-tile",
                        if pending {
                            span { class: "spinner" }
                        } else {
                            Icon { icon: Glyph(ArrowDownToLine) }
                        }
                    }
                    span { class: "row-text",
                        span { class: "row-title", {t!("Take over in the app")} }
                        span { class: "row-sub", {t!("Continue the conversation on this device")} }
                    }
                }
            }
            if can_close {
                button { r#type: "button", class: "group-row", "aria-disabled": pending.then_some("true"), onclick: move |_| start.call(ExternalStep::Close),
                    span { class: "row-tile", Icon { icon: Glyph(Terminal) } }
                    span { class: "row-text",
                        span { class: "row-title", {t!("End original session")} }
                        span { class: "row-sub", {t!("Ends that process")} }
                    }
                }
            }
            if !can_handoff && !can_close {
                p { class: "sheet-note", {t!("This session can't be taken over or ended.")} }
            }
        }
    }
}

#[component]
fn ExternalConfirm(text: String, label: String, tone: ConfirmTone, on_confirm: EventHandler<()>, on_cancel: EventHandler<()>) -> Element {
    let close = use_sheet_close();
    rsx! {
        div { class: "sheet-prose",
            p { "{text}" }
        }
        div { class: "sheet-actions inline",
            button { r#type: "button", class: "btn btn-secondary", onclick: move |_| on_cancel.call(()), "data-autofocus": "", {t!("Cancel")} }
            button {
                r#type: "button",
                class: tone.button_class(),
                onclick: move |_| {
                    on_confirm.call(());
                    close.call(());
                },
                "{label}"
            }
        }
    }
}

#[component]
fn ListSkeleton() -> Element {
    rsx! {
        div { class: "side-group", role: "status",
            span { class: "sr-only", {t!("Loading sessions from the Mac…")} }
            div { class: "skeleton-head", "aria-hidden": "true" }
            for width in ["72%", "56%", "64%", "48%"] {
                div { key: "{width}", class: "side-row skeleton", "aria-hidden": "true",
                    span { class: "skeleton-line", width }
                }
            }
        }
    }
}
