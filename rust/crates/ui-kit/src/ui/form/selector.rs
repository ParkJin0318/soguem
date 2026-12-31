use jskit::{text, time};
use ui_base::icons::{Check, ChevronDown};
use ui_base::prelude::*;
use ui_base::{ElementExt, NativeEvent, active_element};
use web_sys::{HtmlElement, ScrollIntoViewOptions, ScrollLogicalPosition};

use super::field::{Description, FieldLabel, FieldStatus, is_error};
use super::{ControlSize, focus_quietly, width_style};
use crate::ui::hooks::use_latest;
use crate::ui::layout::{Length, rendered};
use crate::ui::overlay::{Popover, PopoverRole};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectorOption {
    pub value: String,
    pub label: String,
    pub is_disabled: bool,
}

const TYPING_GAP_MS: i64 = 500;

#[derive(Clone, Debug, Default, PartialEq)]
struct Typed {
    text: String,
    at: i64,
}

fn typed_with(typed: &Typed, key: &str, now: i64) -> Typed {
    let kept = if now - typed.at < TYPING_GAP_MS { typed.text.as_str() } else { "" };
    Typed { text: format!("{kept}{}", key.to_lowercase()), at: now }
}

fn stepped_row(key: &str, current: Option<usize>, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match key {
        "ArrowDown" => Some(current.map_or(0, |at| last.min(at + 1))),
        "ArrowUp" => Some(current.map_or(last, |at| at.saturating_sub(1))),
        "Home" => Some(0),
        "End" => Some(last),
        _ => None,
    }
}

fn typed_row(rows: &[String], current: Option<usize>, typed: &str) -> Option<usize> {
    let start = if typed.encode_utf16().count() == 1 { current.map_or(0, |at| at + 1) } else { current.unwrap_or(0) };
    (0..rows.len()).map(|step| (start + step) % rows.len()).find(|at| text::trim(&rows[*at]).to_lowercase().starts_with(typed))
}

fn is_typing(event: &KeyboardEvent, key: &str) -> bool {
    let held = event.modifiers();
    key.encode_utf16().count() == 1 && key != " " && !held.meta() && !held.ctrl() && !held.alt()
}

fn option_rows(list: &HtmlElement) -> Vec<HtmlElement> {
    list.query_all_html("[role=\"option\"]").into_iter().filter(|row| row.get_attribute("aria-disabled").as_deref() != Some("true")).collect()
}

fn reveal(row: &HtmlElement) {
    focus_quietly(row);
    let options = ScrollIntoViewOptions::new();
    options.set_block(ScrollLogicalPosition::Nearest);
    row.scroll_into_view_with_scroll_into_view_options(&options);
}

#[component]
pub fn Selector(
    id: Option<String>,
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    description: Option<Element>,
    label_tooltip: Option<String>,
    #[props(default = ControlSize::Md)] size: ControlSize,
    width: Option<Length>,
    container_class_name: Option<String>,
    control_class_name: Option<String>,
    class: Option<String>,
    status: Option<FieldStatus>,
    value: Option<String>,
    placeholder: Option<String>,
    options: Vec<SelectorOption>,
    on_change: EventHandler<String>,
    #[props(default = false)] is_disabled: bool,
) -> Element {
    let mut open = use_signal(|| false);
    let button = use_element();
    let list_ref = use_element();
    let own_id = use_id();
    let list_id = use_id();
    let description_id = use_id();
    let mut typed = use_hook(|| CopyValue::new(Typed::default()));
    let known = use_latest((options.clone(), value.clone()));

    let button_id = id.unwrap_or(own_id);
    let current = options.iter().find(|option| Some(&option.value) == value.as_ref()).cloned();
    let first_enabled = options.iter().position(|option| !option.is_disabled);
    let description = rendered(description);
    let invalid = is_error(status.as_ref());

    let mut pick = move |picked: String| {
        let (options, value) = known.peek().clone();
        let Some(option) = options.into_iter().find(|option| option.value == picked).filter(|option| !option.is_disabled) else { return };
        open.set(false);
        if Some(&option.value) != value.as_ref() {
            on_change.call(option.value);
        }
    };
    let on_list_key = move |event: KeyboardEvent| {
        let Some(list) = list_ref.get() else { return };
        let rows = option_rows(&list);
        let active = active_element();
        let at = rows.iter().position(|row| Some(row) == active.as_ref());
        let key = event.key().to_string();
        match key.as_str() {
            "Enter" | " " => {
                event.prevent_default();
                if let Some(picked) = at.and_then(|at| rows[at].get_attribute("data-value")) {
                    pick(picked);
                }
                return;
            }
            "Tab" => {
                event.prevent_default();
                open.set(false);
                return;
            }
            _ => {}
        }
        let next = stepped_row(&key, at, rows.len()).or_else(|| {
            if !is_typing(&event, &key) {
                return None;
            }
            let now = typed_with(&typed.peek(), &key, time::now_ms());
            typed.set(now.clone());
            let labels: Vec<String> = rows.iter().map(|row| row.text_content().unwrap_or_default()).collect();
            typed_row(&labels, at, &now.text)
        });
        if let Some(next) = next {
            event.prevent_default();
            reveal(&rows[next]);
        }
    };
    let on_row_move = move |event: PointerEvent| {
        let row = event.native_target().and_then(|target| target.closest_html("[role=\"option\"]"));
        if let Some(row) = row.filter(|row| active_element().as_ref() != Some(row)) {
            focus_quietly(&row);
        }
    };

    let has_current = current.is_some();
    let rows = with_keys(options, |option| option.value.clone()).into_iter().enumerate().map(|(at, (key, option))| {
        let SelectorOption { value: own, label, is_disabled } = option;
        let selected = Some(&own) == value.as_ref();
        let picked = own.clone();
        rsx! {
            div {
                key: "{key}",
                role: "option",
                tabindex: "-1",
                "aria-selected": selected,
                "aria-disabled": is_disabled.then_some("true"),
                "data-value": "{own}",
                "data-autofocus": (selected || (!has_current && first_enabled == Some(at))).then_some(""),
                class: classes!("ui-menu-row", is_disabled.then_some("opacity-50")),
                onpointermove: on_row_move,
                onclick: move |_| pick(picked.clone()),
                span { "aria-hidden": "true", class: "ui-menu-gutter",
                    if selected {
                        Check { size: 16 }
                    }
                }
                span { class: "min-w-0 flex-1 truncate", "{label}" }
            }
        }
    });
    let list = rsx! {
        div {
            onmounted: list_ref.mount(),
            role: "listbox",
            id: "{list_id}",
            "aria-label": "{label}",
            class: "flex max-h-80 flex-col gap-px overflow-y-auto overscroll-contain",
            onkeydown: on_list_key,
            {rows}
        }
    };

    let shown = current.map(|option| option.label).or(placeholder).unwrap_or_default();
    rsx! {
        div { class: classes!("flex min-w-0 flex-col gap-1.5", container_class_name, class), ..width_style(width.as_ref()),
            if !is_label_hidden {
                FieldLabel { html_for: button_id.clone(), label: label.clone(), tooltip: label_tooltip }
            }
            if let Some(content) = description.clone() {
                Description { id: description_id.clone(), content }
            }
            button {
                onmounted: button.mount(),
                id: "{button_id}",
                r#type: "button",
                disabled: is_disabled,
                "aria-haspopup": "listbox",
                "aria-expanded": open(),
                "aria-controls": open().then(|| list_id.clone()),
                "aria-label": is_label_hidden.then(|| format!("{label}: {shown}")),
                "aria-describedby": description.is_some().then_some(description_id),
                "aria-invalid": invalid.then_some("true"),
                class: classes!("ui-input text-start", (size == ControlSize::Lg).then_some("min-h-9"), control_class_name),
                "data-size": (size == ControlSize::Sm).then_some("sm"),
                "data-invalid": invalid.then_some("true"),
                "data-disabled": is_disabled.then_some("true"),
                onclick: move |_| open.toggle(),
                onkeydown: move |event| {
                    if !*open.peek() && matches!(event.key(), Key::ArrowDown | Key::ArrowUp) {
                        event.prevent_default();
                        open.set(true);
                    }
                },
                span { class: classes!("min-w-0 flex-1 truncate", (!has_current).then_some("text-ink-tertiary")), "{shown}" }
                ChevronDown { size: 14 }
            }
            Popover {
                anchor_ref: button,
                is_open: open(),
                on_open_change: move |next| open.set(next),
                padding: 1,
                role: PopoverRole::None,
                has_close_button: false,
                class: "min-w-[anchor-size(width)]",
                content: list,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(all: &[&str]) -> Vec<String> {
        all.iter().map(|label| (*label).to_owned()).collect()
    }

    #[test]
    fn 화살표는_끝에서_멈춘다() {
        assert_eq!(stepped_row("ArrowDown", None, 3), Some(0));
        assert_eq!(stepped_row("ArrowDown", Some(2), 3), Some(2));
        assert_eq!(stepped_row("ArrowUp", None, 3), Some(2));
        assert_eq!(stepped_row("ArrowUp", Some(0), 3), Some(0));
        assert_eq!(stepped_row("Home", Some(2), 3), Some(0));
        assert_eq!(stepped_row("End", Some(0), 3), Some(2));
        assert_eq!(stepped_row("ArrowDown", None, 0), None);
        assert_eq!(stepped_row("a", Some(0), 3), None);
    }

    #[test]
    fn 한_글자는_다음_줄부터_찾고_이어_치면_지금_줄부터_찾는다() {
        let rows = labels(&[" Alpha", "Beta", "alto", "Gamma"]);
        assert_eq!(typed_row(&rows, Some(0), "a"), Some(2));
        assert_eq!(typed_row(&rows, Some(2), "a"), Some(0));
        assert_eq!(typed_row(&rows, Some(3), "a"), Some(0));
        assert_eq!(typed_row(&rows, Some(0), "al"), Some(0));
        assert_eq!(typed_row(&rows, Some(0), "alt"), Some(2));
        assert_eq!(typed_row(&rows, None, "g"), Some(3));
        assert_eq!(typed_row(&rows, None, "z"), None);
        assert_eq!(typed_row(&[], None, "a"), None);
    }

    #[test]
    fn 잠깐_사이에_친_글자는_이어진다() {
        let first = typed_with(&Typed::default(), "A", 1_000);
        assert_eq!(first, Typed { text: "a".to_owned(), at: 1_000 });
        assert_eq!(typed_with(&first, "L", 1_499).text, "al");
        assert_eq!(typed_with(&first, "L", 1_500).text, "l");
    }
}
