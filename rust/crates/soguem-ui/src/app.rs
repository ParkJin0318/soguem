use std::rc::Rc;

use dioxus::web::WebEventExt;
use jskit::num;
use shared_base::{MODULE_IDS, ModuleID, SESSION_SECTION};
use shared_protocol::{AppStateValue, KNOWLEDGE_TOPIC, KnowledgeStateValue, Topic, topics};
use ui_base::icons::{ArrowLeftRight, Search, X};
use ui_base::prelude::*;
use ui_base::{
    ConnectionStatus, DaemonClient, ElementExt, ElementRef, ListenerOptions, PaneFocusProvider, SectionID, Target, after, force_scheme, is_section_id,
    on_navigate, section_info, use_connection_status, use_core, use_external_stored_flag, use_listener, use_listener_when, use_measure, use_topic,
};
use ui_kit::gallery::KitGallery;
use ui_kit::ui::{
    AppShell, ContextMenu, ContextMenuOption, ContextMenuSize, DropdownMenuItemData, Kbd, SideNav, SideNavCollapsible, SideNavItem, SideNavResizable,
    SideNavSection, ToastLayer,
};
use ui_kit::{Banner, IconButton, Role, Size, TooltipHost};
use ui_session::{InAppLinksProvider, use_session_panels_provider, use_session_text_size_sync};
use view_meetings::MeetingOverlays;
use view_sessions::{SessionSidebar, SessionSidebarActions, SessionsProvider};
use wasm_bindgen::JsCast;

use crate::initial_hash::initial_hash;
use crate::knowledge_palette::KnowledgePalette;
use crate::layout::{Layout, LayoutGroup};
use crate::notifications::use_system_notifications;
use crate::onboarding::OnboardingView;
use crate::onboarding::fixture_route::onboarding_fixture_requested;
use crate::panes::{
    PANE_KEY_STEP_PX, PANE_MIN_PX, PANE_RATIO, PaneLayout, clamp_ratio, close_pane, cycle_focus, focus_pane, focused_section, is_split, load_panes,
    normalize_panes, open_section, save_panes, start_panes, swap_panes,
};
use crate::session_links::session_links;
use crate::session_panels::session_panels;
use crate::views::section_view;

const NARROW_PANE_PX: f64 = 880.0;
const WIDTH_STEP_PX: f64 = 32.0;

fn location_hash() -> String {
    window().location().hash().unwrap_or_default()
}

fn section_from_hash() -> Option<SectionID> {
    let hash = location_hash();
    let path = hash.strip_prefix('#').unwrap_or(&hash);
    let id = path.strip_prefix('/').unwrap_or(path).split('/').next().unwrap_or_default();
    is_section_id(id).then(|| id.to_owned())
}

struct Fixtures {
    kit: bool,
    onboarding: bool,
    search: Option<String>,
    devices: bool,
    desktop: bool,
    browser: bool,
}

fn read_fixtures() -> Fixtures {
    let hash = initial_hash();
    let kit = hash.starts_with("#/kit/fixture");
    if kit {
        force_scheme(hash.split('/').nth(3));
    }
    Fixtures {
        kit,
        onboarding: onboarding_fixture_requested(),
        search: hash.starts_with("#/search/fixture").then(|| hash.clone()),
        devices: hash.starts_with("#/session/fixture/devices"),
        desktop: hash.starts_with("#/session/fixture/desktop"),
        browser: hash.starts_with("#/session/fixture/browser"),
    }
}

thread_local! {
    static FIXTURES: Fixtures = read_fixtures();
}

fn install_fixtures(client: &DaemonClient) {
    FIXTURES.with(|fixtures| {
        if fixtures.onboarding {
            crate::onboarding::dev_fixture::install(client);
        }
        if let Some(hash) = &fixtures.search {
            crate::knowledge_fixture::install(client, hash);
        }
        if fixtures.devices {
            view_devices::dev_fixture::install(client);
        }
        if fixtures.desktop {
            view_desktop::dev_fixture::install(client);
        }
        if fixtures.browser {
            view_browser::dev_fixture::install(client);
        }
    });
}

#[component]
pub fn App() -> Element {
    let app = use_topic::<AppStateValue>(topics::App::NAME);
    let core = use_core();
    use_mount(move || {
        if let Some(client) = core.daemon_client() {
            FIXTURES.with(|_| after(0, move || install_fixtures(&client)));
        }
    });
    let onboarding = app.read().as_ref().filter(|app| app.onboarding).cloned();
    rsx! {
        if let Some(app) = onboarding {
            OnboardingView { app }
            TooltipHost {}
        } else {
            Shell {}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Panes {
    stored: Signal<PaneLayout>,
    layout: Memo<Layout>,
}

impl Panes {
    fn normalized(layout: &Layout, stored: &PaneLayout) -> PaneLayout {
        normalize_panes(stored, |id| layout.shows(id), &layout.home)
    }

    fn shown(self) -> PaneLayout {
        Self::normalized(&self.layout.read(), &self.stored.read())
    }

    fn update(mut self, change: impl FnOnce(&PaneLayout) -> PaneLayout) {
        let next = change(&Self::normalized(&self.layout.peek(), &self.stored.peek()));
        if *self.stored.peek() != next {
            self.stored.set(next);
        }
    }

    fn open(self, id: &str, beside: bool) {
        self.update(|previous| open_section(previous, id, beside));
    }

    fn close(self, id: &str) {
        self.update(|previous| previous.sections.iter().position(|open| open == id).map_or_else(|| previous.clone(), |at| close_pane(previous, at)));
    }

    fn focus(self, id: &str) {
        self.update(|previous| previous.sections.iter().position(|open| open == id).map_or_else(|| previous.clone(), |at| focus_pane(previous, at)));
    }
}

fn initial_panes() -> PaneLayout {
    start_panes(load_panes(is_section_id).as_ref(), section_from_hash().as_deref(), "session")
}

fn row(id: &str, panes: Panes, split: bool) -> Element {
    rsx! { SectionRow { key: "{id}", id: id.to_owned(), panes, split } }
}

fn group_rows(groups: &[LayoutGroup], panes: Panes, split: bool, tail: Option<&str>) -> Element {
    let last = groups.len().saturating_sub(1);
    rsx! {
        for (index , group) in groups.iter().enumerate() {
            NavGroup { key: "{group.id}", title: group.title.clone(), first: index == 0,
                for id in group.sections.iter().map(String::as_str).chain(tail.filter(|_| index == last)) {
                    {row(id, panes, split)}
                }
            }
        }
    }
}

#[component]
fn NavGroup(title: String, first: bool, children: Element) -> Element {
    if title.is_empty() {
        return rsx! { div { class: "nav-group", "data-first": first.then_some(""), {children} } };
    }
    rsx! { SideNavSection { title, {children} } }
}

#[component]
fn SectionRow(id: SectionID, panes: Panes, split: bool) -> Element {
    let Some(info) = section_info(&id) else { return VNode::empty() };
    let shown = panes.shown();
    let at = shown.sections.iter().position(|open| *open == id);
    let is_focused = at == Some(shown.focus);
    let is_open = at.is_some() && !is_focused && split;

    let mut items: Vec<ContextMenuOption> = Vec::new();
    let mut add = |label: String, act: EventHandler<MouseEvent>| {
        let mut item = DropdownMenuItemData::new(label);
        item.on_click = Some(act);
        items.push(item.into());
    };
    let (beside, removed, clicked) = (id.clone(), id.clone(), id);
    let open_beside = use_callback(move |_: MouseEvent| panes.open(&beside, true));
    let swap = use_callback(move |_: MouseEvent| panes.update(swap_panes));
    let remove = use_callback(move |_: MouseEvent| panes.close(&removed));
    match at {
        None => add(t!("Open beside (⌥-click)"), open_beside),
        Some(_) if is_split(&shown) => {
            add(t!("Swap panes"), swap);
            add(t!("Remove from split (⌘⌃W)"), remove);
        }
        Some(_) => {}
    }

    let Icon = info.icon;
    let item = rsx! {
        SideNavItem {
            label: info.title.clone(),
            icon: rsx! { Icon { size: 16, "aria-hidden": "true" } },
            is_selected: is_focused || is_open,
            class: is_open.then(|| "nav-item-open".to_owned()),
            on_click: move |event: MouseEvent| panes.open(&clicked, event.modifiers().alt()),
        }
    };
    if items.is_empty() {
        return item;
    }
    rsx! { ContextMenu { items, size: ContextMenuSize::Sm, label: t!("{title} tab", title = info.title), {item} } }
}

fn plain_meta(event: &web_sys::KeyboardEvent) -> bool {
    event.meta_key() && !event.shift_key() && !event.alt_key() && !event.ctrl_key()
}

#[component]
fn Shell() -> Element {
    let layout = crate::layout::use_layout();
    let stored = use_signal(initial_panes);
    let panes = Panes { stored, layout };
    let shown_panes = use_memo(move || panes.shown());
    let mut visited = use_signal(|| shown_panes.peek().sections.clone());

    let app = use_topic::<AppStateValue>(topics::App::NAME);
    let modules = use_memo(move || -> Vec<(ModuleID, bool)> {
        if let Some(app) = app.read().as_ref() {
            return app.modules.iter().map(|module| (module.id.clone(), module.enabled)).collect();
        }
        let layout = layout.read();
        MODULE_IDS.iter().map(|id| (id.to_string(), layout.enabled(id))).collect()
    });
    let panels = use_memo(move || Rc::new(session_panels(&modules.read())));
    let links = use_memo(move || session_links(&modules.read()));
    use_session_panels_provider(panels());

    let status = use_connection_status();
    use_system_notifications();
    use_session_text_size_sync();
    let nav_flag = use_external_stored_flag("soguem.navCollapsed");
    let collapsed = nav_flag.get();
    let knowledge = use_topic::<KnowledgeStateValue>(KNOWLEDGE_TOPIC);
    let mut searching = use_signal(|| FIXTURES.with(|fixtures| fixtures.search.is_some()));
    let can_search = knowledge.read().as_ref().is_some_and(|state| state.available);

    let detail = use_element();
    let mut width = use_signal(|| f64::INFINITY);
    use_measure(detail, (), move |node| {
        let next = (node.rect().width / WIDTH_STEP_PX).floor() * WIDTH_STEP_PX;
        if *width.peek() != next {
            width.set(next);
        }
    });

    let current_panes = shown_panes();
    let current = focused_section(&current_panes).to_owned();
    let split = is_split(&current_panes) && width() >= PANE_MIN_PX * 2.0;
    let shown = if split { current_panes.sections.clone() } else { vec![current.clone()] };

    use_layout(stored(), move || save_panes(&stored.peek()));

    use_mount(move || {
        let subscription = on_navigate(move |request| panes.open(&request.section, request.beside));
        move || drop(subscription)
    });

    use_listener(Target::Window, "keydown", false, move |event| {
        let Ok(event) = event.dyn_into::<web_sys::KeyboardEvent>() else { return };
        let taken = match event.code().as_str() {
            "Backslash" if plain_meta(&event) => {
                nav_flag.toggle();
                true
            }
            "KeyB" if plain_meta(&event) && !event.default_prevented() => {
                nav_flag.toggle();
                true
            }
            "KeyS" if plain_meta(&event) && !event.default_prevented() && can_search => {
                searching.toggle();
                true
            }
            "Comma" if plain_meta(&event) => {
                panes.open("settings", false);
                true
            }
            "KeyW" if event.meta_key() && event.ctrl_key() && !event.alt_key() && !event.shift_key() => {
                panes.update(|previous| close_pane(previous, previous.focus));
                true
            }
            code @ ("BracketRight" | "BracketLeft") if event.ctrl_key() && !event.meta_key() && !event.alt_key() => {
                panes.update(|previous| cycle_focus(previous, if code == "BracketRight" { 1 } else { -1 }));
                true
            }
            _ => false,
        };
        if taken {
            event.prevent_default();
        }
    });

    use_listener(Target::Window, "hashchange", false, move |_| {
        if let Some(id) = section_from_hash() {
            panes.open(&id, false);
        }
    });

    use_layout(current_panes.sections.clone(), {
        let sections = current_panes.sections.clone();
        move || {
            let fresh: Vec<SectionID> = sections.into_iter().filter(|id| !visited.peek().contains(id)).collect();
            if !fresh.is_empty() {
                visited.write().extend(fresh);
            }
        }
    });

    use_layout(current.clone(), {
        let current = current.clone();
        move || {
            if section_from_hash().as_ref() != Some(&current) {
                let _ = window().location().set_hash(&format!("#/{current}"));
            }
        }
    });

    let sessions_on = layout.read().shows(SESSION_SECTION);
    let session_shown = shown.iter().any(|id| id == SESSION_SECTION);
    let groups = layout.read().groups.clone();
    let mut tab_groups: Vec<LayoutGroup> = groups
        .iter()
        .map(|group| LayoutGroup { sections: group.sections.iter().filter(|id| *id != SESSION_SECTION).cloned().collect(), ..group.clone() })
        .filter(|group| !group.sections.is_empty())
        .collect();
    if tab_groups.is_empty() {
        tab_groups.push(LayoutGroup { id: "tabs".to_owned(), title: String::new(), sections: Vec::new() });
    }

    let header = rsx! {
        div { class: "nav-head", div { class: "nav-titlebar" } }
    };
    let top_content = (sessions_on || can_search).then(|| {
        rsx! {
            div { class: "nav-top",
                SideNavSection { title: t!("Start"), is_header_hidden: true,
                    if sessions_on {
                        SessionSidebarActions { current: session_shown }
                    }
                    if can_search {
                        SideNavItem {
                            label: t!("Search"),
                            icon: rsx! { Search { size: 16, "aria-hidden": "true" } },
                            on_click: move |_| searching.set(true),
                            end_content: rsx! { Kbd { keys: "⌘S" } },
                        }
                    }
                }
                if sessions_on {
                    {group_rows(&tab_groups, panes, split, Some("settings"))}
                }
            }
        }
    });
    let button_label = if collapsed { t!("Expand sidebar (⌘\\)") } else { t!("Collapse sidebar (⌘\\)") };
    let on_collapsed_change = use_callback(move |on: bool| nav_flag.set(on));
    let side_nav = rsx! {
        SideNav {
            class: "nav",
            data_collapsed: collapsed.then(String::new),
            header,
            top_content,
            collapsible: SideNavCollapsible {
                is_collapsed: Some(collapsed),
                on_collapsed_change: Some(on_collapsed_change),
                has_button: true,
                button_label: Some(button_label),
                ..Default::default()
            },
            resizable: SideNavResizable { auto_save_id: Some("soguem.sidebar".to_owned()), default_width: 288.0, min_width: 240.0, max_width: 420.0 },
            if sessions_on {
                if !collapsed {
                    SessionSidebar { current: session_shown }
                }
            } else {
                for id in ["settings"] {
                    {row(id, panes, split)}
                }
                {group_rows(&groups, panes, split, None)}
            }
        }
    };

    let ratio = format!("{}%", num::to_string(clamp_ratio(current_panes.ratio, f64::INFINITY) * 100.0));
    let pane_ratio = vec![Attribute::new("--pane-ratio", ratio, Some("style"), false)];
    let sections: Vec<SectionID> = visited.read().iter().filter(|id| layout.read().shows(id)).cloned().collect();
    let focus = current_panes.focus;
    let share = |at: usize| {
        let first = clamp_ratio(current_panes.ratio, width());
        if at == 0 { first } else { 1.0 - first }
    };
    let shell = rsx! {
        AppShell { class: "app", side_nav,
            KnowledgePalette { open: searching() && can_search, on_close: move |()| searching.set(false), state: knowledge.read().clone() }
            InAppLinksProvider { open: links(),
                div {
                    class: "detail",
                    onmounted: detail.mount(),
                    "data-split": split.then_some(""),
                    ..pane_ratio,
                    if FIXTURES.with(|fixtures| fixtures.kit) {
                        div { class: "section", z_index: "5", background: "var(--color-app)", KitGallery {} }
                    }
                    for (id , at) in sections.into_iter().map(|id| { let at = shown.iter().position(|open| *open == id); (id, at) }) {
                        PaneSection {
                            key: "{id}",
                            id,
                            visible: at.is_some(),
                            focused: at.is_some_and(|at| !split || at == focus),
                            pane: at.filter(|_| split),
                            narrow: at.is_some_and(|at| split && width() * share(at) < NARROW_PANE_PX),
                            panes,
                        }
                    }
                    if split {
                        for (index , id) in current_panes.sections.iter().cloned().enumerate() {
                            PaneBar { key: "{id}", id, index, focused: index == focus, panes }
                        }
                        PaneDivider { detail, ratio: current_panes.ratio, on_ratio: move |ratio| panes.update(|previous| PaneLayout { ratio, ..previous.clone() }) }
                    }
                    if shell::bridge().is_none() {
                        MeetingOverlays {}
                    }
                    if status() == ConnectionStatus::Down {
                        Banner { role: Role::Yellow, {t!("Reconnecting to the core")} }
                    }
                }
            }
            TooltipHost {}
            ToastLayer {}
        }
    };
    if sessions_on {
        return rsx! { SessionsProvider { list_visible: !collapsed || session_shown, {shell} } };
    }
    shell
}

#[component]
fn PaneSection(id: SectionID, visible: bool, focused: bool, pane: Option<usize>, narrow: bool, panes: Panes) -> Element {
    let element = use_element();
    let takes = pane.is_some() && !focused;
    let options = ListenerOptions { capture: true, passive: None };
    let taken = id.clone();
    let take = use_callback(move |()| panes.focus(&taken));
    use_listener_when(takes, Target::Element(element), "pointerdown", options, move |_| take.call(()));
    use_listener_when(takes, Target::Element(element), "focus", options, move |_| take.call(()));
    rsx! {
        div {
            class: "section",
            onmounted: element.mount(),
            hidden: !visible,
            "inert": (!visible).then_some(""),
            "data-pane": pane.map(|at| at.to_string()),
            "data-pane-focus": pane.map(|_| focused.to_string()),
            "data-narrow": narrow.then_some(""),
            PaneFocusProvider { focused, {section_view(&id, visible)} }
        }
    }
}

#[component]
fn PaneBar(id: SectionID, index: usize, focused: bool, panes: Panes) -> Element {
    let Some(info) = section_info(&id) else { return VNode::empty() };
    let Icon = info.icon;
    rsx! {
        div {
            class: "pane-bar",
            "data-pane": index.to_string(),
            "data-focused": focused.to_string(),
            onpointerdown: move |_| panes.update(|previous| focus_pane(previous, index)),
            Icon { class: "pane-bar-icon", size: 16, "aria-hidden": "true" }
            span { class: "pane-bar-title", "{info.title}" }
            span { class: "pane-bar-actions",
                IconButton { size: Size::Xs, label: t!("Swap panes"), on_click: move |_| panes.update(swap_panes), ArrowLeftRight { size: 14 } }
                IconButton {
                    size: Size::Xs,
                    label: t!("Remove from split (⌘⌃W)"),
                    on_click: move |_| panes.update(|previous| close_pane(previous, index)),
                    X { size: 14 }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct DividerDrag {
    pointer: i32,
    ratio: f64,
}

#[component]
fn PaneDivider(detail: ElementRef, ratio: f64, on_ratio: EventHandler<f64>) -> Element {
    let handle = use_element();
    let mut drag = use_hook(|| CopyValue::new(None::<DividerDrag>));
    let width = move || detail.get().map_or(0.0, |detail| detail.rect().width);
    let commit = move |value: f64| on_ratio.call(clamp_ratio(value, width()));
    let shown = clamp_ratio(ratio, width());
    let pointer_of = |event: &PointerEvent| event.data().try_as_web_event();
    rsx! {
        div {
            class: "pane-divider",
            onmounted: handle.mount(),
            role: "separator",
            "aria-orientation": "vertical",
            tabindex: 0,
            "aria-label": t!("Pane divider. Drag or use the arrow keys to resize. Double-click to split evenly."),
            "aria-valuemin": num::to_string(PANE_RATIO.min * 100.0),
            "aria-valuemax": num::to_string(PANE_RATIO.max * 100.0),
            "aria-valuenow": num::to_string(num::round(shown * 100.0)),
            onpointerdown: move |event| {
                event.prevent_default();
                let (Some(pointer), Some(handle)) = (pointer_of(&event), handle.get()) else { return };
                let _ = handle.set_pointer_capture(pointer.pointer_id());
                drag.set(Some(DividerDrag { pointer: pointer.pointer_id(), ratio: shown }));
            },
            onpointermove: move |event| {
                let (Some(pointer), Some(detail)) = (pointer_of(&event), detail.get()) else { return };
                let rect = detail.rect();
                let held = *drag.peek();
                if held.map(|held| held.pointer) != Some(pointer.pointer_id()) || rect.width == 0.0 {
                    return;
                }
                let ratio = clamp_ratio((client_point(&pointer).0 - rect.left) / rect.width, rect.width);
                drag.set(Some(DividerDrag { pointer: pointer.pointer_id(), ratio }));
                detail.set_style("--pane-ratio", &format!("{}%", num::to_string(ratio * 100.0)));
            },
            onpointerup: move |event| {
                let held = *drag.peek();
                let Some(held) = held.filter(|held| pointer_of(&event).is_some_and(|pointer| pointer.pointer_id() == held.pointer)) else { return };
                drag.set(None);
                commit(held.ratio);
            },
            ondoubleclick: move |_| commit(PANE_RATIO.initial),
            onkeydown: move |event| {
                let total = width();
                if total == 0.0 {
                    return;
                }
                let step = if event.modifiers().shift() { PANE_KEY_STEP_PX.large } else { PANE_KEY_STEP_PX.small } / total;
                let next = match event.key() {
                    Key::ArrowLeft => shown - step,
                    Key::ArrowRight => shown + step,
                    Key::Home => 0.0,
                    Key::End => 1.0,
                    _ => return,
                };
                event.prevent_default();
                commit(next);
            },
        }
    }
}
