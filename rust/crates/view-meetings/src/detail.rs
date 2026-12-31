use std::rc::Rc;

use jskit::num;
use shared_protocol::IDArgs;
use shared_protocol::protocol::{
    MEETING_TIME_LINK_PREFIX, MeetingChipRole, MeetingDetail, MeetingDocumentKind, MeetingDocumentReply, MeetingItemRow, MeetingReprocessReply, MeetingStatus,
    MeetingsDocumentArgs, MeetingsRenameArgs, MeetingsReprocessArgs,
};
use ui_base::icons::{Copy as CopyIcon, Download, FileText, Pause, Pencil, Play, RefreshCw, Trash2, Volume2};
use ui_base::prelude::*;
use ui_kit::ui::{
    Alignment, Avatar, AvatarGroup, AvatarSize, Badge, BadgeVariant, Banner, BannerStatus, ButtonSize, ControlSize, DropdownMenuItemData, DropdownMenuOption,
    DropdownMenuSection, Heading, MenuItemVariant, MoreMenu, Skeleton, Slider, SliderValueDisplay, Tab, TabList, Text, TextColor, TextType,
};
use ui_kit::{Appear, Button, ButtonVariant, Chip, ConfirmDialog, IconButton, InlineError, LinkPress, Markdown, Role, Size, Spinner, TextField};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;

use crate::error_sink::{ErrorSink, use_error_sink};
use crate::helpers::{player_time_text, recording_url, spoken_count};
use crate::transcript::{DetailRef, TranscriptJump, TranscriptTab, media};

jskit::string_enum! {
    enum DetailTab { Summary = "summary", Transcript = "transcript" }
}

const TAB_PANEL: &str = "meeting-detail-panel";
const SPEAKER_AVATARS: usize = 4;

pub fn chip_role(role: MeetingChipRole) -> Option<Role> {
    match role {
        MeetingChipRole::Neutral => None,
        MeetingChipRole::Accent => Some(Role::Accent),
        MeetingChipRole::Blue => Some(Role::Blue),
        MeetingChipRole::Green => Some(Role::Green),
        MeetingChipRole::Red => Some(Role::Red),
    }
}

fn use_detail(query: Query<MeetingDetail>) -> Option<DetailRef> {
    let mut kept = use_hook(|| CopyValue::new((0u64, None::<DetailRef>)));
    let version = query.version();
    if kept.peek().0 != version {
        kept.set((version, query.data().map(|detail| DetailRef(Rc::new(detail)))));
    }
    kept.read().1.clone()
}

#[component]
pub fn MeetingDetailView(row: MeetingItemRow, active: bool) -> Element {
    let query = use_query_with::<MeetingDetail>("meetings.detail", Some(IDArgs { id: row.id.clone() }), row.rev);
    let mut tab = use_signal(|| DetailTab::Summary);
    let mut jump = use_signal(|| None::<TranscriptJump>);
    let (error, on_error) = use_error_sink();
    let audio = use_element();
    let seek = use_callback(move |seconds: f64| {
        if let Some(audio) = media(audio) {
            audio.set_current_time(seconds);
        }
    });
    let jump_to = use_callback(move |seconds: f64| {
        seek.call(seconds);
        let nonce = jump.peek().map_or(0, |jump| jump.nonce) + 1;
        jump.set(Some(TranscriptJump { seconds, nonce }));
        tab.set(DetailTab::Transcript);
    });
    let on_changed = use_callback(move |()| query.refetch());

    let Some(detail) = use_detail(query) else {
        let error = query.error();
        return rsx! {
            div { class: "mt-detail",
                header { class: "mt-detail-head",
                    div { class: "mt-title-row",
                        Heading { level: 2, max_lines: 2, class: "mt-title selectable", "{row.title}" }
                    }
                    div { class: "mt-meta-row",
                        Chip { role: chip_role(row.chip.role), "{row.chip.label}" }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, class: "mt-meta-text", "{row.meta_text}" }
                    }
                    if let Some(message) = error.clone() {
                        InlineError { message, on_retry: on_changed }
                    }
                }
                if error.is_none() {
                    div { class: "mt-skeleton", "aria-label": tc!("meetings", "Loading"),
                        Skeleton { width: 180, height: 20 }
                        Skeleton { width: "90%", height: 14 }
                        Skeleton { width: "75%", height: 14 }
                        Skeleton { width: "82%", height: 14 }
                    }
                }
            }
        };
    };

    let current = tab();
    let panels = detail.has_content.then_some(current);
    rsx! {
        div { class: "mt-detail",
            DetailHeader { detail: detail.clone(), tab: current, on_tab: move |next| tab.set(next), error, on_error, on_changed }
            div { class: "mt-detail-body",
                for current in panels {
                    Appear {
                        key: "{current.as_str()}",
                        class: "mt-tab-body",
                        id: TAB_PANEL,
                        role: "tabpanel",
                        "aria-label": if current == DetailTab::Summary { t!("Summary") } else { t!("Transcript") },
                        if current == DetailTab::Summary {
                            SummaryTab { detail: detail.clone(), on_jump: jump_to }
                        } else {
                            TranscriptTab { detail: detail.clone(), audio, jump: jump(), on_seek: seek, on_error, on_changed }
                        }
                    }
                }
            }
            if let Some(path) = detail.audio_path.clone() {
                PlayerBar { path, audio, active }
            }
        }
    }
}

fn icon_item(id: &str, label: String, icon: Element, on_click: EventHandler<MouseEvent>, is_disabled: bool) -> DropdownMenuItemData {
    DropdownMenuItemData { id: Some(id.to_owned()), icon: Some(icon), on_click: Some(on_click), is_disabled, ..DropdownMenuItemData::new(label) }
}

async fn copy_text(text: String) -> Result<()> {
    let navigator = window().navigator();
    if !js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|clipboard| clipboard.is_object()) {
        bail!("Cannot read properties of undefined (reading 'writeText')");
    }
    let clipboard = navigator.clipboard();
    match JsFuture::from(clipboard.write_text(&text)).await {
        Ok(_) => Ok(()),
        Err(error) => bail!("{}", shell::js_message(&error)),
    }
}

fn save_file(reply: &MeetingDocumentReply) -> Option<()> {
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("text/markdown;charset=utf-8");
    let blob = web_sys::Blob::new_with_str_sequence_and_options(&js_sys::Array::of1(&reply.text.as_str().into()), &options).ok()?;
    let url = web_sys::Url::create_object_url_with_blob(&blob).ok()?;
    let link: web_sys::HtmlAnchorElement = document().create_element("a").ok()?.unchecked_into();
    link.set_href(&url);
    link.set_download(&reply.file_name);
    link.click();
    ScopeHandle::root().run(|| {
        after(10_000, move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        });
    });
    Some(())
}

#[component]
fn DetailHeader(
    detail: DetailRef,
    tab: DetailTab,
    on_tab: EventHandler<DetailTab>,
    error: Option<String>,
    on_error: ErrorSink,
    on_changed: EventHandler<()>,
) -> Element {
    let intents = use_intent();
    let mut confirming = use_signal(|| false);
    let remove = use_keyed_intent("meetings.delete", format!("meetings.delete:{}", detail.id));
    let reprocess = use_keyed_intent("meetings.reprocess", format!("meetings.reprocess:{}", detail.id));
    let (removing, redoing) = (remove.pending, reprocess.pending);
    let lines = spoken_count(&detail.transcript.lines);

    let id = detail.id.clone();
    let run_reprocess = use_callback(move |(summary_only, normalize): (Option<bool>, bool)| {
        let args = MeetingsReprocessArgs { id: id.clone(), summary_only, normalize: normalize.then_some(true) };
        on_error.attempt(reprocess.run::<MeetingReprocessReply>(args), move |reply| {
            if !reply.started {
                on_changed.call(());
            }
        });
    });
    let id = detail.id.clone();
    let copy = use_callback(move |kind: MeetingDocumentKind| {
        let document = intents.call::<MeetingDocumentReply>("meetings.document", MeetingsDocumentArgs { id: id.clone(), kind });
        on_error.attempt(async move { copy_text(document.await?.text).await }, drop);
    });
    let id = detail.id.clone();
    let save = use_callback(move |_: MouseEvent| {
        let args = MeetingsDocumentArgs { id: id.clone(), kind: MeetingDocumentKind::Markdown };
        let document = intents.call::<MeetingDocumentReply>("meetings.document", args);
        on_error.attempt(async move { document.await.map(|reply| save_file(&reply)) }, drop);
    });
    let redo_summary = use_callback(move |_: MouseEvent| run_reprocess.call((Some(true), false)));
    let redo_transcript = use_callback(move |_: MouseEvent| run_reprocess.call((Some(false), false)));
    let redo_normalize = use_callback(move |_: MouseEvent| run_reprocess.call((Some(false), true)));
    let copy_summary = use_callback(move |_: MouseEvent| copy.call(MeetingDocumentKind::Summary));
    let copy_transcript = use_callback(move |_: MouseEvent| copy.call(MeetingDocumentKind::Transcript));
    let copy_markdown = use_callback(move |_: MouseEvent| copy.call(MeetingDocumentKind::Markdown));
    let confirm = use_callback(move |_: MouseEvent| confirming.set(true));

    let mut menu: Vec<DropdownMenuOption> = Vec::new();
    let mut redo: Vec<DropdownMenuItemData> = Vec::new();
    if detail.can_reprocess {
        redo.push(icon_item("summary", t!("Redo summary"), rsx! { RefreshCw { size: 16 } }, redo_summary, redoing));
        redo.push(icon_item("transcript", t!("Redo from transcript"), rsx! { FileText { size: 16 } }, redo_transcript, redoing));
    }
    if let Some(retry) = &detail.normalize_retry {
        let help = retry.help.clone();
        redo.push(DropdownMenuItemData {
            description: Some(rsx! { "{help}" }),
            ..icon_item("normalize", retry.label.clone(), rsx! { Volume2 { size: 16 } }, redo_normalize, redoing)
        });
    }
    if !redo.is_empty() {
        menu.push(DropdownMenuOption::Section(DropdownMenuSection { id: Some("redo".to_owned()), title: Some(t!("Reprocess")), items: redo }));
    }
    if detail.has_content {
        let mut out: Vec<DropdownMenuItemData> = Vec::new();
        if detail.has_summary {
            out.push(icon_item("copy-summary", t!("Copy summary"), rsx! { CopyIcon { size: 16 } }, copy_summary, false));
        }
        if detail.has_transcript {
            out.push(icon_item("copy-transcript", t!("Copy transcript"), rsx! { CopyIcon { size: 16 } }, copy_transcript, false));
        }
        out.push(icon_item("copy-markdown", t!("Copy all (markdown)"), rsx! { CopyIcon { size: 16 } }, copy_markdown, false));
        out.push(icon_item("save", t!("Save as markdown…"), rsx! { Download { size: 16 } }, save, false));
        menu.push(DropdownMenuOption::Section(DropdownMenuSection { id: Some("export".to_owned()), title: Some(t!("Export")), items: out }));
    }
    if !menu.is_empty() {
        menu.push(DropdownMenuOption::Divider);
    }
    menu.push(DropdownMenuOption::Item(DropdownMenuItemData {
        variant: MenuItemVariant::Destructive,
        ..icon_item("delete", t!("Delete meeting…"), rsx! { Trash2 { size: 16 } }, confirm, removing)
    }));

    let more = rsx! {
        MoreMenu { label: t!("Reprocess, export, delete"), size: ButtonSize::Sm, items: menu, alignment: Alignment::End, is_disabled: removing }
    };
    let id = detail.id.clone();
    rsx! {
        header { class: "mt-detail-head",
            TitleRow { detail: detail.clone(), on_error, trailing: more }
            div { class: "mt-meta-row",
                Chip { role: chip_role(detail.chip.role), "{detail.chip.label}" }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, class: "mt-meta-text selectable", "{detail.meta_text}" }
                Speakers { detail: detail.clone() }
            }
            if let Some(guidance) = &detail.guidance {
                div { class: "mt-guidance",
                    if detail.status != MeetingStatus::Scheduled {
                        Spinner { size: 12 }
                    }
                    Text { color: TextColor::Secondary, "{guidance}" }
                }
            }
            if let Some(failure) = &detail.failure {
                Banner {
                    status: BannerStatus::Error,
                    title: rsx! { span { class: "selectable mt-failure-reason", "{failure.reason}" } },
                    end_content: failure.retry.clone().map(|retry| rsx! {
                        Button { size: Size::Sm, title: retry.help, pending: redoing, on_click: move |_| run_reprocess.call((None, false)), "{retry.label}" }
                    }),
                }
            }
            if let Some(message) = error {
                InlineError { message, on_dismiss: move |()| on_error.clear() }
            }
        }
        if detail.has_content {
            TabList {
                class: "mt-tabs",
                role: "tablist",
                size: ControlSize::Sm,
                has_divider: true,
                "aria-label": t!("Meeting content"),
                value: tab.as_str(),
                on_change: move |value: String| {
                    if let Some(next) = DetailTab::parse(&value) {
                        on_tab.call(next);
                    }
                },
                Tab { value: DetailTab::Summary.as_str(), label: t!("Summary"), panel_id: TAB_PANEL }
                Tab {
                    value: DetailTab::Transcript.as_str(),
                    label: t!("Transcript"),
                    panel_id: TAB_PANEL,
                    end_content: (lines > 0).then(|| rsx! { Badge { variant: BadgeVariant::Neutral, label: lines } }),
                }
            }
        }
        ConfirmDialog {
            open: confirming(),
            danger: true,
            title: t!("Delete meeting"),
            message: rsx! { {t!("This deletes the meeting and its recording file.")} },
            confirm_label: tc!("meetings", "Delete"),
            on_close: move |()| confirming.set(false),
            on_confirm: move |()| on_error.attempt(remove.run::<Value>(IDArgs { id: id.clone() }), drop),
        }
    }
}

#[component]
fn Speakers(detail: DetailRef) -> Element {
    let speakers = &detail.transcript.speakers;
    if speakers.is_empty() {
        return VNode::empty();
    }
    let named = |at: usize| {
        let speaker = &speakers[at];
        if speaker.name.is_empty() { speaker.label.clone() } else { speaker.name.clone() }
    };
    let shown = speakers.len().min(SPEAKER_AVATARS);
    let rest = speakers.len() - shown;
    let title = (0..speakers.len()).map(named).collect::<Vec<_>>().join(", ");
    rsx! {
        span { class: "mt-speakers-head", title,
            AvatarGroup { size: 20,
                for (at , speaker) in speakers.iter().take(shown).enumerate() {
                    span { key: "{speaker.label}", class: "mt-avatar", "data-color": speaker.color.as_str(),
                        Avatar { name: named(at), size: AvatarSize::from(20), tooltip: false, "aria-hidden": "true" }
                    }
                }
            }
            if rest > 0 {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "+{rest}" }
            }
        }
    }
}

#[component]
fn TitleRow(detail: DetailRef, on_error: ErrorSink, trailing: Element) -> Element {
    let mut editing = use_signal(|| false);
    let mut draft = use_signal(String::new);
    let rename = use_keyed_intent("meetings.rename", format!("meetings.rename:{}", detail.id));
    let renaming = rename.pending;
    let named = detail.clone();
    let commit = use_callback(move |()| {
        editing.set(false);
        if *draft.peek() == named.title {
            return;
        }
        on_error.attempt(rename.run::<Value>(MeetingsRenameArgs { id: named.id.clone(), title: draft.peek().clone() }), drop);
    });
    if editing() {
        return rsx! {
            div { class: "mt-title-row",
                div { class: "mt-title-field",
                    TextField {
                        auto_focus: true,
                        value: draft(),
                        on_change: move |next| draft.set(next),
                        placeholder: t!("Meeting title"),
                        on_key_down: move |event: KeyboardEvent| {
                            if event.key() == Key::Enter && !event.is_composing() {
                                commit.call(());
                            }
                            if event.key() == Key::Escape {
                                event.halt();
                                editing.set(false);
                            }
                        },
                    }
                }
                Button { variant: ButtonVariant::Primary, on_click: move |_| commit.call(()), {t!("Save")} }
                Button { on_click: move |_| editing.set(false), {t!("Cancel")} }
            }
        };
    }
    let title = detail.title.clone();
    rsx! {
        div { class: "mt-title-row",
            Heading { level: 2, max_lines: 2, class: "mt-title selectable", "{detail.title}" }
            span { class: "mt-title-actions",
                IconButton {
                    label: t!("Edit title"),
                    pending: renaming,
                    on_click: move |_| {
                        draft.set(title.clone());
                        editing.set(true);
                    },
                    Pencil { size: 16 }
                }
                {trailing}
            }
        }
    }
}

#[component]
fn SummaryTab(detail: DetailRef, on_jump: EventHandler<f64>) -> Element {
    let on_link = use_callback(move |press: LinkPress| {
        let Some(seconds) = press.href.strip_prefix(MEETING_TIME_LINK_PREFIX) else { return false };
        let seconds = num::parse(seconds);
        if seconds.is_finite() {
            on_jump.call(seconds);
        }
        true
    });
    rsx! {
        div { class: "scroll",
            article { class: "mt-summary selectable",
                if let Some(source) = &detail.summary.markdown {
                    Markdown { source: source.clone(), on_link }
                } else {
                    Text { color: TextColor::Secondary, {t!("No summary.")} }
                }
            }
        }
    }
}

#[component]
fn PlayerBar(path: String, audio: ElementRef, active: bool) -> Element {
    let mut playing = use_signal(|| false);
    let mut time = use_signal(|| 0.0);
    let mut duration = use_signal(|| 0.0);
    let mut scrub = use_signal(|| None::<f64>);
    let mut broken = use_signal(|| false);

    use_layout(path.clone(), move || {
        playing.set(false);
        time.set(0.0);
        duration.set(0.0);
        broken.set(false);
    });
    use_layout((active, audio), move || {
        if !active && let Some(audio) = media(audio) {
            let _ = audio.pause();
        }
    });

    let commit = move |seconds: f64| {
        if let Some(audio) = media(audio) {
            audio.set_current_time(seconds);
        }
        time.set(seconds);
        scrub.set(None);
    };
    let mut read_time = move || {
        if let Some(audio) = media(audio) {
            time.set(audio.current_time());
        }
    };
    let toggle = move |_: MouseEvent| {
        let Some(audio) = media(audio) else { return };
        if !audio.paused() {
            let _ = audio.pause();
            return;
        }
        let started = audio.play();
        spawn(async move {
            let failed = match started {
                Ok(started) => JsFuture::from(started).await.is_err(),
                Err(_) => true,
            };
            if failed {
                broken.set(true);
            }
        });
    };
    let format_value = use_callback(player_time_text);
    let end = f64::max(duration(), 1.0);
    let shown = scrub().unwrap_or_else(|| f64::min(time(), duration()));
    rsx! {
        footer { class: "mt-player", "aria-label": t!("Recording playback"),
            audio {
                onmounted: move |event| audio.assign(&event),
                src: recording_url(&path),
                preload: "metadata",
                onplay: move |_| playing.set(true),
                onpause: move |_| playing.set(false),
                ontimeupdate: move |_| read_time(),
                onseeked: move |_| read_time(),
                ondurationchange: move |_| {
                    let length = media(audio).map_or(0.0, |audio| audio.duration());
                    duration.set(if length.is_finite() { length } else { 0.0 });
                },
                onended: move |_| {
                    if let Some(audio) = media(audio) {
                        audio.set_current_time(0.0);
                    }
                    time.set(0.0);
                },
                onerror: move |_| broken.set(true),
            }
            IconButton {
                label: if playing() { tc!("meetings", "Pause") } else { t!("Play") },
                disabled: broken(),
                on_click: toggle,
                if playing() {
                    Pause { size: 16, fill: "currentColor" }
                } else {
                    Play { size: 16, fill: "currentColor" }
                }
            }
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, class: "mt-player-time", {player_time_text(shown)} }
            Slider {
                label: t!("Playback position"),
                is_label_hidden: true,
                width: "100%",
                container_class_name: "mt-scrubber",
                min: 0.0,
                max: end,
                step: 1.0,
                value: shown.min(end),
                format_value,
                value_display: SliderValueDisplay::Tooltip,
                is_disabled: broken() || duration() == 0.0,
                on_change: move |value| scrub.set(Some(value)),
                on_change_end: commit,
            }
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, class: "mt-player-time",
                if broken() { {t!("Can't play")} } else { {player_time_text(duration())} }
            }
        }
    }
}
