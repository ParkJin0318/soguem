use dioxus::core::spawn_forever;
use dioxus::html::events::{ondragleave, ondragover, ondrop};
use shared_protocol::protocol::{
    MeetingHeaderRow, MeetingImportReply, MeetingItemRow, MeetingListRow, MeetingStartReply, MeetingStatus, MeetingsImportArgs, MeetingsListValue,
    MeetingsSessionValue, RecordingPhase,
};
use ui_base::icons::{FileUp, Mic, Search};
use ui_base::prelude::*;
use ui_kit::ui::{
    AnimatedLayout, Banner, BannerStatus, EmptyState, ItemAlign, ItemDensity, List, ListItem, Text, TextColor, TextInput, TextInputType, TextType, TextWeight,
    use_animated_layout,
};
use ui_kit::{Appear, Button, ButtonVariant, Chip, DetailColumn, InlineError, ListColumn, ListDetail, MarkedPart, MarkedText, PageHeader, Spinner};
use wasm_bindgen::JsCast;

use crate::detail::{MeetingDetailView, chip_role};
use crate::error_sink::use_error_sink;
use crate::fixture_route::fixture_requested;
use crate::meter::{Elapsed, RecordingPulse};
use crate::recording::{RecordingControls, RecordingScreen};

fn native_drag(event: &DragEvent) -> Option<web_sys::DragEvent> {
    event.native()?.dyn_into().ok()
}

fn carries_files(event: &DragEvent) -> bool {
    let types = native_drag(event).and_then(|event| event.data_transfer()).map(|data| data.types());
    types.is_some_and(|types| types.iter().any(|kind| kind.as_string().as_deref() == Some("Files")))
}

fn leaves_column(event: &DragEvent) -> bool {
    let column = event.native_target().and_then(|target| target.closest(".mt-list-column").ok().flatten());
    let related = native_drag(event).and_then(|event| event.related_target());
    !column.is_some_and(|column| column.contains_target(related.as_ref()))
}

fn dropped_path(event: &DragEvent) -> Option<String> {
    let file = native_drag(event)?.data_transfer()?.files()?.get(0)?;
    shell::bridge()?.path_for_file(&file).filter(|path| !path.is_empty())
}

#[component]
pub fn MeetingsView(active: bool, focus_meeting_id: Option<String>, on_focus_consumed: Option<EventHandler<()>>) -> Element {
    let core = use_core();
    let list = use_topic::<MeetingsListValue>("meetings.list");
    let session = use_topic::<MeetingsSessionValue>("meetings.session");
    let mut selected = use_signal(|| None::<String>);
    let mut reading = use_signal(|| false);
    let open = use_callback(move |id: String| {
        selected.set(Some(id));
        reading.set(true);
    });
    let mut query = use_signal(String::new);
    let (error, on_error) = use_error_sink();
    use_mount(move || {
        if fixture_requested()
            && let Some(client) = core.daemon_client()
        {
            crate::dev_fixture::install(&client);
        }
    });

    let searching = !jskit::text::trim(&query.read()).is_empty();
    let found = use_live_search::<MeetingsListValue>("meetings.search", &query.read(), json!({}), LiveSearchOptions::default(), list());
    let shown_list = if searching { found.data } else { list() };
    let selected_row = selected().and_then(|selected| {
        list.read().as_ref()?.rows.iter().find_map(|row| match row {
            MeetingListRow::Meeting(row) if row.id == selected => Some(row.clone()),
            _ => None,
        })
    });

    use_layout((focus_meeting_id.clone(), on_focus_consumed), move || {
        let Some(id) = focus_meeting_id else { return };
        open.call(id);
        if let Some(on_focus_consumed) = on_focus_consumed {
            on_focus_consumed.call(());
        }
    });

    let start = use_keyed_intent("meetings.start", "meetings.start");
    let import_file = use_keyed_intent("meetings.import", "meetings.import");
    let (starting, importing) = (start.pending, import_file.pending);
    let session = session();
    let phase = session.as_ref().map_or(RecordingPhase::Idle, |session| session.phase);
    let recording_id = session.as_ref().and_then(|session| session.recording.as_ref()).map(|clock| clock.meeting_id.clone());
    let mut dropping = use_signal(|| false);

    let import = move |path: String| {
        on_error.attempt(import_file.run::<MeetingImportReply>(MeetingsImportArgs { path }), move |reply| open.call(reply.meeting_id));
    };
    let import_path = use_callback(import.clone());
    let choose = move |_: MouseEvent| {
        let Some(bridge) = shell::bridge() else { return };
        let import = import.clone();
        spawn_forever(async move {
            if let Ok(Some(path)) = bridge.choose_file(None).await {
                import(path);
            }
        });
    };
    let over = use_callback(move |event: DragEvent| {
        if carries_files(&event) {
            event.prevent_default();
            if !*dropping.peek() {
                dropping.set(true);
            }
        }
    });
    let leave = use_callback(move |event: DragEvent| {
        if leaves_column(&event) {
            dropping.set(false);
        }
    });
    let land = use_callback(move |event: DragEvent| {
        dropping.set(false);
        if let Some(path) = dropped_path(&event) {
            event.prevent_default();
            import_path.call(path);
        }
    });
    let start_recording = move |_: MouseEvent| {
        on_error.attempt(start.run::<MeetingStartReply>(json!({})), move |reply| {
            if let Some(id) = reply.meeting_id {
                open.call(id);
            }
        });
    };

    let subtitle = match (&shown_list, searching) {
        (None, true) => Some(t!("Searching…")),
        (Some(found), true) => Some(t!("Found {count, plural, one {# result} other {# results}}", count = found.count)),
        (list, false) => list.as_ref().map(|list| t!("{count, plural, one {# meeting} other {# meetings}}", count = list.count)),
    };
    let loading = shown_list.is_none();
    let rows = shown_list.map(|list| list.rows).unwrap_or_default();
    let live = session.clone().filter(|session| session.phase != RecordingPhase::Idle);
    let shown = reading() && selected_row.is_some();
    let actions = match live {
        None => rsx! {
            if shell::bridge().is_some() {
                Button {
                    variant: ButtonVariant::Ghost,
                    title: t!("Import an audio or video recording as a meeting and transcribe it. You can also drop files on the list."),
                    pending: importing,
                    on_click: choose,
                    FileUp { size: 16 }
                    {t!("Import")}
                }
            }
            Button { variant: ButtonVariant::Primary, pending: starting, disabled: session.is_none(), on_click: start_recording,
                Mic { size: 16 }
                {t!("Start recording")}
            }
        },
        Some(session) => rsx! {
            if let Some(id) = recording_id.clone() {
                Button { variant: ButtonVariant::Ghost, title: t!("Open the recording screen."), on_click: move |_| open.call(id.clone()),
                    LiveTag { session: session.clone(), active }
                }
            }
            RecordingControls { session, on_error }
        },
    };
    let column = vec![Attribute::new("data-dropping", dropping().to_string(), None, false), ondragover(over), ondragleave(leave), ondrop(land)];
    let recording_in_view = session.clone().filter(|_| selected_row.as_ref().is_some_and(|row| row.status == MeetingStatus::Recording));

    rsx! {
        div { class: "mt-page",
            ListDetail { open: shown, on_back: move |()| reading.set(false), back_label: t!("Meetings"),
                ListColumn { class: "mt-list-column", label: t!("Meeting list"), attributes: column,
                    PageHeader { title: rsx! { {t!("Meetings")} }, subtitle: subtitle.map(|subtitle| rsx! { "{subtitle}" }), divider: false, {actions} }
                    div { class: "mt-search",
                        TextInput {
                            label: t!("Search meetings"),
                            is_label_hidden: true,
                            width: "100%",
                            r#type: TextInputType::Search,
                            start_icon: rsx! { Search { size: 14 } },
                            has_clear: true,
                            placeholder: t!("Search titles, summaries and transcripts by meaning"),
                            value: query(),
                            on_change: move |next| query.set(next),
                            is_loading: found.pending,
                        }
                    }
                    if let Some(message) = error.clone().filter(|_| !shown) {
                        div { class: "mt-list-error",
                            InlineError { message, on_dismiss: move |()| on_error.clear() }
                        }
                    }
                    MeetingList {
                        rows,
                        loading,
                        searching,
                        search_pending: found.pending,
                        selected: selected(),
                        recording_id,
                        paused: phase == RecordingPhase::Paused,
                        on_select: open,
                    }
                    if let Some(session) = session {
                        SetupGuidance { session }
                    }
                }
                DetailColumn {
                    if let Some(message) = error.filter(|_| shown) {
                        div { class: "mt-detail-error page-column",
                            InlineError { message, on_dismiss: move |()| on_error.clear() }
                        }
                    }
                    for row in selected_row {
                        Appear { key: "{row.id}:{row.status == MeetingStatus::Recording}", class: "mt-detail-wrap page-column",
                            if let Some(session) = recording_in_view.clone() {
                                RecordingScreen { row, session, active: active && shown, on_error }
                            } else {
                                MeetingDetailView { row, active: active && shown }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn LiveTag(session: MeetingsSessionValue, active: bool) -> Element {
    rsx! {
        span { class: "mt-live-tag",
            RecordingPulse { active: session.phase == RecordingPhase::Recording }
            if let Some(clock) = session.recording {
                Elapsed { clock, active, class: "mt-live-clock" }
            } else {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary,
                    if session.phase == RecordingPhase::Finishing { {t!("Finishing")} } else { {t!("Preparing")} }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct RowGroup {
    header: Option<MeetingHeaderRow>,
    rows: Vec<MeetingItemRow>,
}

fn group_rows(rows: Vec<MeetingListRow>) -> Vec<RowGroup> {
    let mut groups: Vec<RowGroup> = Vec::new();
    for row in rows {
        match row {
            MeetingListRow::Header(header) => groups.push(RowGroup { header: Some(header), rows: Vec::new() }),
            MeetingListRow::Meeting(row) => match groups.last_mut() {
                Some(group) => group.rows.push(row),
                None => groups.push(RowGroup { header: None, rows: vec![row] }),
            },
        }
    }
    groups.retain(|group| !group.rows.is_empty());
    groups
}

#[component]
fn MeetingList(
    rows: Vec<MeetingListRow>,
    loading: bool,
    searching: bool,
    search_pending: bool,
    selected: Option<String>,
    recording_id: Option<String>,
    paused: bool,
    on_select: EventHandler<String>,
) -> Element {
    let scroller = use_element();
    let animated_layout = use_animated_layout(scroller);
    let groups = group_rows(rows);
    let empty = !loading && groups.is_empty();
    rsx! {
        div { class: "scroll mt-list", onmounted: move |event| scroller.assign(&event),
            for group in groups {
                MeetingGroup {
                    key: "{group.header.as_ref().map_or(\"rows\", |header| header.id.as_str())}",
                    group,
                    animated_layout,
                    selected: selected.clone(),
                    recording_id: recording_id.clone(),
                    paused,
                    on_select,
                }
            }
            if loading {
                div { class: "mt-list-note", Spinner {} }
            }
            if empty && !searching {
                EmptyState {
                    title: rsx! { {t!("No meetings yet.")} },
                    description: rsx! { {t!("Record with [Start recording], or drop a recording file on this list.")} },
                    is_compact: true,
                }
            }
            if empty && searching && !search_pending {
                EmptyState { title: rsx! { {t!("No results.")} }, description: rsx! { {t!("Try different words.")} }, is_compact: true }
            }
        }
    }
}

#[component]
fn MeetingGroup(
    group: RowGroup,
    animated_layout: AnimatedLayout,
    selected: Option<String>,
    recording_id: Option<String>,
    paused: bool,
    on_select: EventHandler<String>,
) -> Element {
    let head_id = use_id();
    let count = group.rows.len();
    let labelled = group.header.is_some().then(|| head_id.clone());
    rsx! {
        section { class: "mt-group", "aria-labelledby": labelled,
            if let Some(header) = group.header {
                div { class: "mt-group-head", id: "{head_id}",
                    Text { r#type: TextType::Supporting, color: TextColor::Tertiary, weight: TextWeight::Medium, "{header.title}" }
                    Text { r#type: TextType::Supporting, color: TextColor::Tertiary, has_tabular_numbers: true, "{count}" }
                }
            }
            List { density: ItemDensity::Compact, animated_layout, class: "mt-rows",
                for row in group.rows {
                    ListRow {
                        key: "{row.id}",
                        selected: selected.as_ref() == Some(&row.id),
                        paused: paused && recording_id.as_ref() == Some(&row.id),
                        row,
                        on_select,
                    }
                }
            }
        }
    }
}

#[component]
fn ListRow(row: MeetingItemRow, selected: bool, paused: bool, on_select: EventHandler<String>) -> Element {
    let recording = row.status == MeetingStatus::Recording;
    let working = matches!(row.status, MeetingStatus::Transcribing | MeetingStatus::Summarizing);
    let chip = row.shows_chip.then_some(row.chip);
    let description = match row.r#match {
        Some(parts) => {
            let parts: Vec<MarkedPart> = parts.into_iter().map(|part| MarkedPart { text: part.text, mark: part.mark == Some(true) }).collect();
            rsx! {
                span { class: "mt-row-match", MarkedText { parts } }
            }
        }
        None => rsx! {
            span { class: "mt-row-meta",
                span { class: "truncate", "{row.meta_text}" }
                if let Some(loss) = row.loss_label {
                    span { class: "mt-loss mt-row-loss", "{loss}" }
                }
            }
        },
    };
    let end_content = (chip.is_some() || recording || working).then(|| {
        rsx! {
            span { class: "mt-row-status",
                if recording {
                    RecordingPulse { active: !paused }
                } else if working {
                    Spinner { size: 12 }
                }
                if let Some(chip) = chip {
                    Chip { role: chip_role(chip.role), "{chip.label}" }
                }
            }
        }
    });
    let id = row.id.clone();
    rsx! {
        ListItem {
            item_key: row.id,
            is_selected: selected,
            on_click: move |_| on_select.call(id.clone()),
            align: ItemAlign::FirstLine,
            class: "mt-row rounded-xl",
            label: rsx! { Text { max_lines: 1, weight: TextWeight::Medium, class: "mt-row-title", "{row.title}" } },
            description,
            end_content,
        }
    }
}

#[component]
fn SetupGuidance(session: MeetingsSessionValue) -> Element {
    let missing = session.diarization.filter(|diarization| !diarization.is_ready);
    if session.notices.is_empty() && missing.is_none() {
        return VNode::empty();
    }
    rsx! {
        div { class: "mt-setup",
            for (key, notice) in with_keys(session.notices, String::clone) {
                Banner { key: "{key}", status: BannerStatus::Warning, title: rsx! { span { class: "selectable", "{notice}" } } }
            }
            if let Some(missing) = missing {
                Banner {
                    status: BannerStatus::Warning,
                    title: rsx! { span { class: "selectable", title: missing.help, {t!("Speaker separation: {status}", status = missing.status)} } },
                    description: missing.detail.map(|detail| rsx! { span { class: "selectable", "{detail}" } }),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use jskit::json;
    use serde::Deserialize;

    use super::*;

    #[derive(Deserialize)]
    struct Case {
        rows: Vec<MeetingListRow>,
        groups: Vec<(Option<String>, Vec<String>)>,
    }

    #[test]
    fn 목록을_머리글마다_묶고_빈_묶음은_뺀다() {
        let golden = json::parse(include_str!("../tests/golden/logic.json")).unwrap();
        for case in Vec::<Case>::deserialize(&golden["groups"]).unwrap() {
            let groups = group_rows(case.rows);
            let ids = groups.into_iter().map(|group| (group.header.map(|header| header.id), group.rows.into_iter().map(|row| row.id).collect::<Vec<_>>()));
            assert_eq!(ids.collect::<Vec<_>>(), case.groups);
        }
    }
}
