use ui_base::icons::{CircleAlert, CircleCheck, Info, TriangleAlert, X};
use ui_base::prelude::*;

use super::SurfaceElevation;
use super::icon::glyph;
use crate::ui::button::{ButtonSize, IconButton};
use crate::ui::hooks::emit;
use crate::ui::layout::{attribute, rendered, tagged};

jskit::string_enum! {
    pub enum BannerStatus { Info = "info", Warning = "warning", Error = "error", Success = "success" }
    pub enum BannerContainer { Card = "card", Section = "section" }
}

struct BannerLook {
    icon: LucideIcon,
    face: &'static str,
    wash: &'static str,
    ink: &'static str,
}

fn banner_look(status: BannerStatus) -> BannerLook {
    match status {
        BannerStatus::Info => BannerLook {
            icon: Info,
            face: "bg-info-muted",
            wash: "[background-image:linear-gradient(var(--color-info-muted),var(--color-info-muted))]",
            ink: "text-info",
        },
        BannerStatus::Warning => BannerLook {
            icon: TriangleAlert,
            face: "bg-warning-muted",
            wash: "[background-image:linear-gradient(var(--color-warning-muted),var(--color-warning-muted))]",
            ink: "text-warning",
        },
        BannerStatus::Error => BannerLook {
            icon: CircleAlert,
            face: "bg-danger-muted",
            wash: "[background-image:linear-gradient(var(--color-danger-muted),var(--color-danger-muted))]",
            ink: "text-danger",
        },
        BannerStatus::Success => BannerLook {
            icon: CircleCheck,
            face: "bg-success-muted",
            wash: "[background-image:linear-gradient(var(--color-success-muted),var(--color-success-muted))]",
            ink: "text-success",
        },
    }
}

#[component]
pub fn Banner(
    #[props(default = BannerStatus::Info)] status: BannerStatus,
    title: Option<Element>,
    description: Option<Element>,
    icon: Option<Element>,
    end_content: Option<Element>,
    #[props(default = BannerContainer::Card)] container: BannerContainer,
    #[props(default = SurfaceElevation::None)] elevation: SurfaceElevation,
    #[props(default = false)] is_dismissable: bool,
    dismiss_label: Option<String>,
    on_dismiss: Option<EventHandler<()>>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let mut dismissed = use_signal(|| false);
    if dismissed() {
        return VNode::empty();
    }
    let look = banner_look(status);
    let floating = elevation != SurfaceElevation::None;
    let title = rendered(title);
    let description = rendered(description);
    let title_class = if description.is_some() { "font-medium" } else { "" };
    let dismiss = move |_: MouseEvent| {
        dismissed.set(true);
        emit(on_dismiss, ());
    };
    rsx! {
        div {
            "data-status": status.as_str(),
            class: classes!(
                "ui-banner flex min-w-0 items-start gap-2.5 px-3 py-2.5 text-body text-ink",
                if container == BannerContainer::Section { "rounded-none" } else { "rounded-xl" },
                floating.then_some("bg-menu shadow-menu"),
                if floating { look.wash } else { look.face },
                class,
            ),
            ..attributes,
            span { "aria-hidden": "true", class: classes!("flex h-lh flex-none items-center", look.ink),
                {icon.unwrap_or_else(|| glyph(look.icon, 16.0, String::new(), Vec::new()))}
            }
            div { class: "flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1.5",
                div { class: "min-w-0 flex-[1_1_12rem] wrap-break-word",
                    if let Some(title) = title {
                        div { class: title_class, {title} }
                    }
                    if let Some(description) = description {
                        div { class: "text-ink-secondary", {description} }
                    }
                }
                if let Some(end_content) = rendered(end_content) {
                    div { class: "flex flex-none flex-wrap items-center gap-1", {end_content} }
                }
            }
            if is_dismissable {
                IconButton {
                    label: dismiss_label.unwrap_or_else(|| t!("Close")),
                    icon: rsx! { X { size: 16 } },
                    size: ButtonSize::Xs,
                    class: "-my-0.5 -me-1 flex-none",
                    on_click: dismiss,
                }
            }
        }
    }
}

fn heading_tag(level: u8) -> &'static str {
    match level {
        1 => "h1",
        2 => "h2",
        3 => "h3",
        4 => "h4",
        5 => "h5",
        _ => "h6",
    }
}

#[component]
pub fn EmptyState(
    title: Element,
    description: Option<Element>,
    icon: Option<Element>,
    actions: Option<Element>,
    #[props(default = 3)] heading_level: u8,
    #[props(default = false)] is_compact: bool,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let _ = icon;
    let heading = vec![attribute("class", "m-0 text-body font-medium text-ink text-balance break-keep".to_owned())];
    rsx! {
        div {
            class: classes!(
                "ui-empty flex flex-col items-center justify-center text-center",
                if is_compact { "gap-2 p-4" } else { "gap-3 px-6 py-8" },
                class,
            ),
            ..attributes,
            div { class: "flex max-w-[360px] flex-col items-center gap-1",
                {tagged(heading_tag(heading_level), heading, title)}
                if let Some(description) = rendered(description) {
                    p { class: classes!("m-0 text-ink-secondary text-pretty break-keep", if is_compact { "text-meta" } else { "text-body" }), {description} }
                }
            }
            if let Some(actions) = rendered(actions) {
                div { class: classes!("flex items-center justify-center gap-2", if is_compact { "flex-col" } else { "flex-wrap" }), {actions} }
            }
        }
    }
}
