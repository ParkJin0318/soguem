use ui_base::prelude::*;

use crate::ui::layout::rendered;
use crate::ui::{
    self, AlertActionVariant, AlertDialog, DialogHeader, DialogPosition, HStack, Layout, LayoutContent, LayoutFooter, Length, MainAlign, SpacingStep, VStack,
};

const DIALOG_WIDTH: f64 = 520.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DialogWidth {
    Px(f64),
    Content,
}

impl From<i32> for DialogWidth {
    fn from(width: i32) -> Self {
        DialogWidth::Px(f64::from(width))
    }
}

impl From<i64> for DialogWidth {
    fn from(width: i64) -> Self {
        DialogWidth::Px(width as f64)
    }
}

impl From<f64> for DialogWidth {
    fn from(width: f64) -> Self {
        DialogWidth::Px(width)
    }
}

impl From<DialogWidth> for Length {
    fn from(width: DialogWidth) -> Self {
        match width {
            DialogWidth::Px(width) => Length::Px(width),
            DialogWidth::Content => Length::Css("fit-content".to_owned()),
        }
    }
}

jskit::string_enum! {
    pub enum DialogPlacement { Center = "center", Top = "top" }
}

#[component]
pub fn Dialog(
    open: bool,
    on_close: EventHandler<()>,
    title: Option<String>,
    #[props(default = DialogWidth::Px(DIALOG_WIDTH), into)] width: DialogWidth,
    actions: Option<Element>,
    #[props(default = true)] closable: bool,
    #[props(default = DialogPlacement::Center)] placement: DialogPlacement,
    class: Option<String>,
    label: Option<String>,
    children: Element,
) -> Element {
    let bare = title.is_none() && actions.is_none();
    let top = placement == DialogPlacement::Top;
    let close = use_callback(move |open: bool| {
        if !open {
            on_close.call(());
        }
    });
    let body = if bare {
        children
    } else {
        let header = title.map(|title| {
            rsx! { DialogHeader { title: rsx! { "{title}" }, on_open_change: closable.then_some(close) } }
        });
        let footer = actions.map(|actions| {
            rsx! { LayoutFooter { HStack { gap: SpacingStep::S2, h_align: MainAlign::End, class: "dialog-actions", {actions} } } }
        });
        rsx! {
            Layout {
                header,
                content: rsx! { LayoutContent { VStack { gap: SpacingStep::S3, class: "dialog-body", {children} } } },
                footer: rendered(footer),
            }
        }
    };
    rsx! {
        ui::Dialog {
            is_open: open,
            on_open_change: close,
            class: classes!("dialog", class),
            width: Length::from(width),
            max_height: "calc(100dvh - 48px)",
            position: top.then(|| DialogPosition { top: Some("max(48px, 16vh)".into()), ..DialogPosition::default() }),
            "data-placement": top.then_some("top"),
            aria_label: label,
            padding: bare.then_some(SpacingStep::S6),
            "data-bare": bare.then_some("true"),
            {body}
        }
    }
}

#[component]
pub fn ConfirmDialog(
    open: bool,
    #[props(into)] title: String,
    message: Option<Element>,
    #[props(into)] confirm_label: String,
    #[props(default)] danger: bool,
    on_confirm: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    rsx! {
        AlertDialog {
            class: "dialog",
            is_open: open,
            on_open_change: move |open: bool| {
                if !open {
                    on_close.call(());
                }
            },
            title,
            description: message,
            cancel_label: t!("Cancel"),
            action_label: confirm_label,
            action_variant: if danger { AlertActionVariant::Destructive } else { AlertActionVariant::Primary },
            on_action: move |()| {
                on_close.call(());
                on_confirm.call(());
            },
        }
    }
}
