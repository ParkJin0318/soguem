use ui_base::icons::{PanelLeft, PanelLeftOpen};
use ui_base::prelude::*;

use super::icons::{Glyph, Icon};
use crate::hooks::{Route, route_href};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leading {
    Nothing,
    Sessions,
    ShowSidebar,
}

pub fn leading_of(wide: bool, hidden: bool) -> Leading {
    match (wide, hidden) {
        (false, _) => Leading::Sessions,
        (true, true) => Leading::ShowSidebar,
        (true, false) => Leading::Nothing,
    }
}

#[derive(Clone, Copy)]
pub struct ShellLeading {
    pub leading: Memo<Leading>,
    pub show_sidebar: EventHandler<()>,
}

#[component]
pub fn PageHeader(title: Option<Element>, sub: Option<Element>, trailing: Option<Element>, #[props(default)] bare: bool) -> Element {
    let shell = use_hook(try_consume_context::<ShellLeading>);
    let leading = match shell.map(|shell| (shell, (shell.leading)())) {
        Some((_, Leading::Sessions)) => Some(rsx! {
            a { class: "icon-btn page-lead", href: route_href(&Route::List), "aria-label": tc!("pwa", "Sessions"), Icon { icon: Glyph(PanelLeft) } }
        }),
        Some((shell, Leading::ShowSidebar)) => Some(rsx! {
            button { r#type: "button", class: "icon-btn page-lead", onclick: move |_| shell.show_sidebar.call(()), "aria-label": t!("Show sidebar"),
                Icon { icon: Glyph(PanelLeftOpen) }
            }
        }),
        _ => None,
    };
    if bare {
        return match leading {
            None => rsx! { div { class: "page-head-space", "aria-hidden": "true" } },
            leading => rsx! { header { class: "page-head bare chrome", {leading} } },
        };
    }
    rsx! {
        header { class: "page-head chrome",
            {leading}
            div { class: "page-heading",
                h1 { class: "page-title", {title} }
                if let Some(sub) = sub {
                    div { class: "page-sub", {sub} }
                }
            }
            if let Some(trailing) = trailing {
                div { class: "page-tools", {trailing} }
            }
        }
    }
}
