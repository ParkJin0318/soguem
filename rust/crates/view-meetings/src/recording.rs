use shared_protocol::protocol::{MeetingItemRow, MeetingsHealthValue, MeetingsSessionValue, RecordingHealthLevel, RecordingPhase, RecordingTrackState};
use ui_base::icons::{Info, Pause, Play, Square};
use ui_base::prelude::*;
use ui_base::{use_keyed_intent, use_topic};
use ui_kit::ui::{
    Banner, BannerStatus, Card, Heading, MetadataLabel, MetadataLabelPosition, MetadataList, MetadataListItem, Section, SectionVariant, Text, TextColor,
    TextType, TextWeight,
};
use ui_kit::{Button, ButtonVariant, Chip, Role, Size, StatusDot};

use crate::detail::chip_role;
use crate::error_sink::ErrorSink;
use crate::meter::{Elapsed, FillMeter, RecordingPulse};

#[component]
pub fn RecordingControls(session: MeetingsSessionValue, on_error: ErrorSink, #[props(default = Size::Md)] size: Size) -> Element {
    let pause = use_keyed_intent("meetings.pause", "meetings.pause");
    let resume = use_keyed_intent("meetings.resume", "meetings.pause");
    let stop = use_keyed_intent("meetings.stop", "meetings.stop");
    let paused = session.phase == RecordingPhase::Paused;
    let starting = session.phase == RecordingPhase::Starting;
    let finishing = session.phase == RecordingPhase::Finishing;
    let turning = pause.pending || resume.pending;
    let stopping = stop.pending || finishing;
    let turn = move |_: MouseEvent| on_error.attempt(if paused { resume.run::<Value>(Value::Null) } else { pause.run(Value::Null) }, drop);
    rsx! {
        Button { size, pending: turning, disabled: starting || finishing, on_click: turn,
            if paused {
                Play { size: 14, fill: "currentColor" }
            } else {
                Pause { size: 14, fill: "currentColor" }
            }
            if paused { {t!("Resume")} } else { {t!("Pause")} }
        }
        Button {
            size,
            variant: ButtonVariant::Primary,
            pending: stopping,
            disabled: starting,
            on_click: move |_| on_error.attempt(stop.run::<Value>(Value::Null), drop),
            Square { size: 12, fill: "currentColor" }
            {t!("Stop recording")}
        }
    }
}

pub fn use_recording_broken() -> bool {
    use_topic::<MeetingsHealthValue>("meetings.health")
        .read()
        .as_ref()
        .and_then(|value| value.recording.as_ref())
        .is_some_and(|health| health.level == RecordingHealthLevel::Error)
}

fn track_role(state: RecordingTrackState) -> Option<Role> {
    match state {
        RecordingTrackState::Active => Some(Role::Green),
        RecordingTrackState::Lost => Some(Role::Red),
        RecordingTrackState::Quiet => None,
    }
}

#[component]
pub fn RecordingScreen(row: MeetingItemRow, session: MeetingsSessionValue, active: bool, on_error: ErrorSink) -> Element {
    let topic = use_topic::<MeetingsHealthValue>("meetings.health");
    let health = topic.read().as_ref().and_then(|value| value.recording.clone());
    let retry = use_keyed_intent("meetings.retryMic", "meetings.retryMic");
    let broken = health.as_ref().filter(|health| health.level == RecordingHealthLevel::Error);
    let live = session.phase == RecordingPhase::Recording && broken.is_none();
    let clock = session.recording.clone();
    let title = clock.as_ref().map_or(&row.title, |clock| &clock.title);
    let state = health.as_ref().map_or_else(|| t!("Preparing to record"), |health| health.label.clone());
    let alarm = broken.map(|health| {
        let retrying = retry.pending;
        let retry = retry.clone();
        let end_content = (health.retry_mic == Some(true)).then(|| {
            rsx! {
                Button { size: Size::Sm, pending: retrying, on_click: move |_| retry.send(Value::Null), {t!("Try again")} }
            }
        });
        let reason = health.detail.as_ref().unwrap_or(&health.label);
        rsx! {
            Banner { status: BannerStatus::Error, title: rsx! { span { class: "selectable", "{reason}" } }, end_content }
        }
    });
    let detail = health.as_ref().filter(|_| broken.is_none()).and_then(|health| health.detail.as_ref());
    let tracks = health.as_ref().map(|health| health.tracks.as_slice()).unwrap_or_default();
    rsx! {
        div { class: "mt-detail mt-recording",
            header { class: "mt-detail-head",
                div { class: "mt-meta-row",
                    Chip { role: chip_role(row.chip.role), "{row.chip.label}" }
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, class: "mt-meta-text selectable", "{row.meta_text}" }
                }
                div { class: "mt-title-row",
                    Heading { level: 2, max_lines: 2, class: "mt-title selectable", "{title}" }
                }
            }
            div { class: "scroll",
                div { class: "mt-recording-body",
                    Card { padding: 5, class: "mt-stage", "data-live": "{live}", "aria-label": t!("Recording"),
                        div { class: "mt-stage-top",
                            div { class: "mt-stage-clock",
                                if let Some(clock) = clock {
                                    Elapsed {
                                        clock,
                                        active,
                                        r#type: TextType::Display2,
                                        weight: TextWeight::Semibold,
                                        color: if live { TextColor::Primary } else { TextColor::Secondary },
                                    }
                                } else {
                                    Text { r#type: TextType::Display2, weight: TextWeight::Semibold, color: TextColor::Secondary, class: "mt-timer", "0:00" }
                                }
                            }
                            FillMeter { height: 56.0, bar_width: 3.0, active, paused: !live }
                        }
                        div { class: "mt-stage-bottom",
                            span { class: "mt-stage-state", role: "status",
                                RecordingPulse { active: live }
                                Text { weight: TextWeight::Medium, "{state}" }
                            }
                            span { class: "spacer" }
                            RecordingControls { session, on_error }
                        }
                    }
                    {alarm}
                    if let Some(detail) = detail {
                        Text { r#as: "div", color: TextColor::Secondary, class: "selectable", "{detail}" }
                    }
                    if !tracks.is_empty() {
                        Section { variant: SectionVariant::Transparent, padding: 0, class: "mt-recording-section", "aria-label": t!("Input"),
                            Heading { level: 3, class: "mt-section-title", {t!("Input")} }
                            MetadataList { label: MetadataLabel { position: Some(MetadataLabelPosition::Start), width: Some(112.into()) },
                                for track in tracks {
                                    MetadataListItem { key: "{track.name}", label: rsx! { "{track.name}" },
                                        span { class: "mt-status-track",
                                            StatusDot { role: track_role(track.state) }
                                            Text { "{track.label}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "mt-recording-note",
                        Info { size: 16, class: "mt-note-icon" }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary,
                            {t!("The transcript and summary are made after you stop recording. They appear here when done.")}
                        }
                    }
                }
            }
        }
    }
}
