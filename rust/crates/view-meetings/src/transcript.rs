use std::ops::Deref;
use std::rc::Rc;

use shared_protocol::protocol::{
    MeetingDetail, MeetingReprocessReply, MeetingsRenameSpeakerArgs, MeetingsReprocessArgs, SpeakerEntry, TranscriptLine, TranscriptMissingLine,
    TranscriptSpokenLine,
};
use ui_base::icons::{Info, Search, TriangleAlert, Users};
use ui_base::prelude::*;
use ui_kit::ui::{
    Avatar, AvatarSize, Banner, BannerStatus, Card, ControlSize, EntryAnimationPreset, Text, TextColor, TextInput, TextInputType, TextType, use_media_query,
};
use ui_kit::{Appear, Button, ButtonVariant, Size, TextField};
use wasm_bindgen::JsCast;
use web_sys::HtmlMediaElement;

use crate::error_sink::ErrorSink;
use crate::helpers::{filter_transcript, jump_index, playing_index, spoken_count};
use crate::transcript_rows::use_transcript_rows;

#[derive(Clone)]
pub struct DetailRef(pub Rc<MeetingDetail>);

impl PartialEq for DetailRef {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for DetailRef {
    type Target = MeetingDetail;

    fn deref(&self) -> &MeetingDetail {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TranscriptJump {
    pub seconds: f64,
    pub nonce: u32,
}

pub fn media(audio: ElementRef) -> Option<HtmlMediaElement> {
    audio.get()?.dyn_into().ok()
}

fn starts_group(lines: &[TranscriptLine], index: usize) -> bool {
    let Some(TranscriptLine::Spoken(line)) = lines.get(index) else { return false };
    if line.speaker_name.is_none() {
        return false;
    }
    match index.checked_sub(1).and_then(|index| lines.get(index)) {
        Some(TranscriptLine::Spoken(before)) => before.speaker != line.speaker || before.speaker_name != line.speaker_name,
        _ => true,
    }
}

fn line_index(line: &TranscriptLine) -> i64 {
    match line {
        TranscriptLine::Spoken(line) => line.index,
        TranscriptLine::Missing(line) => line.index,
    }
}

fn use_playing_index(audio: ElementRef, detail: &DetailRef) -> Option<i64> {
    let index = use_signal(|| None::<i64>);
    let ready = audio.read().is_some();
    let held = detail.clone();
    use_layout((audio, ready, detail.clone()), move || {
        let element = media(audio)?;
        let target: web_sys::EventTarget = element.clone().into();
        let update = Rc::new(move || {
            let mut index = index;
            let time = element.current_time();
            let next = if time > 0.0 || !element.paused() { playing_index(&held.transcript.lines, time) } else { None };
            if *index.peek() != next {
                index.set(next);
            }
        });
        update();
        let listeners = ["timeupdate", "seeked", "emptied"].map(|event| {
            let update = update.clone();
            listen(&target, event, ListenerOptions::default(), move |_| update())
        });
        Some(move || drop(listeners))
    });
    index()
}

fn use_filtered(detail: &DetailRef, query: &str) -> Rc<Vec<TranscriptLine>> {
    let mut kept = use_hook(|| CopyValue::new(None::<(DetailRef, String, Rc<Vec<TranscriptLine>>)>));
    let known = kept.read().as_ref().filter(|(known, text, _)| known == detail && text == query).map(|(_, _, lines)| lines.clone());
    known.unwrap_or_else(|| {
        let lines = Rc::new(filter_transcript(&detail.transcript.lines, query).into_owned());
        kept.set(Some((detail.clone(), query.to_owned(), lines.clone())));
        lines
    })
}

#[component]
pub fn TranscriptTab(
    detail: DetailRef,
    audio: ElementRef,
    jump: Option<TranscriptJump>,
    on_seek: EventHandler<f64>,
    on_error: ErrorSink,
    on_changed: EventHandler<()>,
) -> Element {
    let mut query = use_signal(String::new);
    let mut editing = use_signal(|| false);
    let reduced = use_media_query("(prefers-reduced-motion: reduce)");
    let lines = use_filtered(&detail, &query.read());
    let count = spoken_count(&lines);
    let playing = use_playing_index(audio, &detail);
    let scroller = use_element();
    let rows = use_transcript_rows(scroller, &lines, |line| line_index(line).to_string(), |lines, index| if starts_group(lines, index) { 56.0 } else { 30.0 });

    let (shown, control) = (lines.clone(), rows.control.clone());
    let scroll_to = use_callback(move |index: Option<i64>| {
        let Some(index) = index else { return };
        if let Some(at) = shown.iter().position(|line| line_index(line) == index) {
            control.scroll_to(at, !reduced);
        }
    });

    let timer = use_timer();
    let jumped = detail.clone();
    use_layout(jump.map(|jump| jump.nonce), move || {
        let jump = jump?;
        query.set(String::new());
        let target = jump_index(&jumped.transcript.lines, jump.seconds);
        timer.set(0, move || scroll_to.call(target));
        Some(move || timer.clear())
    });
    use_layout((playing, audio), move || {
        if playing.is_some() && media(audio).is_some_and(|audio| !audio.paused()) {
            scroll_to.call(playing);
        }
    });

    let transcript = &detail.transcript;
    let blank = jskit::text::trim(&query.read()).is_empty();
    let found = if blank {
        t!("{count, plural, one {# line} other {# lines}}", count = count)
    } else {
        t!("{count, plural, one {# line} other {# lines}} found", count = count)
    };
    let placed = rows.placed.iter().map(|row| {
        let line = &lines[row.index];
        let control = rows.control.clone();
        let current = matches!(line, TranscriptLine::Spoken(line) if Some(line.index) == playing);
        rsx! {
            div {
                key: "{line_index(line)}",
                "data-index": "{row.index}",
                style: "position:absolute;top:{row.start}px;left:0;width:100%;isolation:isolate",
                onmounted: move |event| control.mounted(&event),
                TranscriptRow { line: line.clone(), head: starts_group(&lines, row.index), playing: current, on_seek }
            }
        }
    });
    rsx! {
        div { class: "mt-transcript",
            div { class: "mt-transcript-bar", role: "toolbar", "aria-label": t!("Transcript tools"),
                div { class: "mt-transcript-search",
                    TextInput {
                        label: t!("Search transcript"),
                        is_label_hidden: true,
                        size: ControlSize::Sm,
                        width: "100%",
                        r#type: TextInputType::Search,
                        start_icon: rsx! { Search { size: 14 } },
                        has_clear: true,
                        placeholder: t!("Find in transcript"),
                        value: query(),
                        on_change: move |next| query.set(next),
                    }
                }
                if !transcript.speakers.is_empty() {
                    Button {
                        size: Size::Sm,
                        variant: ButtonVariant::Ghost,
                        title: t!("Give the automatic labels attendee names."),
                        aria_pressed: editing(),
                        on_click: move |_| editing.toggle(),
                        Users { size: 14 }
                        {t!("Speaker names")}
                    }
                }
                span { class: "spacer" }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{found}" }
            }
            if transcript.diarization_note.is_some() || transcript.coverage_note.is_some() {
                div { class: "mt-transcript-notes",
                    if let Some(note) = &transcript.coverage_note {
                        Banner {
                            status: BannerStatus::Error,
                            title: rsx! { span { class: "selectable", "{note}" } },
                            end_content: detail.normalize_retry.is_some().then(|| rsx! { NormalizeRetry { detail: detail.clone(), on_error, on_changed } }),
                        }
                    }
                    if let Some(note) = &transcript.diarization_note {
                        span { class: "mt-transcript-note",
                            Info { size: 14, class: "mt-note-icon" }
                            Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "selectable", "{note}" }
                        }
                    }
                }
            }
            if editing() && !transcript.speakers.is_empty() {
                Appear { preset: EntryAnimationPreset::SlideDown, class: "mt-speakers-wrap",
                    Card { padding: 4, class: "mt-speakers", "aria-label": t!("Speaker names"),
                        for speaker in &transcript.speakers {
                            SpeakerNameRow { key: "{speaker.label}", meeting_id: detail.id.clone(), speaker: speaker.clone(), on_error, on_changed }
                        }
                        Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary,
                            {t!("Leave a name empty to go back to the automatic label. Names are also used in the summary.")}
                        }
                    }
                }
            }
            div { class: "scroll mt-transcript-list", onmounted: move |event| scroller.assign(&event),
                div { style: "height:{rows.total}px;position:relative;width:100%", {placed} }
                if lines.is_empty() && !blank {
                    Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "mt-transcript-empty", {t!("No lines contain these words.")} }
                }
            }
        }
    }
}

#[component]
fn TranscriptRow(line: TranscriptLine, head: bool, playing: bool, on_seek: EventHandler<f64>) -> Element {
    match line {
        TranscriptLine::Missing(line) => missing_row(line, on_seek),
        TranscriptLine::Spoken(line) => spoken_row(line, head, playing, on_seek),
    }
}

fn missing_row(line: TranscriptMissingLine, on_seek: EventHandler<f64>) -> Element {
    let start = line.start.0;
    rsx! {
        div {
            class: "mt-line-missing",
            title: t!("This stretch has no transcript. Click to play from that point and check."),
            onclick: move |_| on_seek.call(start),
            span { class: "mt-rule", "aria-hidden": "true" }
            span { class: "mt-line-missing-label",
                TriangleAlert { size: 12 }
                span { "{line.label}" }
            }
            span { class: "mt-rule", "aria-hidden": "true" }
        }
    }
}

fn selected_text() -> String {
    window().get_selection().ok().flatten().map(|selection| String::from(selection.to_string())).unwrap_or_default()
}

fn spoken_row(line: TranscriptSpokenLine, head: bool, playing: bool, on_seek: EventHandler<f64>) -> Element {
    let named = line.speaker_name.is_some();
    let color = line.color.map(|color| color.as_str());
    let (seekable, start) = (line.seekable, line.start.0);
    let name = line.speaker_name.unwrap_or_default();
    rsx! {
        div {
            class: "mt-line",
            "data-playing": "{playing}",
            "data-seekable": "{seekable}",
            "data-head": "{head}",
            "data-named": "{named}",
            title: seekable.then(|| t!("Play from this point.")),
            onclick: move |_| {
                if seekable && selected_text().is_empty() {
                    on_seek.call(start);
                }
            },
            span { class: "mt-line-gutter",
                if head {
                    span { class: "mt-avatar", "data-color": color,
                        Avatar { name: name.clone(), size: AvatarSize::from(32), tooltip: false, "aria-hidden": "true" }
                    }
                } else {
                    span { class: "mt-line-time", "{line.time}" }
                }
            }
            div { class: "mt-line-main",
                if head {
                    div { class: "mt-line-who",
                        span { class: "mt-speaker-name", "data-color": color, "{name}" }
                        span { class: "mt-line-stamp", "{line.time}" }
                    }
                }
                span { class: "mt-line-text selectable", "{line.text}" }
            }
        }
    }
}

#[component]
fn NormalizeRetry(detail: DetailRef, on_error: ErrorSink, on_changed: EventHandler<()>) -> Element {
    let reprocess = use_keyed_intent("meetings.reprocess", format!("meetings.reprocess:{}", detail.id));
    let Some(retry) = &detail.normalize_retry else { return VNode::empty() };
    let id = detail.id.clone();
    let pending = reprocess.pending;
    rsx! {
        Button {
            size: Size::Sm,
            title: retry.help.clone(),
            pending,
            on_click: move |_| {
                let args = MeetingsReprocessArgs { id: id.clone(), summary_only: None, normalize: Some(true) };
                on_error.attempt(reprocess.run::<MeetingReprocessReply>(args), move |_| on_changed.call(()));
            },
            "{retry.label}"
        }
    }
}

#[component]
fn SpeakerNameRow(meeting_id: String, speaker: SpeakerEntry, on_error: ErrorSink, on_changed: EventHandler<()>) -> Element {
    let mut draft = use_signal(|| speaker.name.clone());
    let name = speaker.name.clone();
    use_layout(speaker.name.clone(), move || {
        if *draft.peek() != name {
            draft.set(name);
        }
    });
    let rename = use_keyed_intent("meetings.renameSpeaker", format!("meetings.renameSpeaker:{meeting_id}:{}", speaker.label));
    let pending = rename.pending;
    let label = speaker.label.clone();
    let commit = use_callback(move |()| {
        let args = MeetingsRenameSpeakerArgs { id: meeting_id.clone(), label: label.clone(), name: draft() };
        on_error.attempt(rename.run::<Value>(args), move |_| on_changed.call(()));
    });
    let color = speaker.color.as_str();
    let shown = if speaker.name.is_empty() { &speaker.label } else { &speaker.name };
    rsx! {
        div { class: "mt-speaker-row",
            span { class: "mt-speaker", "data-color": color,
                span { class: "mt-avatar", "data-color": color,
                    Avatar { name: shown.clone(), size: AvatarSize::from(24), tooltip: false, "aria-hidden": "true" }
                }
                span { class: "truncate", "{speaker.label}" }
            }
            div { class: "mt-title-field",
                TextField {
                    size: Size::Sm,
                    value: draft(),
                    on_change: move |next| draft.set(next),
                    placeholder: speaker.placeholder.clone(),
                    on_key_down: move |event: KeyboardEvent| {
                        if event.key() == Key::Enter && !event.is_composing() {
                            commit.call(());
                        }
                    },
                }
            }
            Button { size: Size::Sm, pending, on_click: move |_| commit.call(()), {t!("Save")} }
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
        lines: Vec<TranscriptLine>,
        heads: Vec<bool>,
    }

    #[test]
    fn 말하는_사람이_바뀐_줄에서만_이름을_새로_적는다() {
        let golden = json::parse(include_str!("../tests/golden/logic.json")).unwrap();
        for case in Vec::<Case>::deserialize(&golden["transcripts"]).unwrap() {
            let heads: Vec<bool> = (0..=case.lines.len()).map(|index| starts_group(&case.lines, index)).collect();
            assert_eq!(heads, case.heads);
        }
    }
}
