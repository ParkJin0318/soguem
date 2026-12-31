use jskit::num;
use ui_base::prelude::*;

use super::field::{Description, FieldLabel};
use super::width_style;
use crate::ui::hooks::{emit, use_rerender};
use crate::ui::layout::{Length, px, rendered, styled};

jskit::string_enum! {
    pub enum SliderValueDisplay { Tooltip = "tooltip", Text = "text", None = "none" }
}

fn slider_ratio(value: f64, min: f64, max: f64) -> f64 {
    let span = max - min;
    if span > 0.0 { ((value - min) / span).clamp(0.0, 1.0) } else { 0.0 }
}

fn slider_track(percent: f64) -> String {
    let percent = num::to_string(percent);
    format!("linear-gradient(to right, var(--color-ink-secondary) {percent}%, color-mix(in srgb, var(--color-ink) 12%, transparent) {percent}%)")
}

fn thumb_center(ratio: f64) -> String {
    format!("calc({}% + {})", num::to_string(ratio * 100.0), px(8.0 - ratio * 16.0))
}

#[component]
pub fn Slider(
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    description: Option<Element>,
    width: Option<Length>,
    container_class_name: Option<String>,
    class: Option<String>,
    #[props(default = 0.0, into)] min: f64,
    #[props(default = 100.0, into)] max: f64,
    #[props(default = 1.0, into)] step: f64,
    #[props(into)] value: f64,
    format_value: Option<Callback<f64, String>>,
    #[props(default = SliderValueDisplay::Tooltip)] value_display: SliderValueDisplay,
    #[props(default = false)] is_disabled: bool,
    on_change: Option<EventHandler<f64>>,
    on_change_end: Option<EventHandler<f64>>,
) -> Element {
    let input = use_element();
    let input_id = use_id();
    let rerender = use_rerender();
    let mut active = use_signal(|| false);
    let mut activate = move |on: bool| {
        if *active.peek() != on {
            active.set(on);
        }
    };
    let shown = format_value.map_or_else(|| num::to_string(value), |format| format.call(value));
    let ratio = slider_ratio(value, min, max);
    let track = styled([("--slider-track", Some(slider_track(ratio * 100.0)))], None);
    let tip = styled([("inset-inline-start", Some(thumb_center(ratio)))], None);
    rsx! {
        div { class: classes!("flex min-w-0 flex-col gap-1", container_class_name, class), ..width_style(width.as_ref()),
            if !is_label_hidden {
                FieldLabel { html_for: input_id.clone(), label: label.clone() }
            }
            if let Some(content) = rendered(description) {
                Description { content }
            }
            div { class: "flex min-w-0 items-center gap-3",
                div { class: "relative flex h-6 min-w-0 flex-1 items-center",
                    input {
                        onmounted: input.mount(),
                        id: "{input_id}",
                        r#type: "range",
                        min: num::to_string(min),
                        max: num::to_string(max),
                        step: num::to_string(step),
                        value: num::to_string(value),
                        disabled: is_disabled,
                        "aria-label": is_label_hidden.then_some(label),
                        "aria-valuetext": format_value.is_some().then(|| shown.clone()),
                        oninput: move |event| {
                            emit(on_change, num::parse(&event.value()));
                            rerender.now();
                        },
                        onchange: move |event| emit(on_change_end, num::parse(&event.value())),
                        onpointerdown: move |_| activate(true),
                        onpointerup: move |_| activate(false),
                        onpointercancel: move |_| activate(false),
                        onfocus: move |_| {
                            if input.get().is_some_and(|input| input.matches(":focus-visible").unwrap_or(false)) {
                                activate(true);
                            }
                        },
                        onblur: move |_| activate(false),
                        class: classes!(
                            "h-4 w-full min-w-0 cursor-default appearance-none rounded-full bg-transparent disabled:opacity-50",
                            "[&::-webkit-slider-runnable-track]:h-1 [&::-webkit-slider-runnable-track]:rounded-full [&::-webkit-slider-runnable-track]:[background:var(--slider-track)]",
                            "[&::-webkit-slider-thumb]:-mt-1.5 [&::-webkit-slider-thumb]:size-4 [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full",
                            "[&::-webkit-slider-thumb]:border [&::-webkit-slider-thumb]:border-hairline [&::-webkit-slider-thumb]:bg-menu [&::-webkit-slider-thumb]:shadow-float",
                        ),
                        ..track,
                    }
                    if value_display == SliderValueDisplay::Tooltip && active() {
                        span {
                            "aria-hidden": "true",
                            class: "ui-tooltip absolute bottom-full mb-1 -translate-x-1/2 whitespace-nowrap tabular-nums",
                            ..tip,
                            "{shown}"
                        }
                    }
                }
                if value_display == SliderValueDisplay::Text {
                    span { class: "shrink-0 text-meta text-ink-secondary tabular-nums", "{shown}" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 값의_자리는_끝을_넘지_않는다() {
        assert_eq!(slider_ratio(25.0, 0.0, 100.0), 0.25);
        assert_eq!(slider_ratio(-1.0, 0.0, 100.0), 0.0);
        assert_eq!(slider_ratio(7.0, 0.0, 5.0), 1.0);
        assert_eq!(slider_ratio(1.0, 5.0, 5.0), 0.0);
        assert_eq!(slider_ratio(0.0, -1.0, 1.0), 0.5);
    }

    #[test]
    fn 풍선은_손잡이_가운데에_선다() {
        assert_eq!(thumb_center(0.0), "calc(0% + 8px)");
        assert_eq!(thumb_center(0.25), "calc(25% + 4px)");
        assert_eq!(thumb_center(1.0), "calc(100% + -8px)");
        assert!(slider_track(12.5).starts_with("linear-gradient(to right, var(--color-ink-secondary) 12.5%, "));
    }
}
