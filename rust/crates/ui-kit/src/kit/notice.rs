use ui_base::prelude::*;

use super::page::Role;
use crate::ui::{self, BannerStatus, ButtonSize, ButtonVariant, SurfaceElevation};

#[component]
pub fn Banner(role: Option<Role>, children: Element) -> Element {
    let status = match role {
        Some(Role::Red) => BannerStatus::Error,
        Some(Role::Yellow) => BannerStatus::Warning,
        _ => BannerStatus::Info,
    };
    rsx! {
        div { class: "banner", role: "status", ui::Banner { status, title: children, elevation: SurfaceElevation::Med } }
    }
}

#[component]
pub fn InlineError(#[props(into)] message: String, on_retry: Option<EventHandler<()>>, on_dismiss: Option<EventHandler<()>>) -> Element {
    let end_content = on_retry.map(|on_retry| {
        rsx! { ui::Button { label: t!("Try again"), size: ButtonSize::Sm, variant: ButtonVariant::Secondary, on_click: move |_| on_retry.call(()) } }
    });
    rsx! {
        ui::Banner {
            class: "inline-error",
            status: BannerStatus::Error,
            title: rsx! { span { class: "selectable", "{message}" } },
            end_content,
            is_dismissable: on_dismiss.is_some(),
            dismiss_label: t!("Close"),
            on_dismiss,
        }
    }
}
