use shared_protocol::{SESSIONS_MOOD_TOPIC, SessionMood, SessionMoodKind};
use ui_base::prelude::*;

use crate::mascot_shape::{MASCOT_BODY, MASCOT_EYES};

#[component]
pub fn SessionMascot(active: bool) -> Element {
    let mood = use_topic::<SessionMood>(SESSIONS_MOOD_TOPIC);
    let mood = mood().unwrap_or_else(|| SessionMood { kind: SessionMoodKind::Resting, label: t!("Resting") });
    rsx! { Mascot { mood, active } }
}

#[derive(Clone, Copy, PartialEq)]
enum Gesture {
    Blink,
    Breathe,
    Look,
}

impl Gesture {
    fn name(self) -> &'static str {
        match self {
            Gesture::Blink => "blink",
            Gesture::Breathe => "breathe",
            Gesture::Look => "look",
        }
    }

    fn ms(self) -> u32 {
        match self {
            Gesture::Blink => 240,
            Gesture::Breathe => 3600,
            Gesture::Look => 4200,
        }
    }
}

type Steps = &'static [(u32, Gesture)];

const RESTING_GESTURES: Steps = &[(5000, Gesture::Blink), (6000, Gesture::Breathe), (6000, Gesture::Blink), (8000, Gesture::Look)];
const AWAKE_GESTURES: Steps = &[(5200, Gesture::Blink)];

fn still() -> bool {
    let reduced = window().match_media("(prefers-reduced-motion: reduce)").ok().flatten().is_some_and(|query| query.matches());
    document_element().has_attribute("data-window-idle") || document().visibility_state() != web_sys::VisibilityState::Visible || reduced
}

fn wait(timer: Timer, mut gesture: Signal<Option<Gesture>>, steps: Steps, index: usize) {
    let (pause, next) = steps[index % steps.len()];
    timer.set(pause, move || {
        if still() {
            wait(timer, gesture, steps, index + 1);
            return;
        }
        gesture.set(Some(next));
        timer.set(next.ms(), move || {
            gesture.set(None);
            wait(timer, gesture, steps, index + 1);
        });
    });
}

fn use_gesture(resting: bool, active: bool) -> Option<Gesture> {
    let mut gesture = use_signal(|| None);
    let timer = use_timer();
    use_layout((resting, active), move || {
        timer.clear();
        if gesture.peek().is_some() {
            gesture.set(None);
        }
        if active {
            wait(timer, gesture, if resting { RESTING_GESTURES } else { AWAKE_GESTURES }, 0);
        }
        move || timer.clear()
    });
    gesture()
}

fn layer(class: &'static str, shapes: Element) -> Element {
    rsx! {
        span { class,
            svg { class: "mascot-part", view_box: "0 0 48 48", "focusable": "false", {shapes} }
        }
    }
}

#[component]
fn Mascot(mood: SessionMood, active: bool) -> Element {
    let mut hop = use_signal(|| 0u32);
    let gesture = use_gesture(mood.kind == SessionMoodKind::Resting, active);
    rsx! {
        button {
            r#type: "button", class: "mascot", "data-mood": mood.kind.as_str(), "data-gesture": gesture.map(Gesture::name),
            "aria-label": t!("soguem character · {label}", label = mood.label),
            onclick: move |_| hop += 1,
            span { class: "mascot-stage", "aria-hidden": "true",
                {layer("mascot-part mascot-shadow", rsx! { ellipse { cx: "24", cy: "43.4", rx: "13", ry: "2.1" } })}
                for hop in [hop()] {
                    span { key: "{hop}", class: "mascot-part mascot-hop", "data-hopping": (hop > 0).then_some(""),
                        span { class: "mascot-part mascot-figure",
                            {layer("mascot-part", rsx! { path { class: "mascot-body", d: MASCOT_BODY } })}
                            {eyes()}
                            {props()}
                        }
                    }
                }
            }
        }
    }
}

fn eyes() -> Element {
    rsx! {
        span { class: "mascot-part mascot-gaze",
            span { class: "mascot-part mascot-eyes-open",
                {layer("mascot-part mascot-blink", rsx! {
                    for cx in MASCOT_EYES.cx {
                        ellipse { class: "mascot-eye", cx: "{cx}", cy: "{MASCOT_EYES.cy}", rx: "{MASCOT_EYES.rx}", ry: "{MASCOT_EYES.ry}" }
                    }
                })}
            }
            {layer("mascot-part mascot-eyes-happy", rsx! {
                path { class: "mascot-eye-line", d: "M15.9 26.8 Q18.4 23 20.9 26.8" }
                path { class: "mascot-eye-line", d: "M27.1 26.8 Q29.6 23 32.1 26.8" }
            })}
        }
    }
}

fn props() -> Element {
    rsx! {
        {layer("mascot-part mascot-prop mascot-laptop", rsx! {
            rect { class: "mascot-lid", x: "12.6", y: "29.6", width: "22.8", height: "12.2", rx: "1.8" }
            rect { class: "mascot-base", x: "9.6", y: "41.2", width: "28.8", height: "2", rx: "1" }
        })}
        {layer("mascot-part mascot-prop mascot-alert", rsx! {
            path { class: "mascot-bubble", d: "M37.4 1.6 H45 A2.4 2.4 0 0 1 47.4 4 V9.6 A2.4 2.4 0 0 1 45 12 H41.6 L39.6 14.4 L39.4 12 H37.4 A2.4 2.4 0 0 1 35 9.6 V4 A2.4 2.4 0 0 1 37.4 1.6 Z" }
            path { class: "mascot-bang", d: "M41.2 4.2 V8" }
            circle { class: "mascot-bang-dot", cx: "41.2", cy: "10", r: "0.9" }
        })}
        {layer("mascot-part mascot-prop mascot-drop", rsx! {
            path { d: "M38.6 14.2 C40.4 16.8 41 18 41 19 A2.4 2.4 0 0 1 36.2 19 C36.2 18 36.8 16.8 38.6 14.2 Z" }
        })}
        span { class: "mascot-part mascot-prop mascot-sparkles",
            {layer("mascot-part mascot-spark", rsx! {
                path { d: "M40.6 4 L41.6 7.4 L45 8.4 L41.6 9.4 L40.6 12.8 L39.6 9.4 L36.2 8.4 L39.6 7.4 Z" }
            })}
            {layer("mascot-part mascot-spark mascot-spark-small", rsx! {
                path { d: "M8.2 9.4 L8.9 11.6 L11.1 12.3 L8.9 13 L8.2 15.2 L7.5 13 L5.3 12.3 L7.5 11.6 Z" }
            })}
        }
    }
}
