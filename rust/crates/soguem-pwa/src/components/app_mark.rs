use ui_base::prelude::*;

pub const MARK_BODY: &str = "M24 9.6 C34.2 9.6 41.4 18.4 42.3 28.2 C43 35.6 36.8 40.4 24 40.4 C11.2 40.4 5 35.6 5.7 28.2 C6.6 18.4 13.8 9.6 24 9.6 Z";
const EYE_SCALE: f64 = 1.12;

pub struct MarkEyes {
    pub cx: [f64; 2],
    pub cy: f64,
    pub rx: f64,
    pub ry: f64,
}

pub const MARK_EYES: MarkEyes = MarkEyes { cx: [18.4, 29.6], cy: 26.0, rx: 2.6 * EYE_SCALE, ry: 3.4 * EYE_SCALE };
const VIEW_BOX: &str = "4 5.5 40 40";

#[component]
pub fn AppMark(#[props(default)] alert: bool) -> Element {
    let tone = if alert { "alert" } else { "" };
    rsx! {
        span { class: "app-mark {tone}", "aria-hidden": "true",
            svg { view_box: VIEW_BOX, "focusable": "false",
                path { class: "app-mark-body", d: MARK_BODY }
                for cx in MARK_EYES.cx {
                    ellipse { key: "{cx}", class: "app-mark-eye", cx: "{cx}", cy: "{MARK_EYES.cy}", rx: "{MARK_EYES.rx}", ry: "{MARK_EYES.ry}" }
                }
            }
            span { class: "app-mark-alert", "!" }
        }
    }
}
