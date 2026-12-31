use dioxus::prelude::*;
use ui_session::{MASCOT_BODY, MASCOT_EYES};

jskit::string_enum! {
    pub enum MarkMotion { Drop = "drop", Working = "working", Still = "still" }
}

const VIEW_BOX: &str = "4 5.5 40 40";
const EYE_SCALE: f64 = 1.12;

fn eye_radius(radius: f64) -> f64 {
    (radius * EYE_SCALE * 1000.0).round() / 1000.0
}

#[component]
pub fn AppMark(#[props(default = 64)] size: i32, #[props(default = MarkMotion::Still)] motion: MarkMotion) -> Element {
    let (rx, ry) = (eye_radius(MASCOT_EYES.rx), eye_radius(MASCOT_EYES.ry));
    rsx! {
        span {
            class: "ob-mark",
            width: "{size}px",
            height: "{size}px",
            role: "img",
            "aria-label": "soguem",
            "data-motion": motion.as_str(),
            span { class: "ob-mark-figure", "aria-hidden": "true",
                svg { view_box: VIEW_BOX, "focusable": "false",
                    path { class: "ob-mark-body", d: MASCOT_BODY }
                    for cx in MASCOT_EYES.cx {
                        ellipse { key: "{cx}", class: "ob-mark-eye", cx: "{cx}", cy: "{MASCOT_EYES.cy}", rx: "{rx}", ry: "{ry}" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 눈의_반지름은_소수점_셋째_자리에서_반올림한다() {
        assert_eq!(eye_radius(MASCOT_EYES.rx), 2.912);
        assert_eq!(eye_radius(MASCOT_EYES.ry), 3.808);
    }
}
