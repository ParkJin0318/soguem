use dioxus::core::use_drop;
use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlButtonElement, HtmlElement};

use super::trigger::{add_anchor_name, mounted_html};
use super::{focus_quietly, put, surface_style, use_open, use_surface};
use crate::icons::{Check, MoreHorizontal};
use crate::ui::button::{ButtonSize, IconButton};
use crate::ui::hooks::{emit, step_back, step_forward, use_held, use_latest, use_presence};
use crate::ui::layer::{Alignment, AnchorRef, Placement, Point, Rule, point_style, use_anchor_name, use_keep_in_viewport, use_node_ref};
use crate::ui::layout::{Length, attribute, px, rendered, styled, tagged};

jskit::string_enum! {
    pub enum MenuItemVariant { Default = "default", Destructive = "destructive" }
    pub enum ContextMenuSize { Sm = "sm", Md = "md", Lg = "lg" }
    pub enum TriggerAs { Div = "div", Span = "span" }
}

#[derive(Clone, PartialEq)]
pub struct DropdownMenuItemData {
    pub id: Option<String>,
    pub label: Element,
    pub icon: Option<Element>,
    pub description: Option<Element>,
    pub end_content: Option<Element>,
    pub on_click: Option<EventHandler<MouseEvent>>,
    pub is_disabled: bool,
    pub variant: MenuItemVariant,
    pub has_close_on_select: bool,
}

impl DropdownMenuItemData {
    pub fn new(label: impl Into<String>) -> Self {
        let label = label.into();
        DropdownMenuItemData {
            id: None,
            label: rsx! { "{label}" },
            icon: None,
            description: None,
            end_content: None,
            on_click: None,
            is_disabled: false,
            variant: MenuItemVariant::Default,
            has_close_on_select: true,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct DropdownMenuSection {
    pub id: Option<String>,
    pub title: Option<String>,
    pub items: Vec<DropdownMenuItemData>,
}

#[derive(Clone, PartialEq)]
pub enum DropdownMenuOption {
    Item(DropdownMenuItemData),
    Divider,
    Section(DropdownMenuSection),
}

pub type ContextMenuOption = DropdownMenuOption;

impl From<DropdownMenuItemData> for DropdownMenuOption {
    fn from(item: DropdownMenuItemData) -> Self {
        DropdownMenuOption::Item(item)
    }
}

impl From<DropdownMenuSection> for DropdownMenuOption {
    fn from(section: DropdownMenuSection) -> Self {
        DropdownMenuOption::Section(section)
    }
}

#[derive(Clone, PartialEq)]
pub struct DropdownMenuTriggerProps {
    pub reference: EventHandler<MountedEvent>,
    pub id: String,
    pub on_click: EventHandler<MouseEvent>,
    pub on_key_down: EventHandler<KeyboardEvent>,
    pub aria_haspopup: &'static str,
    pub aria_expanded: bool,
    pub aria_controls: String,
}

impl DropdownMenuTriggerProps {
    pub fn attributes(&self) -> Vec<Attribute> {
        vec![
            attribute("aria-controls", self.aria_controls.clone()),
            attribute("aria-expanded", self.aria_expanded.to_string()),
            attribute("aria-haspopup", self.aria_haspopup.to_owned()),
            attribute("id", self.id.clone()),
            onclick(self.on_click),
            onkeydown(self.on_key_down),
            onmounted(self.reference),
        ]
    }
}

#[derive(Clone, Copy)]
struct MenuScope {
    close: EventHandler<()>,
    claims: Signal<usize>,
    gutter: Memo<bool>,
}

fn use_menu_scope() -> Option<MenuScope> {
    use_hook(try_consume_context::<MenuScope>)
}

fn use_gutter_claim(scope: Option<MenuScope>, claims: bool) {
    let mut claimed = use_hook(|| CopyValue::new(false));
    if claimed.replace(claims) != claims {
        shift(scope, claims);
    }
    use_drop(move || {
        if claimed.replace(false) {
            shift(scope, false);
        }
    });
}

fn shift(scope: Option<MenuScope>, more: bool) {
    let Some(mut scope) = scope else { return };
    if let Ok(mut claims) = scope.claims.try_write() {
        *claims = if more { *claims + 1 } else { claims.saturating_sub(1) };
    }
}

const MENU_ROWS: &str = "[role=\"menuitem\"], [role=\"menuitemcheckbox\"], [role=\"menuitemradio\"]";

fn menu_rows(menu: &HtmlElement) -> Vec<HtmlElement> {
    let off = |row: &HtmlElement| {
        row.dyn_ref::<HtmlButtonElement>().is_some_and(|row| row.disabled()) || row.get_attribute("aria-disabled").as_deref() == Some("true")
    };
    menu.query_all_html(MENU_ROWS).into_iter().filter(|row| !off(row)).collect()
}

fn focus_row(menu: &HtmlElement, last: bool) {
    let rows = menu_rows(menu);
    if let Some(row) = if last { rows.last() } else { rows.first() } {
        focus_quietly(row);
        return;
    }
    menu.set_tab_index(-1);
    focus_quietly(menu);
}

pub(crate) fn menu_step(key: &str, at: Option<usize>, count: usize) -> Option<Option<usize>> {
    let step = |next: usize| (count > 0).then_some(next);
    match key {
        "ArrowDown" => Some(if count == 0 { None } else { step(step_forward(at, count)) }),
        "ArrowUp" => Some(if count == 0 { None } else { step(step_back(at, count)) }),
        "Home" => Some(step(0)),
        "End" => Some(step(count.saturating_sub(1))),
        _ => None,
    }
}

const TYPED_MS: f64 = 500.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Typed {
    text: String,
    at: f64,
}

impl Typed {
    pub(crate) fn then(&self, key: &str, now: f64) -> Typed {
        let kept = if now - self.at < TYPED_MS { self.text.as_str() } else { "" };
        Typed { text: format!("{kept}{}", key.to_lowercase()), at: now }
    }
}

pub(crate) fn typeahead(labels: &[String], at: Option<usize>, text: &str) -> Option<usize> {
    let start = if text.encode_utf16().count() == 1 { at.map_or(0, |at| at + 1) } else { at.unwrap_or(0) };
    let count = labels.len();
    (start..count).chain(0..start.min(count)).find(|index| labels[*index].trim().to_lowercase().starts_with(text))
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum MenuPlace {
    Anchor { name: String, placement: Placement, alignment: Alignment },
    Point(Point),
}

pub(super) fn menu_style(place: &MenuPlace, width: Option<&Length>, max_height: Option<f64>) -> Vec<Rule> {
    let mut rules = match place {
        MenuPlace::Anchor { name, placement, alignment } => surface_style(name, *placement, *alignment, None, None, 4.0),
        MenuPlace::Point(point) => point_style(*point),
    };
    put(&mut rules, "max-width", "calc(100vw - 16px)");
    if let Some(width) = width {
        put(&mut rules, "width", width.css());
    }
    if let Some(max_height) = max_height {
        put(&mut rules, "max-height", format!("min({}, calc(100dvh - 16px))", px(max_height)));
    }
    rules
}

#[component]
fn MenuSurface(
    open: bool,
    id: Option<String>,
    labelled_by: Option<String>,
    label: Option<String>,
    place: MenuPlace,
    anchor: Option<AnchorRef>,
    width: Option<Length>,
    max_height: Option<f64>,
    #[props(default = false)] focus_last: bool,
    on_close: EventHandler<()>,
    class: Option<String>,
    children: Element,
) -> Element {
    let close = use_callback(move |()| on_close.call(()));
    let claims = use_signal(|| 0usize);
    let gutter = use_memo(move || claims() > 0);
    use_context_provider(|| MenuScope { close, claims, gutter });
    let layer = use_surface(open, Some(close), anchor, move |node| focus_row(node, focus_last));
    let point = if let MenuPlace::Point(point) = &place { Some(*point) } else { None };
    use_keep_in_viewport(layer, point.is_some(), point);
    let rows = use_held(children, open);
    let mut typed = use_hook(|| CopyValue::new(Typed::default()));

    let on_key_down = move |event: KeyboardEvent| {
        let Some(menu) = layer.get() else { return };
        let rows = menu_rows(&menu);
        let active = active_element();
        let at = active.and_then(|active| rows.iter().position(|row| *row == active));
        let key = event.key().to_string();
        if key == "Tab" {
            event.prevent_default();
            close.call(());
            return;
        }
        let next = menu_step(&key, at, rows.len()).unwrap_or_else(|| {
            let held = event.modifiers();
            if key.encode_utf16().count() != 1 || held.meta() || held.ctrl() || held.alt() || key == " " {
                return None;
            }
            let now = window().performance().map(|performance| performance.now()).unwrap_or_default();
            let next = typed.peek().then(&key, now);
            typed.set(next.clone());
            let labels: Vec<String> = rows.iter().map(|row| row.text_content().unwrap_or_default()).collect();
            typeahead(&labels, at, &next.text)
        });
        if let Some(next) = next {
            event.prevent_default();
            focus_quietly(&rows[next]);
        }
    };

    let style = styled(menu_style(&place, width.as_ref(), max_height), None);
    rsx! {
        div {
            onmounted: layer.mount(),
            "popover": "manual",
            role: "menu",
            id,
            "inert": (!open).then_some(""),
            "aria-labelledby": labelled_by,
            "aria-label": label,
            class: classes!("menu-surface overscroll-contain", class),
            onkeydown: on_key_down,
            oncontextmenu: move |event| {
                event.prevent_default();
                event.halt();
            },
            ..style,
            {rows}
        }
    }
}

#[component]
fn Gutter(icon: Option<Element>, #[props(default = false)] danger: bool) -> Element {
    let scope = use_menu_scope();
    let icon = rendered(icon);
    if icon.is_none() && !scope.is_some_and(|scope| (scope.gutter)()) {
        return VNode::empty();
    }
    rsx! { span { "aria-hidden": "true", class: classes!("ui-menu-gutter", danger.then_some("text-inherit")), {icon} } }
}

#[component]
fn RowLabel(label: Element, description: Option<Element>) -> Element {
    let Some(description) = description else {
        return rsx! { span { class: "min-w-0 flex-1 truncate", {label} } };
    };
    rsx! {
        span { class: "flex min-w-0 flex-1 flex-col",
            span { class: "truncate", {label} }
            span { class: "whitespace-normal text-meta text-ink-tertiary", {description} }
        }
    }
}

fn row_class(description: &Option<Element>) -> String {
    classes!("ui-menu-row", description.is_some().then_some("items-start"))
}

fn focus_hovered(row: ElementRef) {
    let Some(row) = row.get() else { return };
    if active_element().as_ref() != Some(&row) {
        focus_quietly(&row);
    }
}

#[component]
pub fn DropdownMenuItem(
    label: Element,
    on_click: Option<EventHandler<MouseEvent>>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = MenuItemVariant::Default)] variant: MenuItemVariant,
    icon: Option<Element>,
    description: Option<Element>,
    end_content: Option<Element>,
    #[props(default = true)] has_close_on_select: bool,
) -> Element {
    let scope = use_menu_scope();
    let row = use_element();
    let (icon, description) = (rendered(icon), rendered(description));
    use_gutter_claim(scope, icon.is_some());
    let danger = variant == MenuItemVariant::Destructive;
    let class = row_class(&description);
    rsx! {
        button {
            onmounted: row.mount(),
            r#type: "button",
            role: "menuitem",
            tabindex: -1,
            disabled: is_disabled,
            "data-danger": danger.then_some("true"),
            class,
            onpointermove: move |_| focus_hovered(row),
            onclick: move |event| {
                emit(on_click, event);
                if let Some(scope) = scope.filter(|_| has_close_on_select) {
                    scope.close.call(());
                }
            },
            Gutter { icon, danger }
            RowLabel { label, description }
            if let Some(end_content) = end_content {
                span { class: "ui-menu-meta", {end_content} }
            }
        }
    }
}

#[component]
pub fn DropdownMenuCheckboxItem(
    label: Element,
    value: bool,
    on_change: Option<EventHandler<bool>>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = false)] has_close_on_select: bool,
    description: Option<Element>,
) -> Element {
    let scope = use_menu_scope();
    let row = use_element();
    let description = rendered(description);
    use_gutter_claim(scope, true);
    let class = row_class(&description);
    rsx! {
        button {
            onmounted: row.mount(),
            r#type: "button",
            role: "menuitemcheckbox",
            "aria-checked": value.to_string(),
            tabindex: -1,
            disabled: is_disabled,
            class,
            onpointermove: move |_| focus_hovered(row),
            onclick: move |_| {
                emit(on_change, !value);
                if let Some(scope) = scope.filter(|_| has_close_on_select) {
                    scope.close.call(());
                }
            },
            Gutter { icon: value.then(|| rsx! { Check { size: 16 } }) }
            RowLabel { label, description }
        }
    }
}

#[component]
pub fn DropdownMenuDivider() -> Element {
    rsx! { div { role: "separator", class: "ui-menu-separator" } }
}

#[component]
pub fn DropdownMenuGroup(title: Option<String>, children: Element) -> Element {
    let id = use_id();
    let labelled_by = title.is_some().then(|| id.to_string());
    rsx! {
        div { role: "group", "aria-labelledby": labelled_by, class: "flex flex-col gap-px",
            if let Some(title) = title {
                div { id: "{id}", class: "ui-menu-label", "{title}" }
            }
            {children}
        }
    }
}

fn render_menu_item(data: &DropdownMenuItemData, at: usize) -> Element {
    let key = data.id.clone().unwrap_or_else(|| format!("item-{at}"));
    let data = data.clone();
    rsx! {
        DropdownMenuItem {
            key: "{key}",
            label: data.label,
            is_disabled: data.is_disabled,
            on_click: data.on_click,
            variant: data.variant,
            icon: data.icon,
            description: data.description,
            end_content: data.end_content,
            has_close_on_select: data.has_close_on_select,
        }
    }
}

fn render_menu_options(options: &[DropdownMenuOption]) -> Element {
    let rows = options.iter().enumerate().map(|(at, option)| match option {
        DropdownMenuOption::Item(data) => render_menu_item(data, at),
        DropdownMenuOption::Divider => rsx! { DropdownMenuDivider { key: "divider-{at}" } },
        DropdownMenuOption::Section(section) => {
            let key = section.id.clone().unwrap_or_else(|| format!("section-{at}"));
            let items = section.items.iter().enumerate().map(|(at, data)| render_menu_item(data, at));
            rsx! {
                DropdownMenuGroup { key: "{key}", title: section.title.clone(), {items} }
            }
        }
    });
    rsx! { {rows} }
}

#[component]
pub fn DropdownMenu(
    is_menu_open: Option<bool>,
    on_open_change: Option<EventHandler<bool>>,
    #[props(default = Placement::Below)] placement: Placement,
    #[props(default = Alignment::Start)] alignment: Alignment,
    menu_width: Option<Length>,
    menu_max_height: Option<f64>,
    render_trigger: Option<Callback<DropdownMenuTriggerProps, Element>>,
    items: Option<Vec<DropdownMenuOption>>,
    children: Option<Element>,
    label: Option<String>,
    class: Option<String>,
) -> Element {
    let (open, state) = use_open(is_menu_open, on_open_change);
    let mut focus_last = use_signal(|| false);
    let anchor_name = use_anchor_name();
    let menu_id = use_id().to_string();
    let trigger_id = use_id().to_string();
    let trigger = use_node_ref();
    let mut detach = use_hook(|| CopyValue::new(None::<Cleanup>));
    let reference = use_callback({
        let name = anchor_name.clone();
        move |event: MountedEvent| {
            let Some(node) = mounted_html(&event) else { return };
            let last = detach.write().take();
            if let Some(last) = last {
                last();
            }
            trigger.set(Some(node.clone()));
            detach.set(Some(Box::new(add_anchor_name(&node, &name))));
        }
    });
    let mut aim = move |last: bool| {
        if *focus_last.peek() != last {
            focus_last.set(last);
        }
    };
    let on_click = use_callback(move |_: MouseEvent| {
        aim(false);
        state.toggle();
    });
    let on_key_down = use_callback(move |event: KeyboardEvent| {
        let native = trigger.get().is_some_and(|trigger| trigger.is_instance_of::<HtmlButtonElement>());
        let key = event.key().to_string();
        let opens = matches!(key.as_str(), "ArrowDown" | "ArrowUp") || (!native && matches!(key.as_str(), "Enter" | " "));
        if !opens || state.now.cloned() {
            return;
        }
        event.prevent_default();
        aim(key == "ArrowUp");
        state.set(true);
    });
    let close = use_callback(move |()| state.set(false));
    let shown = use_presence(open);
    let handle = render_trigger.map(|render| {
        render.call(DropdownMenuTriggerProps {
            reference,
            id: trigger_id.clone(),
            on_click,
            on_key_down,
            aria_haspopup: "menu",
            aria_expanded: open,
            aria_controls: menu_id.clone(),
        })
    });
    rsx! {
        {handle}
        if shown {
            MenuSurface {
                open,
                id: menu_id,
                labelled_by: label.is_none().then_some(trigger_id),
                label,
                place: MenuPlace::Anchor { name: anchor_name, placement, alignment },
                anchor: trigger,
                focus_last: focus_last(),
                on_close: close,
                width: menu_width,
                max_height: menu_max_height,
                class,
                if let Some(items) = items {
                    {render_menu_options(&items)}
                } else {
                    {children}
                }
            }
        }
    }
}

#[component]
pub fn ContextMenu(
    items: Option<Vec<ContextMenuOption>>,
    menu_content: Option<Element>,
    size: Option<ContextMenuSize>,
    label: Option<String>,
    #[props(default = false)] is_disabled: bool,
    on_open_change: Option<EventHandler<bool>>,
    menu_width: Option<Length>,
    #[props(default = TriggerAs::Div)] trigger_as: TriggerAs,
    class: Option<String>,
    children: Element,
) -> Element {
    let _ = size;
    let mut at = use_signal(|| None::<Point>);
    let change = use_latest(on_open_change);
    let close = use_callback(move |()| {
        at.set(None);
        emit(change.cloned(), false);
    });
    let now = at();
    let shown = use_presence(now.is_some());
    let point = use_held(now, now.is_some());
    let on_context_menu = move |event: MouseEvent| {
        if is_disabled {
            return;
        }
        event.prevent_default();
        let (x, y) = event.point();
        let mut point = Point { x, y };
        if let Some(target) = event.native_target().filter(|_| point == Point::default()) {
            let rect = target.rect();
            point = Point { x: rect.left, y: rect.bottom };
        }
        at.set(Some(point));
        emit(change.cloned(), true);
    };
    let body = rsx! {
        {children}
        for point in point.filter(|_| shown) {
            span { key: "{point.x}:{point.y}", class: "contents", onclick: move |event| event.halt(),
                MenuSurface {
                    open: now.is_some(),
                    place: MenuPlace::Point(point),
                    label: label.clone().unwrap_or_else(|| t!("Menu")),
                    on_close: close,
                    width: menu_width.clone(),
                    if let Some(items) = &items {
                        {render_menu_options(items)}
                    } else {
                        {menu_content.clone()}
                    }
                }
            }
        }
    };
    tagged(trigger_as.as_str(), vec![attribute("class", class), oncontextmenu(on_context_menu)], body)
}

#[component]
pub fn MoreMenu(
    label: Option<String>,
    #[props(default = ButtonSize::Md)] size: ButtonSize,
    items: Vec<DropdownMenuOption>,
    #[props(default = Placement::Below)] placement: Placement,
    #[props(default = Alignment::Start)] alignment: Alignment,
    #[props(default = false)] is_disabled: bool,
    icon: Option<Element>,
    is_menu_open: Option<bool>,
    on_open_change: Option<EventHandler<bool>>,
) -> Element {
    let label = label.unwrap_or_else(|| t!("More"));
    rsx! {
        DropdownMenu {
            items,
            placement,
            alignment,
            is_menu_open,
            on_open_change,
            render_trigger: move |trigger: DropdownMenuTriggerProps| rsx! {
                IconButton {
                    attributes: trigger.attributes(),
                    label: label.clone(),
                    size,
                    is_disabled,
                    is_pressed: trigger.aria_expanded,
                    icon: icon.clone().unwrap_or_else(|| rsx! { MoreHorizontal { size: 16 } }),
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn 화살표는_끝에서_돌고_줄이_없으면_갈_곳이_없다() {
        assert_eq!(menu_step("ArrowDown", None, 3), Some(Some(0)));
        assert_eq!(menu_step("ArrowDown", Some(2), 3), Some(Some(0)));
        assert_eq!(menu_step("ArrowUp", None, 3), Some(Some(2)));
        assert_eq!(menu_step("ArrowUp", Some(0), 3), Some(Some(2)));
        assert_eq!(menu_step("Home", Some(2), 3), Some(Some(0)));
        assert_eq!(menu_step("End", None, 3), Some(Some(2)));
        for key in ["ArrowDown", "ArrowUp", "Home", "End"] {
            assert_eq!(menu_step(key, None, 0), Some(None));
        }
        assert_eq!(menu_step("a", None, 3), None);
    }

    #[test]
    fn 한_글자는_다음_줄부터_찾고_이어_치면_지금_줄부터_찾는다() {
        let rows = labels(&["Copy", "Cut", " Paste ", "Copy path"]);
        assert_eq!(typeahead(&rows, None, "c"), Some(0));
        assert_eq!(typeahead(&rows, Some(0), "c"), Some(1));
        assert_eq!(typeahead(&rows, Some(1), "c"), Some(3));
        assert_eq!(typeahead(&rows, Some(3), "c"), Some(0));
        assert_eq!(typeahead(&rows, Some(0), "co"), Some(0));
        assert_eq!(typeahead(&rows, Some(1), "co"), Some(3));
        assert_eq!(typeahead(&rows, Some(0), "p"), Some(2));
        assert_eq!(typeahead(&rows, Some(0), "z"), None);
        assert_eq!(typeahead(&[], None, "c"), None);
    }

    #[test]
    fn 이어_친_글은_반_초_안에서만_모인다() {
        let first = Typed::default().then("C", 1000.0);
        assert_eq!(first.text, "c");
        assert_eq!(first.then("o", 1499.0).text, "co");
        assert_eq!(first.then("o", 1500.0).text, "o");
    }
}
