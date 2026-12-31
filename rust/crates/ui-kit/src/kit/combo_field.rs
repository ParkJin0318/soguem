use ui_base::prelude::*;
use web_sys::{ScrollIntoViewOptions, ScrollLogicalPosition};

use super::button::Size;
use super::fields::use_field_id;
use super::page::{Chip, Role};
use crate::combo::{ComboOption, filter_combo_options, stepped_index};
use crate::icons::Check;
use crate::ui::layout::attribute;
use crate::ui::{
    Alignment, ControlSize, Item, ItemDensity, Length, Placement, PopoverOptions, PopoverRenderOptions, PopoverRole, SpacingStep, StatusVariant, Text,
    TextColor, TextInput, TextType, use_held, use_popover,
};

#[derive(Clone, Copy)]
struct Combo {
    open: Signal<bool>,
    typed: Signal<bool>,
    active: Signal<i64>,
}

impl Combo {
    fn close(mut self) {
        self.open.set(false);
        self.typed.set(false);
        self.active.set(-1);
    }
}

#[component]
pub fn ComboField(
    #[props(into)] value: String,
    options: Vec<ComboOption>,
    on_change: EventHandler<String>,
    on_pick: Option<EventHandler<String>>,
    #[props(default = Size::Md)] size: Size,
    placeholder: Option<String>,
    #[props(default)] auto_focus: bool,
    #[props(default)] disabled: bool,
    class: Option<String>,
    id: Option<String>,
    aria_label: Option<String>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    on_blur: Option<EventHandler<FocusEvent>>,
    #[props(extends = GlobalAttributes, extends = input)] attributes: Vec<Attribute>,
) -> Element {
    let list_id = use_id();
    let field_id = use_field_id();
    let input = use_element();
    let list = use_element();
    let mut combo = Combo { open: use_signal(|| false), typed: use_signal(|| false), active: use_signal(|| -1) };
    let mut pressed_open = use_hook(|| CopyValue::new(false));
    let open = (combo.open)();
    let active = (combo.active)();
    let has_options = !options.is_empty();
    let shown = match (open, (combo.typed)()) {
        (false, _) => Vec::new(),
        (true, true) => filter_combo_options(&options, &value),
        (true, false) => options,
    };
    let visible = open && !shown.is_empty();
    let rows = use_held(shown.clone(), visible);
    let close = use_callback(move |()| combo.close());
    let popover = use_popover(PopoverOptions {
        on_hide: Some(close),
        has_light_dismiss: true,
        has_auto_focus: false,
        has_close_button: false,
        role: PopoverRole::None,
        padding: Some(SpacingStep::S1),
        ..PopoverOptions::default()
    });
    let control = popover.control;
    use_mount(move || {
        control.set_trigger(input.get().and_then(|input| input.parent_element()).and_then(|parent| wasm_bindgen::JsCast::dyn_into(parent).ok()));
        move || control.set_trigger(None)
    });
    let is_open = popover.is_open;
    use_layout((visible, is_open), move || {
        if visible && !is_open {
            control.show_with(true);
        } else if !visible && is_open {
            after(0, move || control.hide());
        }
    });
    use_layout(active, move || {
        let current = list.get().filter(|_| active >= 0).and_then(|list| list.query_html("[data-active=\"true\"]"));
        if let Some(current) = current {
            let nearest = ScrollIntoViewOptions::new();
            nearest.set_block(ScrollLogicalPosition::Nearest);
            current.scroll_into_view_with_scroll_into_view_options(&nearest);
        }
    });

    let pick = use_callback(move |value: String| {
        on_change.call(value.clone());
        if let Some(on_pick) = on_pick {
            on_pick.call(value);
        }
        combo.close();
    });
    let count = shown.len() as i64;
    let chosen = usize::try_from(active).ok().and_then(|active| shown.get(active)).map(|option| option.value.clone());
    let key_down = move |event: KeyboardEvent| {
        if let Some(on_key_down) = on_key_down {
            on_key_down.call(event.clone());
        }
        if event.is_prevented() || !has_options {
            return;
        }
        match event.key() {
            key @ (Key::ArrowDown | Key::ArrowUp) => {
                event.prevent_default();
                if open {
                    let step = if key == Key::ArrowDown { 1 } else { -1 };
                    let next = stepped_index(*combo.active.peek(), count, step);
                    combo.active.set(next);
                } else {
                    combo.open.set(true);
                }
            }
            Key::Enter if visible => {
                if let Some(value) = chosen.clone() {
                    event.prevent_default();
                    pick.call(value);
                }
            }
            Key::Escape if open => {
                event.prevent_default();
                event.halt();
                combo.close();
            }
            _ => {}
        }
    };

    let mut attributes = attributes;
    attributes.extend([
        attribute("role", "combobox".to_owned()),
        attribute("autocomplete", "off".to_owned()),
        attribute("placeholder", placeholder.clone()),
        attribute("aria-autocomplete", "list".to_owned()),
        attribute("aria-expanded", visible.to_string()),
        attribute("aria-controls", visible.then(|| list_id.clone())),
        attribute("aria-activedescendant", (visible && active >= 0).then(|| format!("{list_id}-{active}"))),
    ]);
    let label = aria_label.or_else(|| placeholder.clone()).unwrap_or_else(|| t!("Input"));
    let menu = rsx! {
        div { onmounted: list.mount(), id: "{list_id}", role: "listbox", class: "combo-list", onmousedown: move |event| event.prevent_default(),
            for (index , (key , option)) in with_keys(rows.iter(), |option| option.value.clone()).into_iter().enumerate() {
                Fragment { key: "{key}",
                    if let Some(group) = option.group.as_ref().filter(|group| index == 0 || rows[index - 1].group.as_ref() != Some(*group)) {
                        Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "combo-group", "{group}" }
                    }
                    ComboRow {
                        id: "{list_id}-{index}",
                        option: option.clone(),
                        is_active: index as i64 == active,
                        is_chosen: option.value == value,
                        on_enter: move |()| combo.active.set(index as i64),
                        on_pick: pick,
                    }
                }
            }
        }
    };
    let popup = popover.render(
        menu,
        PopoverRenderOptions {
            placement: Some(Placement::Below),
            alignment: Some(Alignment::Start),
            class: Some("combo-popover".to_owned()),
            ..PopoverRenderOptions::default()
        },
    );
    rsx! {
        TextInput {
            reference: input,
            id: id.or(field_id),
            label,
            is_label_hidden: true,
            width: Length::Css("100%".to_owned()),
            size: ControlSize::from(size),
            value,
            has_auto_focus: auto_focus,
            is_disabled: disabled,
            has_spell_check: false,
            container_class_name: "kit-field input combo",
            control_class_name: classes!("input combo", class),
            status_variant: StatusVariant::Detached,
            on_change: move |next: String| {
                on_change.call(next);
                combo.typed.set(true);
                combo.active.set(-1);
                combo.open.set(true);
            },
            on_pointer_down: move |_| pressed_open.set(open),
            on_click: move |_| {
                if !pressed_open.cloned() && !open && has_options {
                    combo.open.set(true);
                }
            },
            on_blur: move |event| {
                if let Some(on_blur) = on_blur {
                    on_blur.call(event);
                }
                combo.close();
            },
            on_key_down: key_down,
            attributes,
        }
        {popup}
    }
}

#[component]
fn ComboRow(id: String, option: ComboOption, is_active: bool, is_chosen: bool, on_enter: EventHandler<()>, on_pick: EventHandler<String>) -> Element {
    let ComboOption { value, detail, recommended, .. } = option;
    let marks = (recommended || is_chosen).then(|| {
        rsx! {
            span { class: "kit-inline",
                if recommended {
                    Chip { role: Role::Accent, {t!("Recommended")} }
                }
                if is_chosen {
                    Check { size: 14 }
                }
            }
        }
    });
    rsx! {
        Item {
            r#as: "div",
            id: "{id}",
            role: "option",
            aria_selected: is_chosen,
            "data-active": "{is_active}",
            density: ItemDensity::Compact,
            is_highlighted: is_active,
            is_selected: is_chosen,
            label: rsx! { "{value}" },
            description: detail.map(|detail| rsx! { "{detail}" }),
            end_content: marks,
            on_mouse_enter: move |_| on_enter.call(()),
            on_click: move |_| on_pick.call(value.clone()),
        }
    }
}
