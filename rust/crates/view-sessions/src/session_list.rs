use shared_protocol::{SessionListGroup, SessionListState, SessionListViewPatch};
use shared_session::{SESSION_LIST_MENU, SessionGrouping, SessionListKey, SessionRowIndicator, SessionSort, SessionStatusFilter};
use ui_base::prelude::*;
use ui_kit::icons::{ChevronRight, CornerDownRight, Ellipsis, GitBranch, ListFilter, Plus};
use ui_kit::ui::{Item, ItemDensity, Text, TextColor, TextType};
use ui_kit::{Badge, ContextMenu, ContextMenuAt, IconButton, Menu, MenuAlign, MenuItem, MenuTrigger, Role, Size, Spinner, StatusDot};

const COLLAPSED_KEY: &str = "soguem.sessionGroupsCollapsed";

pub fn use_collapsed_groups() -> StoredSet {
    use_external_stored_set(COLLAPSED_KEY)
}

pub fn view_patch(key: SessionListKey, value: &str) -> SessionListViewPatch {
    let mut patch = SessionListViewPatch::default();
    match key {
        SessionListKey::Status => patch.status = SessionStatusFilter::parse(value),
        SessionListKey::GroupBy => patch.group_by = SessionGrouping::parse(value),
        SessionListKey::SortBy => patch.sort_by = SessionSort::parse(value),
    }
    patch
}

#[component]
pub fn SessionListFilter(list: SessionListState, on_change: EventHandler<SessionListViewPatch>, on_reset: EventHandler<()>) -> Element {
    let view = list.view;
    let filtered = list.filtered;
    let mut items: Vec<MenuItem> = Vec::new();
    for group in SESSION_LIST_MENU {
        for (index, option) in group.options.iter().enumerate() {
            let (key, value) = (group.key, option.value);
            let item = MenuItem::new(option.label(), move || on_change.call(view_patch(key, value))).checked(view.value(key) == value);
            items.push(if index == 0 { item.section(group.title()) } else { item });
        }
    }
    if filtered {
        items.push(MenuItem::new(tc!("sessions", "Reset to default"), move || on_reset.call(())).divider(true));
    }
    rsx! {
        Menu {
            align: MenuAlign::Right,
            items,
            trigger: move |menu: MenuTrigger| rsx! {
                IconButton {
                    size: Size::Xs,
                    label: if filtered { t!("Filter (on)") } else { t!("Filter") },
                    aria_pressed: filtered,
                    on_click: move |_| menu.open.call(()),
                    ListFilter { size: 12 }
                }
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ListMenu {
    at: Signal<Option<ContextMenuAt>>,
    open_on_press: CopyValue<bool>,
    button: ElementRef,
}

fn use_list_menu() -> ListMenu {
    ListMenu { at: use_signal(|| None), open_on_press: use_hook(|| CopyValue::new(false)), button: use_element() }
}

impl ListMenu {
    fn is_open(&self) -> bool {
        matches!(*self.at.read(), Some(ContextMenuAt::Button(_)))
    }

    fn at(&self) -> Option<ContextMenuAt> {
        (self.at)()
    }

    fn put(mut self, at: Option<ContextMenuAt>) {
        self.at.set(at);
    }

    fn point(self, event: &MouseEvent) {
        event.prevent_default();
        self.put(Some(ContextMenuAt::pointer(event)));
    }

    fn press(mut self) {
        let open = matches!(*self.at.peek(), Some(ContextMenuAt::Button(_)));
        self.open_on_press.set(open);
    }

    fn toggle(mut self) {
        if self.open_on_press.replace(false) {
            return;
        }
        let Some(button) = self.button.element().map(|button| button.rect()) else { return };
        let open = matches!(*self.at.peek(), Some(ContextMenuAt::Button(_)));
        self.put((!open).then_some(ContextMenuAt::Button(button)));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GroupSummary {
    pub badge: i64,
    pub working: bool,
}

pub fn group_summary(group: &SessionListGroup) -> GroupSummary {
    GroupSummary { badge: group.rows.iter().map(|row| row.badge).sum(), working: group.rows.iter().any(|row| row.indicator == SessionRowIndicator::Working) }
}

#[component]
pub fn SessionGroupHeader(
    title: Element,
    collapsed: bool,
    on_toggle: EventHandler<()>,
    menu: Vec<MenuItem>,
    on_new: Option<EventHandler<()>>,
    new_label: Option<String>,
    summary: Option<GroupSummary>,
) -> Element {
    let list_menu = use_list_menu();
    let has_menu = !menu.is_empty();
    rsx! {
        div {
            class: "ss-group-head",
            oncontextmenu: move |event| {
                if has_menu {
                    list_menu.point(&event);
                }
            },
            button {
                r#type: "button",
                class: "ss-group-toggle",
                "aria-expanded": (!collapsed).to_string(),
                onclick: move |_| on_toggle.call(()),
                ChevronRight { size: 12, class: "ss-group-chevron" }
                Text { r#type: TextType::Supporting, color: TextColor::Tertiary, max_lines: 1, {title} }
            }
            if let Some(summary) = summary.filter(|_| collapsed) {
                span { class: "ss-group-summary",
                    if summary.working {
                        StatusDot { role: Role::Accent, pulse: true, label: t!("Working") }
                    }
                    Badge { count: summary.badge }
                }
            }
            span { class: "spacer" }
            span { class: "ss-group-actions",
                if let Some(on_new) = on_new {
                    IconButton {
                        size: Size::Xs,
                        label: new_label.unwrap_or_else(|| t!("New session")),
                        on_click: move |_| on_new.call(()),
                        Plus { size: 12 }
                    }
                }
                if has_menu {
                    IconButton {
                        size: Size::Xs,
                        label: t!("Group menu"),
                        "data-open": list_menu.is_open().to_string(),
                        reference: list_menu.button,
                        on_mouse_down: move |_| list_menu.press(),
                        on_click: move |_| list_menu.toggle(),
                        Ellipsis { size: 12 }
                    }
                }
            }
            ContextMenu { at: list_menu.at(), items: menu, on_close: move |()| list_menu.put(None) }
        }
    }
}

pub fn row_title(title: &str, meta: Option<&str>) -> String {
    match meta {
        Some(meta) => format!("{title} · {meta}"),
        None => title.to_owned(),
    }
}

#[component]
pub fn SessionRowView(
    title: String,
    meta: Option<String>,
    #[props(default)] worktree: bool,
    indicator: SessionRowIndicator,
    status_label: String,
    badge: i64,
    emphasized: bool,
    dim: bool,
    #[props(default)] nested: bool,
    selected: bool,
    #[props(default)] pending: bool,
    #[props(default)] fresh: bool,
    menu: Vec<MenuItem>,
    on_select: EventHandler<()>,
    #[props(default)] renaming: bool,
    on_commit: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let list_menu = use_list_menu();
    let has_menu = !menu.is_empty();
    let meta = meta.or_else(|| worktree.then(|| "worktree".to_owned()));
    let hint = row_title(&title, meta.as_deref());
    let select = use_callback(move |_: MouseEvent| on_select.call(()));
    let label = if renaming {
        rsx! {
            RenameField { initial: title, on_commit, on_cancel }
        }
    } else {
        rsx! {
            span { class: "ss-session-line",
                if nested {
                    CornerDownRight { size: 12, class: "ss-row-nested-mark", "aria-label": t!("Delegated task") }
                }
                span { class: classes!("ss-session-name", emphasized.then_some("ss-session-strong")), {title} }
                if let Some(meta) = meta {
                    span { class: "ss-session-meta",
                        span { class: "ss-session-meta-text",
                            if worktree {
                                GitBranch { size: 12 }
                            }
                            span { class: "truncate", {meta} }
                        }
                    }
                }
            }
        }
    };
    let end_content = rsx! {
        span { class: "ss-row-end",
            span { class: "ss-row-status", title: status_label.clone(),
                if pending {
                    Spinner { size: 11 }
                } else {
                    RowIndicator { indicator, badge, emphasized, label: status_label.clone() }
                }
            }
            if has_menu && !pending {
                span { class: "ss-row-more", onclick: move |event| event.halt(),
                    IconButton {
                        size: Size::Xs,
                        label: t!("Session menu"),
                        "data-open": list_menu.is_open().to_string(),
                        reference: list_menu.button,
                        on_mouse_down: move |_| list_menu.press(),
                        on_click: move |_| list_menu.toggle(),
                        Ellipsis { size: 12 }
                    }
                }
            }
        }
    };
    rsx! {
        Item {
            r#as: "div",
            role: "option",
            tabindex: "-1",
            density: ItemDensity::Compact,
            class: classes!("ss-session-row rounded-xl", dim.then_some("ss-row-dim"), nested.then_some("ss-row-nested"), fresh.then_some("ui-flash")),
            is_selected: selected,
            title: hint,
            on_click: (!renaming).then_some(select),
            on_context_menu: move |event: MouseEvent| {
                if has_menu {
                    list_menu.point(&event);
                }
            },
            label,
            end_content,
        }
        ContextMenu { at: list_menu.at(), items: menu, on_close: move |()| list_menu.put(None) }
    }
}

#[component]
fn RowIndicator(indicator: SessionRowIndicator, badge: i64, emphasized: bool, label: String) -> Element {
    match indicator {
        SessionRowIndicator::NeedsInput if badge > 0 => rsx! { Badge { count: badge } },
        SessionRowIndicator::NeedsInput => rsx! { StatusDot { role: Role::Brand, label } },
        SessionRowIndicator::Working => rsx! { StatusDot { role: Role::Accent, pulse: true, label } },
        SessionRowIndicator::Failed => rsx! { StatusDot { role: Role::Red, label } },
        SessionRowIndicator::Ended => rsx! { StatusDot { label } },
        SessionRowIndicator::None if emphasized => rsx! { StatusDot { role: Role::Accent, label: t!("Unread reply") } },
        SessionRowIndicator::None => rsx! {},
    }
}

#[component]
fn RenameField(initial: String, on_commit: EventHandler<String>, on_cancel: EventHandler<()>) -> Element {
    let mut draft = use_signal(move || initial);
    let input = use_element();
    use_mount(move || input.focus());
    rsx! {
        input {
            class: "ss-title-input ss-row-rename",
            value: draft(),
            spellcheck: "false",
            placeholder: t!("Session title"),
            onmounted: input.mount(),
            onclick: move |event| event.halt(),
            oninput: move |event| draft.set(event.value()),
            onblur: move |_| on_cancel.call(()),
            onkeydown: move |event| {
                if event.is_composing() {
                    return;
                }
                match event.key() {
                    Key::Escape => on_cancel.call(()),
                    Key::Enter => on_commit.call(draft.peek().trim().to_owned()),
                    _ => {}
                }
            },
        }
    }
}

#[component]
pub fn SessionGroupRows(open: bool, children: Element) -> Element {
    rsx! {
        div { class: "ss-group-rows", hidden: !open, {children} }
    }
}

#[component]
pub fn SessionGroupView(
    group: SessionListGroup,
    headless: bool,
    collapsed: bool,
    on_toggle: EventHandler<()>,
    menu: Vec<MenuItem>,
    on_new: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    let new_label = on_new.map(|_| t!("New session in {title}", title = group.title.clone()));
    rsx! {
        div { class: "ss-group",
            if !headless {
                SessionGroupHeader {
                    title: rsx! { "{group.title}" },
                    collapsed,
                    on_toggle,
                    menu,
                    summary: group_summary(&group),
                    on_new,
                    new_label,
                }
            }
            SessionGroupRows { open: headless || !collapsed, {children} }
        }
    }
}
