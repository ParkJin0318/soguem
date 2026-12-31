use jskit::num;
use shared_protocol::{GitImage, GitImageDiff};
use ui_base::prelude::*;
use ui_kit::Slider;
use ui_kit::ui::{Text, TextColor, TextType};
use web_sys::{HtmlElement, HtmlImageElement};

jskit::string_enum! {
    pub enum ImageMode { TwoUp = "twoUp", Swipe = "swipe", Onion = "onion", Difference = "difference" }
}

jskit::string_enum! {
    enum Tone { Added = "added", Removed = "removed" }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Size {
    width: f64,
    height: f64,
}

impl Size {
    fn frame(self) -> String {
        format!("width: {}px; height: {}px;", num::to_string(self.width), num::to_string(self.height))
    }

    fn limit(self) -> String {
        format!("max-width: {}px; max-height: {}px;", num::to_string(self.width), num::to_string(self.height))
    }
}

fn aspect_fit(image: Size, area: Size) -> Size {
    let ratio = 1f64.max(image.width / area.width.max(1.0)).max(image.height / area.height.max(1.0));
    Size { width: image.width / ratio, height: image.height / ratio }
}

fn fit_size(before: Size, after: Size, area: Size) -> Size {
    let (before, after) = (aspect_fit(before, area), aspect_fit(after, area));
    Size { width: before.width.max(after.width), height: before.height.max(after.height) }
}

fn area_of(room: Size, mode: ImageMode) -> Size {
    if mode == ImageMode::TwoUp {
        Size { width: ((room.width - 48.0) / 2.0).max(0.0), height: (room.height - 96.0).max(0.0) }
    } else {
        Size { width: (room.width - 32.0).max(0.0), height: (room.height - 72.0).max(0.0) }
    }
}

fn content_size(node: &HtmlElement) -> Size {
    let style = window().get_computed_style(node).ok().flatten();
    let padding = |name: &str| {
        let text = style.as_ref().and_then(|style| style.get_property_value(name).ok()).unwrap_or_default();
        text.trim_end_matches("px").parse::<f64>().unwrap_or_default()
    };
    let rect = node.rect();
    let bars = (f64::from(node.offset_width() - node.client_width()), f64::from(node.offset_height() - node.client_height()));
    Size {
        width: rect.width - bars.0 - padding("padding-left") - padding("padding-right"),
        height: rect.height - bars.1 - padding("padding-top") - padding("padding-bottom"),
    }
}

fn use_natural_size(src: &str) -> Option<Size> {
    let held = use_signal(|| None::<(String, Size)>);
    let wanted = src.to_owned();
    use_layout(wanted.clone(), move || {
        let image = HtmlImageElement::new().ok()?;
        let loaded = image.clone();
        let of = wanted.clone();
        let load = listen(&image, "load", ListenerOptions::default(), move |_| {
            let mut held = held;
            held.set(Some((of.clone(), Size { width: f64::from(loaded.natural_width()), height: f64::from(loaded.natural_height()) })));
        });
        image.set_src(&wanted);
        Some(move || load.detach())
    });
    held.read().as_ref().filter(|(of, _)| of == src).map(|(_, size)| *size)
}

#[component]
pub fn ImageDiff(image: GitImageDiff, mode: ImageMode) -> Element {
    let (label, tone) = if image.after.is_some() { (t!("Added"), Tone::Added) } else { (t!("Deleted"), Tone::Removed) };
    match (image.before.clone(), image.after.clone()) {
        (Some(before), Some(after)) => rsx! { Modified { before, after, image, mode } },
        (None, Some(only)) | (Some(only), None) => rsx! {
            div { class: "git-image",
                Single { image: only, label, tone }
            }
        },
        (None, None) => rsx! {},
    }
}

#[component]
fn SideChip(tone: Tone, label: String) -> Element {
    rsx! {
        span { class: "ui-chip", "data-tone": if tone == Tone::Added { "success" } else { "danger-muted" },
            span { class: "truncate", "{label}" }
        }
    }
}

fn natural_text(natural: Size) -> String {
    format!("{}×{}px · ", natural.width, natural.height)
}

#[component]
fn SizeText(natural: Option<Size>, size_label: String) -> Element {
    rsx! {
        Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true,
            {natural.map(natural_text)}
            {size_label}
        }
    }
}

#[component]
fn Single(image: GitImage, label: String, tone: Tone) -> Element {
    let natural = use_natural_size(&image.src);
    rsx! {
        figure { class: "git-image-card", "data-tone": "{tone}",
            figcaption {
                SideChip { tone, label }
            }
            div { class: "git-image-frame git-checker",
                img { src: "{image.src}", alt: "" }
            }
            SizeText { natural, size_label: image.size_label }
        }
    }
}

#[component]
fn Side(image: GitImage, label: String, tone: Tone, natural: Option<Size>, frame: Option<String>, limit: Option<String>) -> Element {
    rsx! {
        figure { class: "git-image-card", "data-tone": "{tone}",
            figcaption {
                SideChip { tone, label }
            }
            div { class: "git-image-frame git-checker", style: frame,
                img { src: "{image.src}", alt: "", style: limit }
            }
            SizeText { natural, size_label: image.size_label }
        }
    }
}

#[component]
fn Modified(before: GitImage, after: GitImage, image: GitImageDiff, mode: ImageMode) -> Element {
    let root = use_element();
    let mut room = use_signal(|| None::<Size>);
    use_measure(root, (), move |node| {
        let next = Some(content_size(&node));
        if *room.peek() != next {
            room.set(next);
        }
    });
    let previous = use_natural_size(&before.src);
    let current = use_natural_size(&after.src);
    let mut swipe = use_signal(|| 50f64);
    let mut fade = use_signal(|| 50f64);
    let area = room().map(|room| area_of(room, mode));
    let fit = match (previous, current, area) {
        (Some(previous), Some(current), Some(area)) => Some(fit_size(previous, current, area)),
        _ => None,
    };
    let frame = fit.map(Size::frame);
    let limit = fit.map(Size::limit);
    let blended = fit.map(|fit| format!("{} mix-blend-mode: difference;", fit.limit()));

    rsx! {
        div { class: "git-image", onmounted: root.mount(),
            if mode == ImageMode::TwoUp {
                div { class: "git-image-pair",
                    Side {
                        image: before.clone(),
                        label: t!("Before"),
                        tone: Tone::Removed,
                        natural: previous,
                        frame: area.map(|area| format!("max-width: {}px;", num::to_string(area.width))),
                        limit: limit.clone(),
                    }
                    Side {
                        image: after.clone(),
                        label: t!("After"),
                        tone: Tone::Added,
                        natural: current,
                        frame: area.map(|area| format!("max-width: {}px;", num::to_string(area.width))),
                        limit: limit.clone(),
                    }
                }
                if let Some(change_label) = image.change_label.clone() {
                    Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-image-summary",
                        {t!("Size change")}
                        " "
                        span { "data-change": image.change.map(|change| change.to_string()), "{change_label}" }
                    }
                }
            } else if let Some(fit) = fit {
                if mode == ImageMode::Swipe {
                    div { class: "git-image-stack git-checker", style: frame,
                        div { class: "git-image-layer", style: "clip-path: inset(0 {num::to_string(100.0 - swipe())}% 0 0);",
                            img { src: "{before.src}", alt: "", style: limit.clone() }
                        }
                        div { class: "git-image-layer", style: "clip-path: inset(0 0 0 {num::to_string(swipe())}%);",
                            img { src: "{after.src}", alt: "", style: limit }
                        }
                        div { class: "git-image-seam", style: "left: {num::to_string(swipe())}%;" }
                    }
                    Range { label: t!("Swipe"), value: swipe(), on_change: move |value| swipe.set(value), width: fit.width, start: t!("Before"), end: t!("After") }
                } else if mode == ImageMode::Onion {
                    div { class: "git-image-stack git-checker", style: frame,
                        div { class: "git-image-layer",
                            img { src: "{before.src}", alt: "", style: limit.clone() }
                        }
                        div { class: "git-image-layer", style: "opacity: {num::to_string(fade() / 100.0)};",
                            img { src: "{after.src}", alt: "", style: limit }
                        }
                    }
                    Range {
                        label: t!("Onion skin"),
                        value: fade(),
                        on_change: move |value| fade.set(value),
                        width: (fit.width / 2.0).max(160.0),
                        start: t!("Before"),
                        end: t!("After"),
                    }
                } else {
                    div { class: "git-image-stack", "data-difference": "true", style: frame,
                        div { class: "git-image-layer",
                            img { src: "{before.src}", alt: "", style: limit }
                        }
                        div { class: "git-image-layer",
                            img { src: "{after.src}", alt: "", style: blended }
                        }
                    }
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary,
                        {t!("Unchanged areas show black and changed areas show bright.")}
                    }
                }
            } else {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, {t!("Loading images…")} }
            }
        }
    }
}

#[component]
fn Range(label: String, value: f64, on_change: EventHandler<f64>, width: f64, start: String, end: String) -> Element {
    rsx! {
        div { class: "git-image-range", style: "width: {num::to_string(width)}px;",
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{start}" }
            Slider { label, min: 0.0, max: 100.0, step: 0.1, value, on_change }
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{end}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn size(width: f64, height: f64) -> Size {
        Size { width, height }
    }

    #[test]
    fn 맞춘_크기가_원본과_같다() {
        let golden: serde_json::Value = serde_json::from_str(include_str!("../tests/golden/sizes.json")).unwrap();
        let side = |value: &serde_json::Value| value.as_f64().or_else(|| value.as_str()?.parse().ok()).unwrap();
        let read = |value: &serde_json::Value| size(side(&value[0]), side(&value[1]));
        let same = |ours: Size, theirs: &serde_json::Value| {
            let theirs = read(theirs);
            for (ours, theirs) in [(ours.width, theirs.width), (ours.height, theirs.height)] {
                assert!(ours.to_bits() == theirs.to_bits() || (ours.is_nan() && theirs.is_nan()), "{ours} {theirs}");
            }
        };
        for row in golden["one"].as_array().unwrap() {
            same(aspect_fit(read(&row[0]), read(&row[1])), &row[2]);
        }
        for row in golden["both"].as_array().unwrap() {
            same(fit_size(read(&row[0]), read(&row[1]), read(&row[2])), &row[3]);
        }
    }

    #[test]
    fn 그림은_자리에_맞게만_줄고_커지지_않는다() {
        assert_eq!(aspect_fit(size(200.0, 100.0), size(100.0, 100.0)), size(100.0, 50.0));
        assert_eq!(aspect_fit(size(20.0, 10.0), size(100.0, 100.0)), size(20.0, 10.0));
        assert_eq!(aspect_fit(size(20.0, 10.0), size(0.0, 0.0)), size(1.0, 0.5));
    }

    #[test]
    fn 두_그림을_덮는_크기를_쓴다() {
        assert_eq!(fit_size(size(200.0, 100.0), size(50.0, 90.0), size(100.0, 100.0)), size(100.0, 90.0));
    }

    #[test]
    fn 모드마다_남는_자리가_다르다() {
        assert_eq!(area_of(size(448.0, 296.0), ImageMode::TwoUp), size(200.0, 200.0));
        assert_eq!(area_of(size(448.0, 296.0), ImageMode::Swipe), size(416.0, 224.0));
        assert_eq!(area_of(size(10.0, 10.0), ImageMode::Onion), size(0.0, 0.0));
    }

    #[test]
    fn 원본_크기_글은_용량_앞에_붙는_조각이다() {
        assert_eq!(natural_text(size(12.0, 8.0)), "12×8px · ");
    }
}
