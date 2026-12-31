use dioxus::core::{DynamicNode, Template, TemplateNode, VNode};
use ui_base::prelude::*;

use crate::ui::hooks::emit;

const ALONE: Template = Template { roots: &[TemplateNode::Dynamic { id: 0 }], node_paths: &[&[0]], attr_paths: &[] };

struct Crumb {
    source: usize,
    node: Element,
}

fn collect_crumbs(node: &VNode, crumbs: &mut Vec<Crumb>) {
    for root in node.template.roots {
        let TemplateNode::Dynamic { id } = root else { panic!("Breadcrumbs takes components such as BreadcrumbItem, not plain elements or text") };
        match &node.dynamic_nodes[*id] {
            DynamicNode::Fragment(nodes) => nodes.iter().for_each(|node| collect_crumbs(node, crumbs)),
            DynamicNode::Placeholder(_) => {}
            alone => crumbs.push(Crumb {
                source: std::ptr::from_ref(root).addr(),
                node: Ok(VNode::new(node.key.clone(), ALONE, Box::new([alone.clone()]), Box::new([]))),
            }),
        }
    }
}

fn crumbs_of(children: &Element) -> Vec<Crumb> {
    let mut crumbs = Vec::new();
    if let Ok(node) = children {
        collect_crumbs(node, &mut crumbs);
    }
    crumbs
}

#[component]
pub fn Breadcrumbs(label: Option<String>, class: Option<String>, children: Element) -> Element {
    let crumbs = crumbs_of(&children);
    rsx! {
        nav { "aria-label": label.unwrap_or_else(|| t!("Breadcrumb")), class: classes!("min-w-0", class),
            ol { class: "m-0 flex min-w-0 list-none items-center gap-1 p-0 text-body",
                for (at, crumb) in crumbs.into_iter().enumerate() {
                    Fragment { key: "{at}:{crumb.source}",
                        if at > 0 {
                            li { "aria-hidden": "true", class: "flex-none text-ink-tertiary", "/" }
                        }
                        {crumb.node}
                    }
                }
            }
        }
    }
}

#[component]
pub fn BreadcrumbItem(
    on_click: Option<EventHandler<MouseEvent>>,
    #[props(default = false)] is_current: bool,
    class: Option<String>,
    children: Element,
) -> Element {
    rsx! {
        li { class: classes!("flex min-w-0 items-center", if is_current { "shrink" } else { "shrink-[2]" }, class),
            if is_current {
                span { "aria-current": "page", class: "truncate font-medium text-ink", {children} }
            } else if on_click.is_some() {
                button {
                    r#type: "button",
                    onclick: move |event| emit(on_click, event),
                    class: "min-w-0 max-w-full truncate rounded-md text-ink-secondary transition-colors duration-(--duration-hover) hover:text-ink motion-reduce:transition-none",
                    {children}
                }
            } else {
                span { class: "truncate text-ink-secondary", {children} }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 자취를_하나씩_떼어낸다() {
        let (no, names) = (false, ["둘", "셋"]);
        let crumbs = crumbs_of(&rsx! {
            BreadcrumbItem { "하나" }
            if no {
                BreadcrumbItem { "없음" }
            }
            for name in names {
                BreadcrumbItem { key: "{name}", "{name}" }
            }
        });
        assert_eq!(crumbs.len(), 3);
        assert!(crumbs_of(&rsx! {}).is_empty());
    }

    #[test]
    fn 누를_수_있는_자취로_바뀐_뒤에도_다시_그린다() {
        fn trail() -> Element {
            let turn = dioxus::core::generation();
            if turn == 0 {
                return rsx! {
                    Breadcrumbs { BreadcrumbItem { is_current: true, "묶음" } }
                };
            }
            rsx! {
                Breadcrumbs {
                    BreadcrumbItem { on_click: move |_| {}, "묶음 {turn}" }
                    BreadcrumbItem { is_current: true, "문서" }
                }
            }
        }
        let mut dom = VirtualDom::new(trail);
        dom.rebuild_in_place();
        for turn in 1..5 {
            dom.mark_dirty(ScopeId::APP);
            dom.render_immediate_to_vec();
            assert!(dioxus_ssr::render(&dom).contains(&format!("묶음 {turn}")), "{turn}");
        }
    }
}
