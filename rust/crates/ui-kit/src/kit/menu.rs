use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::use_drop;
use ui_base::prelude::*;
use web_sys::{HtmlElement, Node};

use super::label::Label;
use crate::ui::{
    Alignment, DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuDivider, DropdownMenuGroup, DropdownMenuItem, DropdownMenuTriggerProps, MenuItemVariant,
    Placement, px,
};

const MENU_MAX_HEIGHT: f64 = 480.0;

#[derive(Clone)]
pub struct Action {
    scope: ScopeHandle,
    run: Rc<RefCell<dyn FnMut()>>,
}

impl Action {
    pub fn new(run: impl FnMut() + 'static) -> Self {
        Action { scope: ScopeHandle::current(), run: Rc::new(RefCell::new(run)) }
    }

    pub fn call(&self) {
        self.scope.run(|| (self.run.borrow_mut())());
    }
}

impl PartialEq for Action {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.run, &other.run)
    }
}

#[derive(Clone, PartialEq)]
pub struct MenuItem {
    pub label: Element,
    pub on_select: Action,
    pub danger: bool,
    pub disabled: bool,
    pub section: Option<String>,
    pub checked: Option<bool>,
    pub divider: bool,
}

impl MenuItem {
    pub fn new(label: impl Into<Label>, on_select: impl FnMut() + 'static) -> Self {
        MenuItem { label: label.into().0, on_select: Action::new(on_select), danger: false, disabled: false, section: None, checked: None, divider: false }
    }

    pub fn danger(self, danger: bool) -> Self {
        MenuItem { danger, ..self }
    }

    pub fn disabled(self, disabled: bool) -> Self {
        MenuItem { disabled, ..self }
    }

    pub fn section(self, section: impl Into<String>) -> Self {
        MenuItem { section: Some(section.into()), ..self }
    }

    pub fn checked(self, checked: bool) -> Self {
        MenuItem { checked: Some(checked), ..self }
    }

    pub fn divider(self, divider: bool) -> Self {
        MenuItem { divider, ..self }
    }
}

fn menu_groups(items: Vec<MenuItem>) -> Vec<(Option<String>, Vec<(usize, MenuItem)>)> {
    let mut groups: Vec<(Option<String>, Vec<(usize, MenuItem)>)> = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        if groups.is_empty() || item.section.is_some() || item.divider {
            groups.push((item.section.clone(), Vec::new()));
        }
        if let Some((_, rows)) = groups.last_mut() {
            rows.push((index, item));
        }
    }
    groups
}

fn menu_row(index: usize, item: MenuItem) -> Element {
    let label = Label(item.label).inline();
    let on_select = item.on_select;
    let is_disabled = item.disabled;
    match item.checked {
        Some(value) => rsx! {
            DropdownMenuCheckboxItem { key: "{index}", label, value, on_change: move |_| on_select.call(), is_disabled, has_close_on_select: false }
        },
        None => {
            let variant = if item.danger { MenuItemVariant::Destructive } else { MenuItemVariant::Default };
            rsx! { DropdownMenuItem { key: "{index}", label, on_click: move |_| on_select.call(), is_disabled, variant } }
        }
    }
}

fn menu_rows(items: Vec<MenuItem>) -> Element {
    rsx! {
        for (at , (title , rows)) in menu_groups(items).into_iter().enumerate() {
            Fragment { key: "{at}",
                if at > 0 {
                    DropdownMenuDivider {}
                }
                if let Some(title) = title {
                    DropdownMenuGroup { title,
                        for (index , item) in rows {
                            {menu_row(index, item)}
                        }
                    }
                } else {
                    for (index , item) in rows {
                        {menu_row(index, item)}
                    }
                }
            }
        }
    }
}

jskit::string_enum! {
    pub enum MenuAlign { Left = "left", Right = "right" }
}

#[derive(Clone, Copy, PartialEq)]
pub struct MenuTrigger {
    pub open: EventHandler<()>,
    pub is_open: bool,
}

#[component]
pub fn Menu(trigger: Callback<MenuTrigger, Element>, items: Vec<MenuItem>, #[props(default = MenuAlign::Left)] align: MenuAlign) -> Element {
    let mut open = use_signal(|| false);
    let mut pressed_open = use_hook(|| CopyValue::new(None::<bool>));
    let anchor = use_element();
    let toggle = use_callback(move |()| {
        let was = pressed_open.write().take().unwrap_or_else(|| *open.peek());
        open.set(!was);
    });
    use_listener(Target::Element(anchor), "pointerdown", true, move |_| pressed_open.set(Some(*open.peek())));
    rsx! {
        DropdownMenu {
            is_menu_open: open(),
            on_open_change: move |next| open.set(next),
            placement: Placement::Below,
            alignment: if align == MenuAlign::Right { Alignment::End } else { Alignment::Start },
            menu_width: "max-content",
            menu_max_height: MENU_MAX_HEIGHT,
            render_trigger: move |handle: DropdownMenuTriggerProps| rsx! {
                span {
                    class: "menu-anchor",
                    onmounted: move |event| {
                        anchor.assign(&event);
                        handle.reference.call(event);
                    },
                    id: "{handle.id}",
                    "data-open": "{open}",
                    onclick: move |_| pressed_open.set(None),
                    {trigger.call(MenuTrigger { open: toggle, is_open: open() })}
                }
            },
            {menu_rows(items)}
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ContextMenuAt {
    Point { x: f64, y: f64 },
    Button(Rect),
}

impl ContextMenuAt {
    pub fn pointer(event: &MouseEvent) -> Self {
        let (x, y) = event.point();
        ContextMenuAt::Point { x, y }
    }

    fn style(self) -> String {
        let (left, top, width, height) = match self {
            ContextMenuAt::Point { x, y } => (x, y, 1.0, 1.0),
            ContextMenuAt::Button(rect) => (rect.left, rect.top, rect.width.max(1.0), rect.height.max(1.0)),
        };
        format!("left:{};top:{};width:{};height:{}", px(left), px(top), px(width), px(height))
    }
}

fn page_root(mark: &HtmlElement) -> Option<Node> {
    let body: Node = document().body()?.into();
    let mut at: Node = mark.clone().into();
    loop {
        let parent = at.parent_node()?;
        if parent == body {
            return Some(at);
        }
        at = parent;
    }
}

fn menu_host(mark: &HtmlElement) -> Option<Node> {
    if let Some(modal) = mark.closest_html("dialog:modal") {
        return Some(modal.into());
    }
    let modals = document().query_selector_all("dialog:modal").ok().map(|found| html_list(&found)).unwrap_or_default();
    modals.into_iter().last().map(Node::from).or_else(|| page_root(mark))
}

#[component]
pub fn ContextMenu(at: Option<ContextMenuAt>, items: Vec<MenuItem>, on_close: EventHandler<()>) -> Element {
    let mark = use_element();
    let point = use_element();
    let moved = use_hook(|| Rc::new(RefCell::new(None::<HtmlElement>)));
    let mut last = use_hook(|| CopyValue::new(None::<ContextMenuAt>));
    if at.is_some() {
        last.set(at);
    }
    let opened = at.is_some();
    use_layout(opened, {
        let moved = moved.clone();
        move || {
            let (Some(mark), Some(point)) = (mark.get(), point.get()) else { return };
            if !opened {
                return;
            }
            let Some(host) = menu_host(&mark) else { return };
            if point.parent_node().as_ref() != Some(&host) {
                let _ = host.append_child(&point);
            }
            moved.replace(Some(point));
        }
    });
    use_drop(move || {
        if let Some(point) = moved.take() {
            point.remove();
        }
    });
    let box_at = last.cloned();
    rsx! {
        span { onmounted: mark.mount(), hidden: true,
            if let Some(at) = box_at {
                span {
                    onmounted: point.mount(),
                    class: "kit-menu-point",
                    oncontextmenu: move |event| {
                        event.prevent_default();
                        event.halt();
                    },
                    onclick: move |event| event.halt(),
                    DropdownMenu {
                        is_menu_open: opened,
                        on_open_change: move |open: bool| {
                            if !open {
                                on_close.call(());
                            }
                        },
                        placement: Placement::Below,
                        alignment: if matches!(at, ContextMenuAt::Button(_)) { Alignment::End } else { Alignment::Start },
                        menu_width: "max-content",
                        menu_max_height: MENU_MAX_HEIGHT,
                        render_trigger: move |handle: DropdownMenuTriggerProps| rsx! {
                            span { onmounted: handle.reference, id: "{handle.id}", "aria-hidden": "true", class: "kit-menu-anchor", style: at.style() }
                        },
                        {menu_rows(items)}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str) -> MenuItem {
        MenuItem { label: VNode::empty(), section: None, ..MenuItem::new(label, || {}) }
    }

    #[test]
    fn 구획과_가름선에서_묶음이_나뉜다() {
        let dom = VirtualDom::new(|| rsx! {});
        dom.in_scope(ScopeId::ROOT, || {
            let items = vec![item("가"), item("나"), item("다").section("구획"), item("라"), item("마").divider(true)];
            let groups: Vec<(Option<String>, Vec<usize>)> =
                menu_groups(items).into_iter().map(|(title, rows)| (title, rows.into_iter().map(|(index, _)| index).collect())).collect();
            assert_eq!(groups, [(None, vec![0, 1]), (Some("구획".to_owned()), vec![2, 3]), (None, vec![4])]);
        });
    }
}
