use shared_protocol::protocol::{
    MeetingPromptKind, MeetingStartArgs, MeetingStartReply, MeetingsHealthValue, MeetingsSessionValue, RecordingHealth, RecordingHealthLevel, RecordingPhase,
};
use ui_base::icons::{AudioLines, CalendarDays, Pause, Play, Square, TriangleAlert, X};
use ui_base::prelude::*;
use ui_base::{use_keyed_intent, use_topic, use_ui_host};
use ui_kit::ui::{
    self, Banner, BannerStatus, ButtonSize, Card, CardVariant, EntryAnimationPreset, SurfaceElevation, Text, TextColor, TextType, use_entry_animation,
};
use ui_kit::{Button, ButtonVariant, IconButton, Size};

use crate::error_sink::{ErrorSink, use_error_sink};
use crate::meter::{Elapsed, LevelMeter, RecordingPulse};
use crate::recording::use_recording_broken;

#[component]
pub fn MeetingOverlays() -> Element {
    let session = use_topic::<MeetingsSessionValue>("meetings.session").cloned();
    let (error, on_error) = use_error_sink();
    let broken = use_recording_broken();
    let (recording, prompting) = match session {
        Some(session) if session.phase != RecordingPhase::Idle => (Some(session), None),
        Some(session) if session.prompt.is_some() => (None, Some(session)),
        _ => (None, None),
    };
    let message = error.filter(|_| recording.is_some() || prompting.is_some());
    rsx! {
        div { class: "mt-overlays",
            if let Some(session) = prompting {
                WidgetSurface { PromptWidget { session, on_error } }
            }
            if let Some(session) = recording {
                WidgetSurface {
                    variant: if broken { CardVariant::Red } else { CardVariant::Default },
                    "data-recording": "true",
                    "data-level": broken.then_some("error"),
                    RecordingWidget { session, on_error }
                }
            }
            if let Some(message) = message {
                div { class: "mt-widget-error animate-fade-in motion-reduce:animate-none",
                    Banner {
                        status: BannerStatus::Error,
                        elevation: SurfaceElevation::Med,
                        title: rsx! { span { class: "selectable", "{message}" } },
                        is_dismissable: true,
                        dismiss_label: t!("Close"),
                        on_dismiss: move |_| on_error.clear(),
                    }
                }
            }
        }
    }
}

#[component]
fn WidgetSurface(
    #[props(default = CardVariant::Default)] variant: CardVariant,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let entry = use_entry_animation(EntryAnimationPreset::ScaleIn);
    rsx! {
        Card { elevation: SurfaceElevation::Med, padding: 0, variant, class: classes!("mt-widget", entry), attributes, {children} }
    }
}

#[component]
fn PromptWidget(session: MeetingsSessionValue, on_error: ErrorSink) -> Element {
    let host = use_ui_host();
    let start = use_keyed_intent("meetings.start", "meetings.start");
    let dismiss = use_keyed_intent("meetings.dismissPrompt", "meetings.dismissPrompt");
    let Some(prompt) = session.prompt else { return VNode::empty() };
    let starting = start.pending;
    let dismissing = dismiss.pending;
    let record = move |_: MouseEvent| {
        on_error.attempt(start.run::<MeetingStartReply>(MeetingStartArgs { from_prompt: Some(true) }), move |reply| {
            if let Some(id) = reply.meeting_id {
                host.show_meeting.call(id);
            }
        });
    };
    rsx! {
        div { class: "mt-widget-row",
            if prompt.kind == MeetingPromptKind::Scheduled {
                CalendarDays { size: 16, class: "mt-widget-icon" }
            } else {
                AudioLines { size: 16, class: "mt-widget-icon" }
            }
            Text { max_lines: 1, class: "mt-widget-title", "{prompt.title}" }
            Button { size: Size::Sm, variant: ButtonVariant::Primary, pending: starting, on_click: record, {t!("Record")} }
            IconButton { label: prompt.dismiss_label, disabled: dismissing, on_click: move |_| on_error.attempt(dismiss.run::<Value>(Value::Null), drop),
                X { size: 16 }
            }
        }
    }
}

#[component]
fn RecordingWidget(session: MeetingsSessionValue, on_error: ErrorSink) -> Element {
    let host = use_ui_host();
    let pause = use_keyed_intent("meetings.pause", "meetings.pause");
    let resume = use_keyed_intent("meetings.resume", "meetings.pause");
    let stop = use_keyed_intent("meetings.stop", "meetings.stop");
    let topic = use_topic::<MeetingsHealthValue>("meetings.health");
    let health = topic.read().as_ref().and_then(|value| value.recording.clone());
    let paused = session.phase == RecordingPhase::Paused;
    let broken = health.clone().filter(|health| health.level == RecordingHealthLevel::Error);
    let live = session.phase == RecordingPhase::Recording && broken.is_none();
    let clock = session.recording;
    let busy = matches!(session.phase, RecordingPhase::Starting | RecordingPhase::Finishing);
    let turning = pause.pending || resume.pending;
    let stopping = stop.pending;
    let recorded = clock.is_some();
    let meeting = clock.as_ref().map(|clock| clock.meeting_id.clone());
    let open = use_callback(move |()| {
        if let Some(id) = &meeting {
            host.show_meeting.call(id.clone());
        }
    });
    let label = health.as_ref().map(|health| health.label.clone());
    let brief = health.and_then(|health| health.brief);
    rsx! {
        div { class: "mt-widget-row", "data-live": "{live}",
            RecordingPulse { active: live, label }
            if let Some(clock) = clock {
                Button {
                    size: Size::Sm,
                    variant: ButtonVariant::Ghost,
                    class: "mt-widget-clock",
                    aria_label: t!("Open recording screen"),
                    title: clock.title.clone(),
                    on_click: move |_| open.call(()),
                    Elapsed { clock, active: true }
                }
            }
            if live {
                LevelMeter { bars: 16, height: 16.0, active: true }
            } else if let Some(brief) = brief {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "mt-widget-brief", "{brief}" }
            }
            span { class: "spacer" }
            IconButton {
                label: if paused { t!("Resume recording") } else { t!("Pause") },
                disabled: busy || turning,
                on_click: move |_| on_error.attempt(if paused { resume.run::<Value>(Value::Null) } else { pause.run(Value::Null) }, drop),
                if paused {
                    Play { size: 14, fill: "currentColor" }
                } else {
                    Pause { size: 14, fill: "currentColor" }
                }
            }
            ui::IconButton {
                size: ButtonSize::Sm,
                variant: ui::ButtonVariant::Primary,
                label: t!("Stop recording"),
                tooltip: t!("Stop recording"),
                icon: rsx! { Square { size: 12, fill: "currentColor" } },
                is_disabled: busy || stopping,
                on_click: move |_| on_error.attempt(stop.run::<Value>(Value::Null), drop),
            }
        }
        if let Some(health) = broken {
            div { class: "mt-widget-alert-row animate-fade-in motion-reduce:animate-none", role: "status",
                WidgetAlert { health, on_open: recorded.then_some(open) }
            }
        }
    }
}

#[component]
fn WidgetAlert(health: RecordingHealth, on_open: Option<EventHandler<()>>) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "mt-widget-alert",
            title: health.detail,
            disabled: on_open.is_none(),
            onclick: move |_| {
                if let Some(on_open) = on_open {
                    on_open.call(());
                }
            },
            TriangleAlert { size: 12 }
            span { class: "truncate", "{health.label}" }
        }
    }
}
