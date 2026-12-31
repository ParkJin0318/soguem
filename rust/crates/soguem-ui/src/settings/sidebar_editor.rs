use std::sync::LazyLock;

use indexmap::IndexMap;
use shared_base::{
    MODULE_CATALOG, ModuleID, SESSION_SECTION, SIDEBAR_TITLE_MAX, SidebarGroup, default_sidebar, move_group, move_section, new_id, remove_group,
};
use ui_base::prelude::*;
use ui_kit::icons::{GripVertical, Plus, Trash2};
use ui_kit::ui::{Item, ItemDensity, Text, TextColor, TextType};
use ui_kit::{Button, IconButton, Size, TextField};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragKind {
    Section,
    Group,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Dragging {
    kind: DragKind,
    id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DropTarget {
    Section { group_id: String, before: Option<String> },
    Group { before: Option<String> },
}

static SECTION_MODULE: LazyLock<IndexMap<String, ModuleID>> =
    LazyLock::new(|| MODULE_CATALOG.iter().flat_map(|spec| spec.sections.iter().map(|section| (section.id.clone(), spec.id.clone()))).collect());

fn before_at(elements: &[HtmlElement], y: f64, key: &str) -> Option<String> {
    let element = elements.iter().find(|element| {
        let rect = element.rect();
        y < rect.top + rect.height / 2.0
    })?;
    element.get_attribute(key)
}

fn shown(group: &SidebarGroup, modules: &[ModuleID]) -> Vec<String> {
    let is_shown = |id: &&String| *id != SESSION_SECTION && is_section_id(id) && SECTION_MODULE.get(*id).is_some_and(|module| modules.contains(module));
    group.sections.iter().filter(is_shown).cloned().collect()
}

pub fn step_section(value: &[SidebarGroup], modules: &[ModuleID], group_id: &str, id: &str, up: bool) -> Option<Vec<SidebarGroup>> {
    let group_at = value.iter().position(|group| group.id == group_id)?;
    let visible = shown(&value[group_at], modules);
    let at = visible.iter().position(|each| each == id)?;
    if up && at > 0 {
        return Some(move_section(value, id, group_id, Some(&visible[at - 1])));
    }
    if !up && at + 1 < visible.len() {
        return Some(move_section(value, id, group_id, visible.get(at + 2).map(String::as_str)));
    }
    let neighbor = value.get(if up { group_at.checked_sub(1)? } else { group_at + 1 })?;
    let before = neighbor.sections.first().filter(|_| !up);
    Some(move_section(value, id, &neighbor.id, before.map(String::as_str)))
}

pub fn step_group(value: &[SidebarGroup], group_id: &str, up: bool) -> Option<Vec<SidebarGroup>> {
    let at = value.iter().position(|group| group.id == group_id)?;
    let before = if up {
        Some(value[at.checked_sub(1)?].id.as_str())
    } else {
        value.get(at + 1)?;
        value.get(at + 2).map(|group| group.id.as_str())
    };
    Some(move_group(value, group_id, before))
}

fn arrow(event: &KeyboardEvent) -> Option<bool> {
    let up = match event.key() {
        Key::ArrowUp => true,
        Key::ArrowDown => false,
        _ => return None,
    };
    event.prevent_default();
    Some(up)
}

fn hold(event: &DragEvent, id: &str, image: Option<HtmlElement>) {
    let Some(transfer) = event.native().and_then(|event| event.dyn_into::<web_sys::DragEvent>().ok()).and_then(|event| event.data_transfer()) else { return };
    transfer.set_effect_allowed("move");
    let _ = transfer.set_data("text/plain", id);
    if let Some(image) = image {
        transfer.set_drag_image(&image, 12, 12);
    }
}

#[component]
pub fn SidebarEditor(value: Vec<SidebarGroup>, modules: Vec<ModuleID>, on_change: EventHandler<Vec<SidebarGroup>>) -> Element {
    let mut dragging = use_signal(|| None::<Dragging>);
    let mut target = use_signal(|| None::<DropTarget>);
    let mut refocus = use_signal(|| None::<String>);
    let list = use_element();
    use_layout(refocus(), move || {
        let Some(id) = refocus.peek().clone() else { return };
        let grips = list.element().map(|list| list.query_all_html("[data-grip]")).unwrap_or_default();
        if let Some(grip) = grips.iter().find(|grip| grip.get_attribute("data-grip").as_ref() == Some(&id)) {
            let _ = grip.focus();
        }
        refocus.set(None);
    });

    let mut end_drag = move || {
        dragging.set(None);
        target.set(None);
    };
    let mut aim = move |next: DropTarget| {
        if target.peek().as_ref() != Some(&next) {
            target.set(Some(next));
        }
    };
    let held = move |kind: DragKind| dragging.peek().as_ref().filter(|dragging| dragging.kind == kind).map(|dragging| dragging.id.clone());
    let over_list = move |event: DragEvent| {
        let Some(id) = held(DragKind::Group) else { return };
        event.prevent_default();
        let mut groups = list.element().map(|list| list.query_all_html("[data-group]")).unwrap_or_default();
        groups.retain(|element| element.get_attribute("data-group").as_ref() != Some(&id));
        aim(DropTarget::Group { before: before_at(&groups, event.point().1, "data-group") });
    };
    let over_group = move |event: &DragEvent, group_id: String| {
        let Some(id) = held(DragKind::Section) else { return };
        event.prevent_default();
        let mut rows = event
            .native_target()
            .and_then(|element| element.closest_html("[data-group]"))
            .map(|group| group.query_all_html("[data-section]"))
            .unwrap_or_default();
        rows.retain(|row| row.get_attribute("data-section").as_ref() != Some(&id));
        aim(DropTarget::Section { group_id, before: before_at(&rows, event.point().1, "data-section") });
    };
    let saved = value.clone();
    let drop = move |event: DragEvent| {
        let (Some(held), Some(aimed)) = (dragging.peek().clone(), target.peek().clone()) else { return };
        let next = match (held.kind, aimed) {
            (DragKind::Section, DropTarget::Section { group_id, before }) => move_section(&saved, &held.id, &group_id, before.as_deref()),
            (DragKind::Group, DropTarget::Group { before }) => move_group(&saved, &held.id, before.as_deref()),
            _ => return,
        };
        event.prevent_default();
        on_change.call(next);
        end_drag();
    };

    let dragged = dragging().map(|dragging| dragging.id);
    let (section_drop, group_drop) = match target() {
        Some(DropTarget::Section { group_id, before }) => (Some((group_id, before)), None),
        Some(DropTarget::Group { before }) => (None, Some(before)),
        None => (None, None),
    };
    let groups: Vec<(SidebarGroup, Vec<SectionInfo>)> =
        value.iter().map(|group| (group.clone(), shown(group, &modules).iter().filter_map(|id| section_info(id)).collect())).collect();
    let alone = value.len() < 2;
    rsx! {
        div { class: "sidebar-edit",
            div {
                onmounted: list.mount(),
                class: "sidebar-edit-list",
                "data-drop": (group_drop == Some(None)).then_some("end"),
                ondragover: over_list,
                ondrop: drop,
                for (group, visible) in groups {
                    div {
                        key: "{group.id}",
                        class: "sidebar-edit-group",
                        "data-group": "{group.id}",
                        "data-dragging": (dragged.as_ref() == Some(&group.id)).to_string(),
                        "data-drop": (group_drop == Some(Some(group.id.clone()))).then_some("before"),
                        ondragover: {
                            let mut over_group = over_group;
                            let id = group.id.clone();
                            move |event: DragEvent| over_group(&event, id.clone())
                        },
                        div { class: "sidebar-edit-head",
                            span {
                                class: "sidebar-edit-grip",
                                role: "button",
                                tabindex: 0,
                                draggable: true,
                                "data-grip": "{group.id}",
                                "aria-label": if group.title.is_empty() {
                                    t!("Move untitled group. Drag, or use the Up and Down arrow keys")
                                } else {
                                    t!("Move {title} group. Drag, or use the Up and Down arrow keys", title = group.title.clone())
                                },
                                ondragstart: {
                                    let id = group.id.clone();
                                    move |event: DragEvent| {
                                        hold(&event, &id, event.native_target().and_then(|element| element.closest_html("[data-group]")));
                                        dragging.set(Some(Dragging { kind: DragKind::Group, id: id.clone() }));
                                    }
                                },
                                ondragend: move |_| end_drag(),
                                onkeydown: {
                                    let (value, id) = (value.clone(), group.id.clone());
                                    move |event: KeyboardEvent| {
                                        if let Some(next) = arrow(&event).and_then(|up| step_group(&value, &id, up)) {
                                            on_change.call(next);
                                            refocus.set(Some(id.clone()));
                                        }
                                    }
                                },
                                GripVertical { size: 16.0 }
                            }
                            TextField {
                                size: Size::Sm,
                                aria_label: t!("Group name"),
                                placeholder: t!("Untitled"),
                                max_length: SIDEBAR_TITLE_MAX as i64,
                                value: group.title.clone(),
                                on_change: {
                                    let (value, id) = (value.clone(), group.id.clone());
                                    move |title: String| {
                                        let mut next = value.clone();
                                        for each in next.iter_mut().filter(|each| each.id == id) {
                                            each.title = title.clone();
                                        }
                                        on_change.call(next);
                                    }
                                },
                            }
                            IconButton {
                                label: if alone { t!("There must be at least one group") } else { t!("Delete group. Its tabs move to a neighboring group") },
                                disabled: alone,
                                on_click: {
                                    let (value, id) = (value.clone(), group.id.clone());
                                    move |_| on_change.call(remove_group(&value, &id))
                                },
                                Trash2 { size: 16.0 }
                            }
                        }
                        div {
                            class: "sidebar-edit-rows",
                            "data-drop": section_drop.as_ref().is_some_and(|(id, before)| *id == group.id && before.is_none()).then_some("end"),
                            if visible.is_empty() {
                                Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "sidebar-edit-empty",
                                    {t!("Groups without tabs don't appear in the sidebar. Drag tabs here.")}
                                }
                            }
                            for section in visible {
                                Item {
                                    key: "{section.id}",
                                    r#as: "div",
                                    density: ItemDensity::Compact,
                                    class: "sidebar-edit-row",
                                    draggable: "true",
                                    "data-section": section.id.clone(),
                                    "data-dragging": (dragged.as_ref() == Some(&section.id)).to_string(),
                                    "data-drop": section_drop
                                        .as_ref()
                                        .is_some_and(|(id, before)| *id == group.id && before.as_ref() == Some(&section.id))
                                        .then_some("before"),
                                    on_drag_start: {
                                        let id = section.id.clone();
                                        move |event: DragEvent| {
                                            hold(&event, &id, None);
                                            dragging.set(Some(Dragging { kind: DragKind::Section, id: id.clone() }));
                                        }
                                    },
                                    on_drag_end: move |_| end_drag(),
                                    start_content: rsx! {
                                        SectionLead {
                                            section: section.clone(),
                                            on_step: {
                                                let (value, modules, group_id, id) = (value.clone(), modules.clone(), group.id.clone(), section.id.clone());
                                                move |up: bool| {
                                                    if let Some(next) = step_section(&value, &modules, &group_id, &id, up) {
                                                        on_change.call(next);
                                                        refocus.set(Some(id.clone()));
                                                    }
                                                }
                                            },
                                        }
                                    },
                                    label: rsx! { "{section.title}" },
                                }
                            }
                        }
                    }
                }
            }
            div { class: "sidebar-edit-actions",
                Button {
                    on_click: {
                        let value = value.clone();
                        move |_| {
                            let id = format!("group-{}", &new_id().to_lowercase()[..8]);
                            let mut next = value.clone();
                            next.push(SidebarGroup { id, title: t!("New group"), sections: Vec::new() });
                            on_change.call(next);
                        }
                    },
                    Plus { size: 16.0 }
                    {t!("Add group")}
                }
                Button { disabled: value == default_sidebar(), on_click: move |_| on_change.call(default_sidebar()), {t!("Reset to default")} }
            }
        }
    }
}

#[component]
fn SectionLead(section: SectionInfo, on_step: EventHandler<bool>) -> Element {
    let Icon = section.icon;
    rsx! {
        span { class: "sidebar-edit-lead",
            span {
                class: "sidebar-edit-grip",
                role: "button",
                tabindex: 0,
                "data-grip": "{section.id}",
                "aria-label": t!("Move {title} tab. Drag, or use the Up and Down arrow keys", title = section.title.clone()),
                onkeydown: move |event: KeyboardEvent| {
                    if let Some(up) = arrow(&event) {
                        on_step.call(up);
                    }
                },
                GripVertical { size: 16.0 }
            }
            Icon { size: 16.0 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(id: &str, sections: &[&str]) -> SidebarGroup {
        SidebarGroup { id: id.to_owned(), title: String::new(), sections: sections.iter().map(|id| (*id).to_owned()).collect() }
    }

    fn sections(groups: Option<Vec<SidebarGroup>>) -> Vec<Vec<String>> {
        groups.unwrap().into_iter().map(|group| group.sections).collect()
    }

    #[test]
    fn 화살표는_보이는_탭_사이로_한_칸씩_옮기고_끝에서는_이웃_그룹으로_넘긴다() {
        let modules: Vec<ModuleID> = MODULE_CATALOG.iter().map(|spec| spec.id.clone()).filter(|id| id != "git").collect();
        let value = [group("a", &["calendar", "git", "wiki"]), group("b", &["session", "usage"])];
        assert_eq!(sections(step_section(&value, &modules, "a", "wiki", true)), [vec!["wiki", "calendar", "git"], vec!["session", "usage"]]);
        assert_eq!(sections(step_section(&value, &modules, "a", "calendar", false)), [vec!["git", "wiki", "calendar"], vec!["session", "usage"]]);
        assert_eq!(sections(step_section(&value, &modules, "a", "wiki", false)), [vec!["calendar", "git"], vec!["wiki", "session", "usage"]]);
        assert_eq!(sections(step_section(&value, &modules, "b", "usage", true)), [vec!["calendar", "git", "wiki", "usage"], vec!["session"]]);
        assert_eq!(step_section(&value, &modules, "a", "calendar", true), None);
    }

    #[test]
    fn 화살표는_그룹을_한_칸씩_옮기고_끝에서는_멈춘다() {
        let value = [group("a", &[]), group("b", &[]), group("c", &[])];
        let ids = |groups: Option<Vec<SidebarGroup>>| groups.map(|groups| groups.into_iter().map(|group| group.id).collect::<Vec<_>>().concat());
        assert_eq!(ids(step_group(&value, "b", true)).as_deref(), Some("bac"));
        assert_eq!(ids(step_group(&value, "a", false)).as_deref(), Some("bac"));
        assert_eq!(ids(step_group(&value, "b", false)).as_deref(), Some("acb"));
        assert_eq!(ids(step_group(&value, "a", true)), None);
        assert_eq!(ids(step_group(&value, "c", false)), None);
    }
}
