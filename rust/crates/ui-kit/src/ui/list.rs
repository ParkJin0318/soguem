use std::collections::HashMap;
use std::rc::Rc;

use ui_base::prelude::*;
use wasm_bindgen::JsValue;
use web_sys::HtmlElement;

use super::hooks::AnimatedLayout;
use super::layout::{attribute, is_text, joined, prefers_reduced_motion, rendered, styled, tagged, taken, use_provided};
use super::motion::{rise_style, use_rise, use_rise_together};
use crate::icons::{ChevronDown, ChevronRight};

jskit::string_enum! {
    pub enum ItemDensity { Compact = "compact", Balanced = "balanced", Spacious = "spacious" }
    pub enum ItemAlign { Center = "center", Start = "start", FirstLine = "first-line" }
    pub enum ItemLayout { Stacked = "stacked", Inline = "inline" }
    pub enum ListEdge { Padded = "padded", Flush = "flush", Outset = "outset" }
    pub enum OutlineDensity { Default = "default", Compact = "compact" }
    pub enum ChevronPosition { Start = "start", End = "end" }
    pub enum CollapsibleGroupType { Single = "single", Multiple = "multiple" }
}

fn item_density(density: ItemDensity) -> &'static str {
    match density {
        ItemDensity::Compact => "px-2 py-1.5",
        ItemDensity::Balanced => "px-2 py-2",
        ItemDensity::Spacious => "px-3 py-3",
    }
}

fn item_align(align: ItemAlign) -> &'static str {
    match align {
        ItemAlign::Center => "items-center",
        ItemAlign::Start | ItemAlign::FirstLine => "items-start",
    }
}

const SELECTABLE_ROLES: [&str; 7] = ["option", "tab", "treeitem", "gridcell", "row", "columnheader", "rowheader"];
const CONTROLS: &str = "button, a, input, select, textarea, [role=\"button\"], [role=\"switch\"], [role=\"checkbox\"]";

fn clamp(lines: Option<i64>, auto: bool) -> (Option<&'static str>, Vec<(&'static str, Option<String>)>) {
    match lines {
        None => (auto.then_some("truncate"), Vec::new()),
        Some(lines) if lines <= 1 => (Some("truncate"), Vec::new()),
        Some(lines) => (
            Some("overflow-hidden"),
            vec![
                ("display", Some("-webkit-box".to_owned())),
                ("-webkit-line-clamp", Some(lines.to_string())),
                ("-webkit-box-orient", Some("vertical".to_owned())),
            ],
        ),
    }
}

fn pressed_control(event: &MouseEvent, root: Option<&web_sys::Element>) -> bool {
    let (Some(target), Some(root)) = (event.native_target(), root) else { return false };
    target.closest(CONTROLS).ok().flatten().is_some_and(|control| control != *root && root.contains(Some(&control)))
}

#[component]
pub fn Item(
    #[props(default = "div")] r#as: &'static str,
    label: Element,
    description: Option<Element>,
    start_content: Option<Element>,
    end_content: Option<Element>,
    #[props(default = ItemDensity::Balanced)] density: ItemDensity,
    #[props(default = ItemAlign::Center)] align: ItemAlign,
    #[props(default = ItemLayout::Stacked)] layout: ItemLayout,
    label_lines: Option<i64>,
    description_lines: Option<i64>,
    #[props(default = false)] is_disabled: bool,
    #[props(default = false)] is_highlighted: bool,
    #[props(default = false)] is_selected: bool,
    on_click: Option<EventHandler<MouseEvent>>,
    on_double_click: Option<EventHandler<MouseEvent>>,
    on_context_menu: Option<EventHandler<MouseEvent>>,
    on_mouse_enter: Option<EventHandler<MouseEvent>>,
    on_mouse_leave: Option<EventHandler<MouseEvent>>,
    on_mouse_down: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    on_focus: Option<EventHandler<FocusEvent>>,
    on_drag_start: Option<EventHandler<DragEvent>>,
    on_drag_end: Option<EventHandler<DragEvent>>,
    role: Option<String>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let own = use_element();
    let root = reference.unwrap_or(own);
    let rise = use_rise(None, root);
    let interactive = on_click.is_some();
    let own_button = interactive && role.is_none();
    let description = rendered(description);
    let inline = layout == ItemLayout::Inline && description.is_some();
    let selectable = role.as_deref().is_some_and(|role| SELECTABLE_ROLES.contains(&role));
    let mut all = attributes;
    let given_selected = taken(&mut all, "aria-selected");
    let given_disabled = taken(&mut all, "aria-disabled");
    let current = taken(&mut all, "aria-current").or_else(|| (is_selected && !selectable).then(|| "true".to_owned()));

    let (label_class, label_style) = clamp(label_lines, is_text(&label));
    let (description_class, description_style) = clamp(description_lines, description.as_ref().is_some_and(is_text) || inline);
    let label_style = styled(label_style.into_iter().chain([("color", Some("var(--_item-label-color, var(--color-ink))".to_owned()))]), None);
    let description_style =
        styled(description_style.into_iter().chain([("color", Some("var(--_item-description-color, var(--color-ink-secondary))".to_owned()))]), None);
    let text = rsx! {
        span { class: classes!("min-w-0 text-body", label_class, inline.then_some("shrink-0")), ..label_style, {label} }
        if let Some(description) = description {
            span { class: classes!("min-w-0 text-meta", description_class, inline.then_some("shrink")), ..description_style, {description} }
        }
    };
    let text_box =
        classes!("flex min-w-0 flex-1 text-start", if inline { "flex-row items-center gap-1" } else { "flex-col" }, is_disabled.then_some("opacity-50"));
    let slot = if align == ItemAlign::FirstLine { "flex h-[18px] flex-none items-center" } else { "flex flex-none items-center" };

    let on_root_click = move |event: MouseEvent| {
        let Some(on_click) = on_click.filter(|_| !is_disabled) else { return };
        if own_button && pressed_control(&event, root.element().as_ref()) {
            return;
        }
        on_click.call(event);
    };

    all.push(onmounted(root.mount()));
    all.extend(on_double_click.map(ondoubleclick));
    all.extend(on_context_menu.map(oncontextmenu));
    all.extend(on_mouse_enter.map(onmouseenter));
    all.extend(on_mouse_leave.map(onmouseleave));
    all.extend(on_mouse_down.map(onmousedown));
    all.extend(on_key_down.map(onkeydown));
    all.extend(on_focus.map(onfocusin));
    all.extend(on_drag_start.map(ondragstart));
    all.extend(on_drag_end.map(ondragend));
    if interactive {
        all.push(onclick(on_root_click));
    }
    let flag = |on: bool| on.then(|| "true".to_owned());
    all.push(attribute("role", role));
    all.push(attribute("aria-selected", given_selected.or_else(|| flag(selectable && is_selected))));
    all.push(attribute("aria-current", current.clone().filter(|_| !own_button)));
    all.push(attribute("aria-disabled", flag(is_disabled || given_disabled.as_deref() == Some("true"))));
    all.push(attribute("data-highlighted", flag(is_highlighted)));
    all.push(attribute("data-selected", flag(is_selected)));
    all.push(attribute(
        "class",
        classes!(
            "relative flex min-w-0 gap-2 rounded-xl text-start",
            rise.class,
            item_align(align),
            item_density(density),
            (interactive && !is_disabled).then_some("hover:bg-hover"),
            (is_highlighted && !is_disabled).then_some("bg-hover"),
            is_selected.then_some("bg-raised"),
            (is_selected && interactive && !is_disabled).then_some("hover:bg-raised-hover"),
            own_button.then_some("[&:has(>[data-item-action]:focus-visible)]:outline-2 [&:has(>[data-item-action]:focus-visible)]:-outline-offset-2 [&:has(>[data-item-action]:focus-visible)]:outline-focus"),
            class,
        ),
    ));
    all.extend(styled([], joined(rise.style.as_deref(), style.as_deref()).as_deref()));

    tagged(
        r#as,
        all,
        rsx! {
            if let Some(start_content) = rendered(start_content) {
                span { class: classes!(slot, "text-ink-secondary", is_disabled.then_some("opacity-50")), {start_content} }
            }
            if own_button {
                button {
                    r#type: "button",
                    "data-item-action": "",
                    class: classes!(text_box, "outline-none focus-visible:outline-none"),
                    "aria-current": current,
                    "aria-disabled": is_disabled.then_some("true"),
                    onclick: move |event| {
                        if let Some(on_click) = on_click.filter(|_| !is_disabled) {
                            on_click.call(event);
                        }
                    },
                    {text}
                }
            } else {
                span { class: "{text_box}", {text} }
            }
            if let Some(end_content) = rendered(end_content) {
                span { class: classes!(slot, "ms-auto", is_disabled.then_some("opacity-50")), {end_content} }
            }
        },
    )
}

#[derive(Clone, Copy, PartialEq)]
struct ListState {
    density: ItemDensity,
    edge: ListEdge,
    divided: bool,
    animated: bool,
    settled: CopyValue<bool>,
}

#[derive(Clone, Copy)]
struct ListContext(Signal<ListState>);

#[component]
pub fn List(
    #[props(default = ItemDensity::Balanced)] density: ItemDensity,
    header: Option<Element>,
    #[props(default = false)] has_dividers: bool,
    #[props(default = ListEdge::Padded)] edge: ListEdge,
    class: Option<String>,
    animated_layout: Option<AnimatedLayout>,
    children: Element,
) -> Element {
    let header_id = use_id();
    let mut settled = use_hook(|| CopyValue::new(false));
    use_layout((), move || settled.set(true));
    use_provided(ListState { density, edge, divided: has_dividers, animated: animated_layout.is_some(), settled }, ListContext);
    let header = rendered(header);
    let list = rsx! {
        ul {
            "aria-labelledby": header.is_some().then(|| header_id.clone()),
            class: classes!(
                "m-0 flex min-w-0 list-none flex-col p-0",
                (edge == ListEdge::Outset).then_some(if density == ItemDensity::Spacious { "-mx-3" } else { "-mx-2" }),
                has_dividers.then_some("[&>li+li]:border-t [&>li+li]:border-line"),
                class.clone().filter(|_| header.is_none()),
            ),
            {children}
        }
    };
    match header {
        None => list,
        Some(header) => rsx! {
            div { class: classes!("min-w-0", class),
                div { id: header_id, {header} }
                {list}
            }
        },
    }
}

#[component]
pub fn ListItem(
    item_key: Option<String>,
    label: Element,
    description: Option<Element>,
    start_content: Option<Element>,
    end_content: Option<Element>,
    #[props(default = ItemAlign::Center)] align: ItemAlign,
    #[props(default = false)] is_disabled: bool,
    #[props(default = false)] is_selected: bool,
    on_click: Option<EventHandler<MouseEvent>>,
    on_double_click: Option<EventHandler<MouseEvent>>,
    on_context_menu: Option<EventHandler<MouseEvent>>,
    on_mouse_enter: Option<EventHandler<MouseEvent>>,
    on_mouse_leave: Option<EventHandler<MouseEvent>>,
    on_mouse_down: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    on_focus: Option<EventHandler<FocusEvent>>,
    on_drag_start: Option<EventHandler<DragEvent>>,
    on_drag_end: Option<EventHandler<DragEvent>>,
    role: Option<String>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let list = use_hook(try_consume_context::<ListContext>);
    let entering = use_hook(|| list.is_some_and(|ListContext(list)| list.peek().animated && item_key.is_some() && *list.peek().settled.peek()));
    let list = list.map(|ListContext(list)| list());
    let mut attributes = attributes;
    attributes.push(attribute("data-item-key", item_key));
    rsx! {
        Item {
            r#as: "li",
            label,
            description,
            start_content,
            end_content,
            density: list.map_or(ItemDensity::Balanced, |list| list.density),
            align,
            is_disabled,
            is_selected,
            on_click,
            on_double_click,
            on_context_menu,
            on_mouse_enter,
            on_mouse_leave,
            on_mouse_down,
            on_key_down,
            on_focus,
            on_drag_start,
            on_drag_end,
            role,
            style,
            reference,
            class: classes!(
                list.is_some_and(|list| list.edge == ListEdge::Flush).then_some("px-0"),
                list.is_some_and(|list| list.divided).then_some("rounded-none"),
                entering.then_some("animate-msg-in motion-reduce:animate-none"),
                class,
            ),
            attributes,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct TreeListItemData {
    pub id: String,
    pub label: Element,
    pub start_content: Option<Element>,
    pub end_content: Option<Element>,
    pub children: Vec<TreeListItemData>,
    pub on_click: Option<EventHandler<MouseEvent>>,
    pub is_selected: bool,
    pub is_expanded: bool,
}

impl TreeListItemData {
    pub fn new(id: impl Into<String>, label: Element) -> Self {
        TreeListItemData {
            id: id.into(),
            label,
            start_content: None,
            end_content: None,
            children: Vec::new(),
            on_click: None,
            is_selected: false,
            is_expanded: false,
        }
    }

    fn branches(&self) -> bool {
        !self.children.is_empty()
    }

    fn is_open(&self, overrides: &HashMap<String, bool>) -> bool {
        self.branches() && overrides.get(&self.id).copied().unwrap_or(self.is_expanded)
    }
}

pub fn tree_rows<'a>(items: &'a [TreeListItemData], overrides: &HashMap<String, bool>) -> Vec<&'a TreeListItemData> {
    let mut rows = Vec::new();
    for item in items {
        rows.push(item);
        if item.is_open(overrides) {
            rows.extend(tree_rows(&item.children, overrides));
        }
    }
    rows
}

pub fn tree_tabbable(rows: &[&TreeListItemData], active: Option<&str>) -> Option<String> {
    let found = rows.iter().find(|item| Some(item.id.as_str()) == active).or_else(|| rows.iter().find(|item| item.is_selected)).or_else(|| rows.first());
    found.map(|item| item.id.clone())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Typeahead {
    text: String,
    at: i64,
}

impl Typeahead {
    pub fn press(&mut self, key: &str, now: i64) -> &str {
        if now - self.at > 500 {
            self.text.clear();
        }
        self.text.push_str(&key.to_lowercase());
        self.at = now;
        &self.text
    }

    pub fn find(&self, at: usize, labels: &[String]) -> Option<usize> {
        let start = if jskit::text::len(&self.text) > 1 { at } else { at + 1 }.min(labels.len());
        (start..labels.len()).chain(0..start).find(|index| jskit::text::trim(&labels[*index]).to_lowercase().starts_with(&self.text))
    }
}

fn tree_row(density: ItemDensity) -> &'static str {
    match density {
        ItemDensity::Compact => "min-h-7",
        ItemDensity::Balanced => "min-h-8",
        ItemDensity::Spacious => "min-h-9",
    }
}

const TREE_ITEM_FOCUS: &str = "outline-none focus-visible:outline-none [&:focus-visible>[data-tree-row]]:outline-2 [&:focus-visible>[data-tree-row]]:-outline-offset-2 [&:focus-visible>[data-tree-row]]:outline-focus";
const TREE_ITEM: &str = "[role=\"treeitem\"]";

fn index_tree(items: &[TreeListItemData], map: &mut HashMap<String, TreeListItemData>) {
    for item in items {
        map.insert(item.id.clone(), item.clone());
        index_tree(&item.children, map);
    }
}

fn quoted(id: &str) -> String {
    id.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\a ")
}

struct TreeLook {
    base_id: String,
    tabbable: Option<String>,
    overrides: HashMap<String, bool>,
    density: ItemDensity,
    rising: bool,
    expandable: bool,
    toggle: Callback<String>,
}

fn tree_items(list: &[TreeListItemData], level: i64, path: &str, look: &TreeLook, order: &mut i64) -> Element {
    let rows: Vec<Element> = list.iter().enumerate().map(|(index, item)| tree_item(item, index, list.len(), level, path, look, order)).collect();
    rsx! { {rows.into_iter()} }
}

fn tree_item(item: &TreeListItemData, index: usize, size: usize, level: i64, path: &str, look: &TreeLook, order: &mut i64) -> Element {
    let label_id = format!("{}-{path}{index}", look.base_id);
    let parent = item.branches();
    let open = item.is_open(&look.overrides);
    let at = *order;
    *order += 1;
    let toggle = look.toggle;
    let on_click = item.on_click;
    let selected = item.is_selected;
    let presses = on_click.is_some() || parent;
    let row_style =
        joined(Some(&format!("padding-inline-start: calc(var(--spacing-1) + {level} * var(--spacing-4))")), look.rising.then(|| rise_style(at)).as_deref());
    let start_content = rendered(item.start_content.clone());
    let end_content = rendered(item.end_content.clone());
    let label = item.label.clone();
    let nested = (parent && open).then(|| tree_items(&item.children, level + 1, &format!("{path}{index}-"), look, order));
    let (id, caret_id) = (item.id.clone(), item.id.clone());
    let row = CopyRow(item.id.clone());
    rsx! {
        li {
            key: "{item.id}",
            role: "treeitem",
            "data-tree-id": item.id.clone(),
            "data-tree-level": level + 1,
            "aria-labelledby": label_id.clone(),
            "aria-level": level + 1,
            "aria-posinset": index as i64 + 1,
            "aria-setsize": size as i64,
            "aria-expanded": parent.then_some(if open { "true" } else { "false" }),
            "aria-selected": selected.then_some("true"),
            tabindex: if look.tabbable.as_deref() == Some(item.id.as_str()) { 0 } else { -1 },
            class: classes!("flex min-w-0 flex-col gap-0.5", TREE_ITEM_FOCUS),
            div {
                "data-tree-row": "",
                onclick: move |event| {
                    if row.pressed_control(&event) {
                        return;
                    }
                    if let Some(on_click) = on_click {
                        on_click.call(event);
                    } else if parent {
                        toggle.call(id.clone());
                    }
                },
                class: classes!(
                    "flex min-w-0 items-center gap-1.5 rounded-xl pe-2",
                    tree_row(look.density),
                    look.rising.then_some("ui-rise"),
                    presses.then_some("hover:bg-hover"),
                    selected.then_some("bg-raised"),
                    (selected && presses).then_some("hover:bg-raised-hover"),
                ),
                ..styled([], row_style.as_deref()),
                if look.expandable {
                    span {
                        "aria-hidden": "true",
                        class: "flex size-4 flex-none items-center justify-center text-ink-tertiary",
                        onclick: move |event| {
                            if parent && on_click.is_some() {
                                event.halt();
                                toggle.call(caret_id.clone());
                            }
                        },
                        if parent {
                            ChevronRight {
                                size: 12,
                                class: classes!("transition-transform duration-(--duration-hover) ease-move motion-reduce:transition-none", open.then_some("rotate-90")),
                            }
                        }
                    }
                }
                if let Some(start_content) = start_content {
                    span { class: "flex flex-none items-center text-ink-secondary", {start_content} }
                }
                span { id: label_id, "data-tree-label": "", class: "min-w-0 flex-1 truncate text-body text-ink", {label} }
                if let Some(end_content) = end_content {
                    span { class: "flex flex-none items-center", {end_content} }
                }
            }
            if let Some(nested) = nested {
                ul { role: "group", class: "m-0 flex list-none flex-col gap-0.5 p-0", {nested} }
            }
        }
    }
}

struct CopyRow(String);

impl CopyRow {
    fn pressed_control(&self, event: &MouseEvent) -> bool {
        let row = event.native_target().and_then(|target| target.closest("[data-tree-row]").ok().flatten());
        let own = row.as_ref().and_then(|row| row.parent_element()).and_then(|item| item.get_attribute("data-tree-id"));
        own.as_deref() == Some(self.0.as_str()) && pressed_control(event, row.as_ref())
    }
}

#[component]
pub fn TreeList(
    items: Vec<TreeListItemData>,
    #[props(default = ItemDensity::Balanced)] density: ItemDensity,
    animated_layout: Option<AnimatedLayout>,
    class: Option<String>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let _ = animated_layout;
    let mut attributes = attributes;
    let label = taken(&mut attributes, "aria-label");
    let own = use_element();
    let root = reference.unwrap_or(own);
    let tree = use_element();
    let mut overrides = use_signal(HashMap::<String, bool>::new);
    let mut active = use_signal(|| None::<String>);
    let mut typed = use_hook(|| CopyValue::new(Typeahead::default()));
    let base_id = use_id();
    let rising = use_rise_together();

    let by_id = Rc::new({
        let mut map = HashMap::new();
        index_tree(&items, &mut map);
        map
    });
    let toggle = use_callback({
        let by_id = by_id.clone();
        move |id: String| {
            let Some(item) = by_id.get(&id).filter(|item| item.branches()) else { return };
            let open = item.is_open(&overrides.peek());
            if open {
                let row = tree.get().and_then(|tree| tree.query_html(&format!("{TREE_ITEM}[data-tree-id=\"{}\"]", quoted(&id))));
                if let (Some(row), Some(focused)) = (row, active_element())
                    && focused != row
                    && row.contains(Some(&focused))
                {
                    let _ = row.focus();
                    active.set(Some(id.clone()));
                }
            }
            overrides.write().insert(id, !open);
        }
    });

    let opened = overrides();
    let tabbable = tree_tabbable(&tree_rows(&items, &opened), active().as_deref());
    let look = TreeLook { base_id, tabbable, overrides: opened, density, rising, expandable: items.iter().any(TreeListItemData::branches), toggle };
    let rows = tree_items(&items, 0, "", &look, &mut 0);

    let mut focus_row = move |row: Option<&HtmlElement>| {
        if let Some(row) = row {
            let _ = row.focus();
            active.set(row.get_attribute("data-tree-id"));
        }
    };

    let pressed = move |event: KeyboardEvent| {
        if let Some(on_key_down) = on_key_down {
            on_key_down.call(event.clone());
        }
        if event.is_prevented() || event.is_composing() {
            return;
        }
        let (Some(tree), Some(target)) = (tree.get(), event.native_target()) else { return };
        let rows = tree.query_all_html(TREE_ITEM);
        let Some(at) = rows.iter().position(|row| **row == target) else { return };
        let row = &rows[at];
        let Some(item) = row.get_attribute("data-tree-id").and_then(|id| by_id.get(&id)) else { return };
        let open = item.is_open(&overrides.peek());
        let key = event.key().to_string();
        match key.as_str() {
            "ArrowDown" => focus_row(rows.get(at + 1)),
            "ArrowUp" => focus_row(at.checked_sub(1).and_then(|at| rows.get(at))),
            "Home" => focus_row(rows.first()),
            "End" => focus_row(rows.last()),
            "ArrowRight" if open => focus_row(rows.get(at + 1)),
            "ArrowRight" if item.branches() => toggle.call(item.id.clone()),
            "ArrowRight" => {}
            "ArrowLeft" if open => toggle.call(item.id.clone()),
            "ArrowLeft" => focus_row(row.parent_element().and_then(|parent| parent.closest_html(TREE_ITEM)).as_ref()),
            "Enter" | " " => {
                if item.on_click.is_none() {
                    toggle.call(item.id.clone());
                } else if let Some(line) = row.query_html(":scope > [data-tree-row]") {
                    line.click();
                }
            }
            _ => {
                let held = event.modifiers();
                if held.alt() || held.ctrl() || held.meta() || jskit::text::len(&key) != 1 {
                    return;
                }
                let labels: Vec<String> = rows
                    .iter()
                    .map(|row| row.query_html(":scope > [data-tree-row] [data-tree-label]").and_then(|label| label.text_content()).unwrap_or_default())
                    .collect();
                let mut memory = typed.write();
                memory.press(&key, jskit::time::now_ms());
                let hit = memory.find(at, &labels);
                drop(memory);
                let Some(hit) = hit else { return };
                focus_row(rows.get(hit));
            }
        }
        event.prevent_default();
    };

    rsx! {
        div { onmounted: root.mount(), class: classes!("min-w-0", class), onkeydown: pressed, ..attributes,
            ul {
                onmounted: tree.mount(),
                role: "tree",
                "aria-label": label,
                class: "m-0 flex list-none flex-col gap-0.5 p-0",
                onfocusin: move |event| {
                    let row = event.native_target().and_then(|target| target.closest_html(TREE_ITEM));
                    if let Some(id) = row.and_then(|row| row.get_attribute("data-tree-id")) {
                        active.set(Some(id));
                    }
                },
                {rows}
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineItem {
    pub id: String,
    pub label: String,
    pub level: i64,
}

fn outline_indent(level: i64) -> &'static str {
    match level {
        ..=2 => "ps-3",
        3 => "ps-6",
        4 => "ps-9",
        _ => "ps-12",
    }
}

#[component]
pub fn Outline(
    items: Vec<OutlineItem>,
    active_id: Option<String>,
    label: Option<String>,
    #[props(default = OutlineDensity::Default)] density: OutlineDensity,
    #[props(default = true)] has_scroll_on_click: bool,
    class: Option<String>,
) -> Element {
    let mut own = use_signal(|| None::<String>);
    let active = active_id.or_else(|| own());

    let go = use_callback(move |id: String| {
        let Some(target) = document().get_element_by_id(&id) else { return false };
        if has_scroll_on_click {
            let options = web_sys::ScrollIntoViewOptions::new();
            options.set_behavior(if prefers_reduced_motion() { web_sys::ScrollBehavior::Auto } else { web_sys::ScrollBehavior::Smooth });
            options.set_block(web_sys::ScrollLogicalPosition::Start);
            target.scroll_into_view_with_scroll_into_view_options(&options);
        }
        if let Ok(history) = window().history() {
            let _ = history.push_state_with_url(&JsValue::NULL, "", Some(&format!("#{id}")));
        }
        own.set(Some(id));
        true
    });

    rsx! {
        nav { "aria-label": label.unwrap_or_else(|| tc!("list", "Contents")), class: classes!("min-w-0", class),
            ul { class: "m-0 flex list-none flex-col border-s border-line p-0",
                for item in items {
                    OutlineRow {
                        key: "{item.id}",
                        is_active: Some(&item.id) == active.as_ref(),
                        is_compact: density == OutlineDensity::Compact,
                        item,
                        on_go: go,
                    }
                }
            }
        }
    }
}

#[component]
fn OutlineRow(item: OutlineItem, is_active: bool, is_compact: bool, on_go: Callback<String, bool>) -> Element {
    let (click_id, key_id) = (item.id.clone(), item.id.clone());
    rsx! {
        li { class: "min-w-0",
            a {
                href: "#{item.id}",
                "aria-current": is_active.then_some("location"),
                onclick: move |event| {
                    let held = event.modifiers();
                    if event.is_prevented() || held.meta() || held.alt() || held.ctrl() || held.shift() {
                        return;
                    }
                    if on_go.call(click_id.clone()) {
                        event.prevent_default();
                    }
                },
                onkeydown: move |event| {
                    if event.key().to_string() == " " && !event.is_prevented() && on_go.call(key_id.clone()) {
                        event.prevent_default();
                    }
                },
                class: classes!(
                    "-ms-px block truncate border-s-2 border-transparent pe-2 text-body text-ink-secondary no-underline",
                    "transition-colors duration-(--duration-hover) hover:text-ink motion-reduce:transition-none",
                    if is_compact { "py-0.5" } else { "py-1.5" },
                    outline_indent(item.level),
                    is_active.then_some("border-ink font-medium text-ink"),
                ),
                "{item.label}"
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct GroupState {
    opened: Vec<String>,
    toggle: Callback<String>,
    density: Option<ItemDensity>,
    divided: bool,
    chevron_position: Option<ChevronPosition>,
}

#[derive(Clone, Copy)]
struct CollapsibleGroupContext(Option<Signal<GroupState>>);

#[component]
fn CollapsibleBody(children: Element) -> Element {
    use_context_provider(|| CollapsibleGroupContext(None));
    children
}

fn trigger_density(density: ItemDensity) -> &'static str {
    match density {
        ItemDensity::Compact => "py-1",
        ItemDensity::Balanced => "py-2",
        ItemDensity::Spacious => "py-3",
    }
}

fn content_density(density: ItemDensity) -> &'static str {
    match density {
        ItemDensity::Compact => "pb-1",
        ItemDensity::Balanced => "pb-2",
        ItemDensity::Spacious => "pb-3",
    }
}

#[component]
pub fn Collapsible(
    trigger: Element,
    is_open: Option<bool>,
    on_open_change: Option<EventHandler<bool>>,
    value: Option<String>,
    chevron_position: Option<ChevronPosition>,
    animated_layout: Option<AnimatedLayout>,
    class: Option<String>,
    reference: Option<ElementRef>,
    children: Element,
) -> Element {
    let _ = animated_layout;
    let own_ref = use_element();
    let root = reference.unwrap_or(own_ref);
    let context = use_hook(|| try_consume_context::<CollapsibleGroupContext>().and_then(|CollapsibleGroupContext(group)| group));
    let group = context.map(|group| group());
    let mut own = use_signal(|| true);
    let content_id = use_id();
    let grouped = group.as_ref().zip(value).map(|(group, value)| (group.opened.contains(&value), group.toggle, value));
    let open = grouped.as_ref().map_or_else(|| is_open.unwrap_or_else(|| own()), |(open, ..)| *open);
    let position = chevron_position.or(group.as_ref().and_then(|group| group.chevron_position)).unwrap_or(ChevronPosition::End);
    let density = group.as_ref().and_then(|group| group.density);

    let toggle = move |_| {
        if let Some((_, toggle, value)) = &grouped {
            toggle.call(value.clone());
            return;
        }
        if is_open.is_none() {
            own.set(!open);
        }
        if let Some(on_open_change) = on_open_change {
            on_open_change.call(!open);
        }
    };

    let at_start = position == ChevronPosition::Start;
    let chevron_class = classes!(
        "flex-none text-ink-tertiary transition-transform duration-(--duration-fold) ease-fold motion-reduce:transition-none",
        open.then_some(if at_start { "rotate-90" } else { "rotate-180" }),
    );

    rsx! {
        div {
            onmounted: root.mount(),
            class: classes!("w-full min-w-0", group.as_ref().is_some_and(|group| group.divided).then_some("border-t border-line first:border-t-0"), class),
            button {
                r#type: "button",
                "aria-expanded": if open { "true" } else { "false" },
                "aria-controls": content_id.clone(),
                onclick: toggle,
                class: classes!("flex w-full min-w-0 items-center gap-2 rounded-md text-start text-body font-medium text-ink", density.map(trigger_density)),
                if at_start {
                    ChevronRight { size: 12, class: chevron_class.clone() }
                }
                span { class: "min-w-0 flex-1", {trigger} }
                if !at_start {
                    ChevronDown { size: 12, class: chevron_class }
                }
            }
            div { id: content_id, "inert": (!open).then_some(""), "data-open": open.then_some("true"), class: "ui-fold min-w-0",
                div {
                    div { class: classes!("min-w-0 text-body text-ink", density.map_or("pt-1", content_density)),
                        CollapsibleBody { {children} }
                    }
                }
            }
        }
    }
}

pub fn toggled_group(kind: CollapsibleGroupType, opened: &[String], item: &str) -> Vec<String> {
    let was_open = opened.iter().any(|each| each == item);
    match (kind, was_open) {
        (CollapsibleGroupType::Single, true) => Vec::new(),
        (CollapsibleGroupType::Single, false) => vec![item.to_owned()],
        (CollapsibleGroupType::Multiple, true) => opened.iter().filter(|each| *each != item).cloned().collect(),
        (CollapsibleGroupType::Multiple, false) => opened.iter().cloned().chain([item.to_owned()]).collect(),
    }
}

#[component]
pub fn CollapsibleGroup(
    #[props(default = CollapsibleGroupType::Single)] r#type: CollapsibleGroupType,
    value: Option<Vec<String>>,
    on_change: Option<EventHandler<Vec<String>>>,
    #[props(default = false)] has_dividers: bool,
    density: Option<ItemDensity>,
    chevron_position: Option<ChevronPosition>,
    class: Option<String>,
    children: Element,
) -> Element {
    let mut own = use_signal(Vec::<String>::new);
    let controlled = value.is_some();
    let opened = value.unwrap_or_else(|| own());
    let toggle = use_callback({
        let opened = opened.clone();
        move |item: String| {
            let next = toggled_group(r#type, &opened, &item);
            if !controlled {
                own.set(next.clone());
            }
            if let Some(on_change) = on_change {
                on_change.call(next);
            }
        }
    });
    let state = GroupState { opened, toggle, density: density.or(has_dividers.then_some(ItemDensity::Balanced)), divided: has_dividers, chevron_position };
    use_provided(state, |state| CollapsibleGroupContext(Some(state)));

    if has_dividers {
        rsx! {
            div { class: classes!("min-w-0", class), {children} }
        }
    } else {
        children
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, children: Vec<TreeListItemData>) -> TreeListItemData {
        TreeListItemData { children, ..TreeListItemData::new(id, VNode::empty()) }
    }

    fn ids(rows: &[&TreeListItemData]) -> String {
        rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn 펼친_가지의_줄만_차례로_센다() {
        let open = TreeListItemData { is_expanded: true, ..item("a", vec![item("a1", vec![item("a1x", Vec::new())]), item("a2", Vec::new())]) };
        let items = [open, TreeListItemData { is_expanded: true, ..item("b", Vec::new()) }];
        assert_eq!(ids(&tree_rows(&items, &HashMap::new())), "a a1 a2 b");
        assert_eq!(ids(&tree_rows(&items, &HashMap::from([("a1".to_owned(), true)]))), "a a1 a1x a2 b");
        assert_eq!(ids(&tree_rows(&items, &HashMap::from([("a".to_owned(), false), ("a1".to_owned(), true)]))), "a b");
    }

    #[test]
    fn 탭으로_닿는_줄은_옮긴_곳과_고른_것과_첫_줄_차례로_정한다() {
        let chosen = TreeListItemData { is_selected: true, ..item("b", Vec::new()) };
        let items = [item("a", Vec::new()), chosen, item("c", Vec::new())];
        let rows = tree_rows(&items, &HashMap::new());
        assert_eq!(tree_tabbable(&rows, Some("c")).as_deref(), Some("c"));
        assert_eq!(tree_tabbable(&rows, Some("gone")).as_deref(), Some("b"));
        assert_eq!(tree_tabbable(&rows[..1], None).as_deref(), Some("a"));
        assert_eq!(tree_tabbable(&[], None), None);
    }

    #[test]
    fn 글자를_치면_다음_줄부터_찾고_이어_치면_제자리부터_찾는다() {
        let labels = ["apple", " Avocado", "banana", "김치"].map(str::to_owned);
        let mut typed = Typeahead::default();
        typed.press("A", 1000);
        assert_eq!(typed.find(0, &labels), Some(1));
        assert_eq!(typed.find(1, &labels), Some(0));
        assert_eq!(typed.press("v", 1400), "av");
        assert_eq!(typed.find(1, &labels), Some(1));
        assert_eq!(typed.press("김", 1901), "김");
        assert_eq!(typed.find(3, &labels), Some(3));
        assert_eq!(typed.press("z", 3000), "z");
        assert_eq!(typed.find(0, &labels), None);
    }

    #[test]
    fn 묶음은_하나만_또는_여럿을_연다() {
        let open = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect::<Vec<_>>();
        assert_eq!(toggled_group(CollapsibleGroupType::Single, &open(&["a"]), "b"), ["b"]);
        assert_eq!(toggled_group(CollapsibleGroupType::Single, &open(&["a"]), "a"), open(&[]));
        assert_eq!(toggled_group(CollapsibleGroupType::Multiple, &open(&["a"]), "b"), ["a", "b"]);
        assert_eq!(toggled_group(CollapsibleGroupType::Multiple, &open(&["a", "b"]), "a"), ["b"]);
    }
}
