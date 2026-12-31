mod dialog;
mod hover;
mod menu;
mod popover;
mod toast;
mod trigger;

use std::rc::Rc;

use ui_base::prelude::*;
use web_sys::{FocusOptions, HtmlElement};

use super::hooks::{emit, use_latest};
use super::layer::{Alignment, AnchorRef, Placement, Rule, floating_style, use_layer};
use super::layout::{Length, SpacingStep, px};

pub use dialog::*;
pub use hover::*;
pub use menu::*;
pub use popover::*;
pub use toast::*;
pub use trigger::*;

const FOCUSABLE: &str =
    "button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex=\"-1\"])";

fn focus_quietly(node: &HtmlElement) {
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    let _ = node.focus_with_options(&options);
}

fn focus_inside(node: &HtmlElement) {
    let first = node
        .query_html("[data-autofocus]")
        .or_else(|| node.query_all_html(FOCUSABLE).into_iter().find(|element| !element.has_attribute("data-fallback-close")));
    if let Some(first) = first {
        focus_quietly(&first);
        return;
    }
    if !node.has_attribute("tabindex") {
        node.set_tab_index(-1);
    }
    focus_quietly(node);
}

fn is_body(element: &HtmlElement) -> bool {
    document().body().is_some_and(|body| body == *element)
}

fn focused() -> Option<HtmlElement> {
    active_element().filter(|active| !is_body(active))
}

fn use_surface(open: bool, on_dismiss: Option<EventHandler<()>>, anchor: Option<AnchorRef>, focus: impl Fn(&HtmlElement) + 'static) -> ElementRef {
    let layer = use_layer(open, on_dismiss, anchor);
    let focus = use_latest(Rc::new(focus) as Rc<dyn Fn(&HtmlElement)>);
    use_layout((open, anchor), move || {
        let node = layer.get().filter(|_| open)?;
        let previous = focused();
        let focus = focus.cloned();
        focus(&node);
        Some(move || {
            if focused().is_some_and(|active| !node.contains(Some(&active))) {
                return;
            }
            let target = previous.filter(|previous| previous.is_connected()).or_else(|| anchor.and_then(|anchor| anchor.get()));
            if let Some(target) = target {
                focus_quietly(&target);
            }
        })
    });
    layer
}

pub(crate) fn put(rules: &mut Vec<Rule>, name: &'static str, value: impl Into<String>) {
    let value = Some(value.into());
    match rules.iter_mut().find(|(own, _)| *own == name) {
        Some(rule) => rule.1 = value,
        None => rules.push((name, value)),
    }
}

pub(crate) fn surface_style(
    anchor_name: &str,
    placement: Placement,
    alignment: Alignment,
    width: Option<&Length>,
    padding: Option<SpacingStep>,
    offset: f64,
) -> Vec<Rule> {
    let mut rules = floating_style(anchor_name, placement, alignment, offset);
    put(&mut rules, "max-width", "calc(100vw - 16px)");
    if let Some(width) = width {
        put(&mut rules, "width", width.css());
    }
    if let Some(padding) = padding {
        put(&mut rules, "padding", px(padding.value() * 4.0));
    }
    rules
}

#[derive(Clone, Copy)]
struct OpenState {
    own: Signal<bool>,
    now: CopyValue<bool>,
    controlled: CopyValue<bool>,
    change: CopyValue<Option<EventHandler<bool>>>,
}

impl OpenState {
    fn set(mut self, next: bool) {
        if !self.controlled.cloned() && *self.own.peek() != next {
            self.own.set(next);
        }
        emit(self.change.cloned(), next);
    }

    fn toggle(self) {
        self.set(!self.now.cloned());
    }
}

fn use_open(is_open: Option<bool>, on_open_change: Option<EventHandler<bool>>) -> (bool, OpenState) {
    let own = use_signal(|| false);
    let open = is_open.unwrap_or_else(|| own());
    let state = OpenState { own, now: use_latest(open), controlled: use_latest(is_open.is_some()), change: use_latest(on_open_change) };
    (open, state)
}

fn has_attribute(attributes: &[Attribute], name: &str) -> bool {
    attributes.iter().any(|attribute| attribute.name == name && attribute.value != dioxus::core::AttributeValue::None)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::Value;

    use super::dialog::{DialogPosition, dialog_style, drawer_style};
    use super::menu::{MenuPlace, menu_style};
    use super::*;
    use crate::ui::layer::{Point, point_style};
    use crate::ui::motion::rise_style;

    fn golden(name: &str) -> Vec<Value> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/layers.json");
        let all: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let cases = all[name].as_array().unwrap().clone();
        assert!(!cases.is_empty());
        cases
    }

    fn plain(name: &str, value: String) -> String {
        if value == "0px" && !name.starts_with("--") { "0".to_owned() } else { value }
    }

    fn check(rules: Vec<Rule>, case: &Value) {
        let count = rules.len();
        let own: BTreeMap<String, String> = rules.into_iter().map(|(name, value)| (name.to_owned(), plain(name, value.unwrap()))).collect();
        assert_eq!(own.len(), count, "{case}");
        let theirs: BTreeMap<String, String> =
            case["style"].as_object().unwrap().iter().map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned())).collect();
        assert_eq!(own, theirs, "{case}");
    }

    fn side(case: &Value) -> (Placement, Alignment) {
        let placement = case["placement"].as_str().map_or(Placement::Below, |name| Placement::parse(name).unwrap());
        (placement, Alignment::parse(case["alignment"].as_str().unwrap()).unwrap())
    }

    fn length(value: &Value) -> Option<Length> {
        value.as_f64().map(Length::Px).or_else(|| value.as_str().map(|css| Length::Css(css.to_owned())))
    }

    fn step(value: &Value) -> Option<SpacingStep> {
        value.as_f64().map(|value| SpacingStep::ALL.into_iter().find(|step| step.value() == value).unwrap())
    }

    #[test]
    fn 뜨는_층의_자리가_원본과_같다() {
        for case in golden("floating") {
            let (placement, alignment) = side(&case);
            check(floating_style("--a", placement, alignment, case["offset"].as_f64().unwrap()), &case);
        }
        for case in golden("point") {
            check(point_style(Point { x: case["x"].as_f64().unwrap(), y: case["y"].as_f64().unwrap() }), &case);
        }
    }

    #[test]
    fn 팝오버와_메뉴의_모양이_원본과_같다() {
        for case in golden("popover") {
            let (placement, alignment) = side(&case);
            let padding = step(&case["padding"]).unwrap_or(SpacingStep::S3);
            check(surface_style("--a", placement, alignment, length(&case["width"]).as_ref(), Some(padding), 4.0), &case);
        }
        for case in golden("menu") {
            let (placement, alignment) = side(&case);
            let place = MenuPlace::Anchor { name: "--a".to_owned(), placement, alignment };
            check(menu_style(&place, length(&case["menuWidth"]).as_ref(), case["menuMaxHeight"].as_f64()), &case);
        }
    }

    #[test]
    fn 대화상자와_서랍의_모양이_원본과_같다() {
        for case in golden("dialog") {
            let position = case.get("position").map(|position| DialogPosition {
                top: length(&position["top"]),
                bottom: length(&position["bottom"]),
                start: length(&position["start"]),
                end: length(&position["end"]),
            });
            let width = length(&case["width"]).unwrap_or(Length::Px(400.0));
            let max_height = length(&case["maxHeight"]).unwrap_or(Length::Css("75dvh".to_owned()));
            check(dialog_style(position.as_ref(), &width, &max_height, step(&case["padding"])), &case);
        }
        for case in golden("drawer") {
            let width = length(&case["width"]).unwrap_or(Length::Px(400.0));
            check(drawer_style(case["side"] == "end", &width, step(&case["padding"]).unwrap_or(SpacingStep::S4)), &case);
        }
    }

    #[test]
    fn 떠오르는_차례가_원본과_같다() {
        for case in golden("rise") {
            let style = rise_style(case["index"].as_i64().unwrap());
            let (name, value) = style.split_once(": ").unwrap();
            assert_eq!((name, value), ("--ui-i", case["style"]["--ui-i"].as_str().unwrap()), "{case}");
        }
    }
}
