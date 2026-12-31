use ui_base::prelude::*;
use ui_kit::ui::{Heading, Toolbar, ToolbarSize};

#[component]
pub fn SessionHead(
    title: Element,
    sub: Option<Element>,
    #[props(default)] facts: Vec<Element>,
    meta: Option<Element>,
    tools: Option<Element>,
    tools_label: Option<String>,
) -> Element {
    let has_sub = sub.is_some();
    let label = tools_label.unwrap_or_else(|| t!("Session actions"));
    rsx! {
        header { class: "ss-detail-head",
            div { class: "ss-detail-heading",
                {title}
                if has_sub || !facts.is_empty() {
                    div { class: "ss-detail-sub",
                        {sub}
                        for (index, fact) in facts.into_iter().enumerate() {
                            span { key: "{index}", class: "ss-detail-fact",
                                if index > 0 || has_sub {
                                    span { class: "ss-detail-dot", "aria-hidden": "true", "·" }
                                }
                                {fact}
                            }
                        }
                    }
                }
            }
            {meta}
            if let Some(tools) = tools {
                Toolbar { label, size: ToolbarSize::Sm, class: "ss-head-tools", end_content: tools }
            }
        }
    }
}

#[component]
pub fn HeadTitle(title: Option<String>, on_double_click: Option<EventHandler<MouseEvent>>, children: Element) -> Element {
    rsx! {
        div {
            class: "ss-detail-title",
            title,
            ondoubleclick: move |event| {
                if let Some(on_double_click) = on_double_click {
                    on_double_click.call(event);
                }
            },
            Heading { level: 3, max_lines: 1, {children} }
        }
    }
}

#[component]
pub fn HeadPath(children: Element) -> Element {
    rsx! {
        span { class: "caption truncate ss-truncate-head", bdi { {children} } }
    }
}
