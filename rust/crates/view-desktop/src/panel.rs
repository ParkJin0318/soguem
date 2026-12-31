use serde::Serialize;
use shared_base::from_iso;
use shared_protocol::{
    DESKTOP_STATUS_TOPIC, DesktopActivityView, DesktopAppChoice, DesktopAppView, DesktopAttachArgs, DesktopCursorArgs, DesktopDetachArgs, DesktopReadiness,
    DesktopSessionValue, DesktopStatusValue, IDArgs, Intent, NoArgs, desktop_open_topic, desktop_session_topic, empty_desktop_session, intents,
};
use ui_base::prelude::*;
use ui_kit::icons::{ChevronDown, MousePointer2, RotateCw, X};
use ui_kit::ui::{
    Banner, BannerContainer, BannerStatus, EmptyState, RiseScope, StatusDot, StatusDotVariant, Text, TextColor, TextType, Toolbar, ToolbarSide, ToolbarSize,
    use_fresh,
};
use ui_kit::{Button, ButtonVariant, IconButton, Menu, MenuItem, MenuTrigger, Size};
use ui_session::{PanelBadgeProps, PanelRow, PanelWatchProps, SessionPanelProps, SessionPanelSpec, close_session_panel};

const PANEL_ID: &str = "desktop";

#[component]
fn AppPicker(variant: ButtonVariant, disabled: bool, items: Vec<MenuItem>, on_open: EventHandler<()>) -> Element {
    let trigger = use_callback(move |MenuTrigger { open, .. }: MenuTrigger| {
        rsx! {
            Button {
                variant,
                size: Size::Sm,
                title: t!("Choose apps for this session to control"),
                disabled,
                on_click: move |_| {
                    on_open.call(());
                    open.call(());
                },
                {t!("Attach app")}
                ChevronDown { size: 12 }
            }
        }
    });
    rsx! {
        Menu { items, trigger }
    }
}

fn waiting(label: String) -> Vec<MenuItem> {
    vec![MenuItem::new(label, || {}).disabled(true)]
}

#[allow(non_snake_case)]
pub fn DesktopPanel(props: SessionPanelProps) -> Element {
    let SessionPanelProps { session_id, active, .. } = props;
    let intents = use_intent();
    let status = use_topic::<DesktopStatusValue>(DESKTOP_STATUS_TOPIC)();
    let published = use_topic::<DesktopSessionValue>(desktop_session_topic(&session_id))();
    let mut choices = use_signal(|| None::<Vec<DesktopAppChoice>>);
    let mut error = use_signal(|| None::<String>);
    let ready = status.as_ref().is_some_and(|status| status.state == DesktopReadiness::Ready);
    let scope = if published.is_some() { session_id.clone() } else { String::new() };
    let session = published.unwrap_or_else(empty_desktop_session);
    let fresh = use_fresh(&session.activity.iter().map(|entry| entry.id.clone()).collect::<Vec<_>>(), &scope);

    let load_choices = use_callback({
        let id = session_id.clone();
        move |()| {
            let answer = intents.call::<Vec<DesktopAppChoice>>(intents::DesktopApps::NAME, IDArgs { id: id.clone() });
            spawn(async move { choices.set(Some(answer.await.unwrap_or_default())) });
        }
    });
    use_layout(active, move || {
        if active {
            drop(intents.call::<Value>(intents::DesktopRefresh::NAME, NoArgs));
        }
    });
    use_layout((active, ready, session_id.clone()), move || {
        if active && ready {
            load_choices.call(());
        }
    });

    let set_attached = use_callback({
        let id = session_id.clone();
        move |(app, attached): (String, bool)| {
            error.set(None);
            let id = id.clone();
            let done = if attached {
                intents.call::<Value>(intents::DesktopAttach::NAME, DesktopAttachArgs { id, app })
            } else {
                intents.call::<Value>(intents::DesktopDetach::NAME, DesktopDetachArgs { id, app })
            };
            spawn(async move {
                match done.await {
                    Ok(_) => load_choices.call(()),
                    Err(failure) => error.set(Some(error_message(&failure))),
                }
            });
        }
    });
    let items = match choices() {
        None => waiting(t!("Loading apps.")),
        Some(choices) if choices.is_empty() => waiting(t!("No apps have open windows.")),
        Some(choices) => choices
            .into_iter()
            .map(|DesktopAppChoice { name, attached }| {
                let app = name.clone();
                MenuItem::new(name, move || set_attached.call((app.clone(), !attached))).checked(attached)
            })
            .collect(),
    };

    fn ask(intents: Intents, mut error: Signal<Option<String>>, name: &'static str, args: impl Serialize) {
        let answer = intents.call::<Value>(name, args);
        spawn(async move {
            if let Err(failure) = answer.await {
                error.set(Some(error_message(&failure)));
            }
        });
    }
    let toggle_cursor = {
        let args = DesktopCursorArgs { id: session_id.clone(), on: !session.cursor };
        move |_| ask(intents, error, intents::DesktopCursor::NAME, args.clone())
    };
    let close = {
        let id = session_id.clone();
        move |_| close_session_panel(&id, PANEL_ID)
    };

    let body = if let Some(status) = status.filter(|_| !ready) {
        let title = status.title.unwrap_or_else(|| t!("Desktop control isn't available"));
        rsx! {
            div { class: "dk-center",
                EmptyState {
                    is_compact: true,
                    title: rsx! { "{title}" },
                    description: status.detail.map(|detail| rsx! { "{detail}" }),
                    actions: rsx! {
                        Button { size: Size::Sm, on_click: move |_| ask(intents, error, intents::DesktopRefresh::NAME, NoArgs),
                            RotateCw { size: 14 }
                            {t!("Check again")}
                        }
                    },
                }
            }
        }
    } else if session.apps.is_empty() && session.activity.is_empty() {
        rsx! {
            div { class: "dk-center",
                EmptyState {
                    is_compact: true,
                    title: rsx! { {t!("No apps attached")} },
                    description: rsx! { {t!("Once you attach an app, the session reads and operates its screen. It doesn't take your focus or cursor.")} },
                    actions: rsx! {
                        AppPicker { variant: ButtonVariant::Default, disabled: !ready, items: items.clone(), on_open: load_choices }
                    },
                }
            }
        }
    } else {
        rsx! {
            div { class: "scroll dk-body",
                RiseScope {
                    section { class: "dk-section", "aria-label": t!("Attached apps"),
                        Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Tertiary, class: "dk-section-head", {t!("Attached apps")} }
                        if session.apps.is_empty() {
                            Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "dk-note", {t!("No apps attached.")} }
                        }
                        for app in session.apps.iter().cloned() {
                            AppRow {
                                key: "{app.key}",
                                on_detach: {
                                    let key = app.key.clone();
                                    move |()| set_attached.call((key.clone(), false))
                                },
                                app,
                            }
                        }
                    }
                    if !session.activity.is_empty() {
                        section { class: "dk-section", "aria-label": t!("Recent actions"),
                            Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Tertiary, class: "dk-section-head", {t!("Recent actions")} }
                            for entry in session.activity.iter().cloned() {
                                ActivityRow { key: "{entry.id}", fresh: fresh.contains(&entry.id), entry }
                            }
                        }
                    }
                }
            }
        }
    };

    rsx! {
        div { class: "dk-panel",
            Toolbar {
                class: "dk-head",
                label: t!("Desktop control"),
                size: ToolbarSize::Sm,
                dividers: vec![ToolbarSide::Bottom],
                start_content: rsx! {
                    AppPicker { variant: ButtonVariant::Ghost, disabled: !ready, items, on_open: load_choices }
                },
                end_content: rsx! {
                    IconButton {
                        label: if session.cursor { t!("Hide the cursor where the session acts") } else { t!("Show a cursor where the session acts") },
                        aria_pressed: session.cursor,
                        disabled: !ready,
                        on_click: toggle_cursor,
                        MousePointer2 { size: 16 }
                    }
                    IconButton { label: t!("Close"), on_click: close,
                        X { size: 16 }
                    }
                },
            }
            if let Some(message) = error() {
                Banner {
                    class: "dk-banner",
                    container: BannerContainer::Section,
                    status: BannerStatus::Error,
                    role: "alert",
                    title: rsx! { span { class: "selectable", "{message}" } },
                    is_dismissable: true,
                    dismiss_label: t!("Close"),
                    on_dismiss: move |()| error.set(None),
                }
            }
            {body}
        }
    }
}

#[component]
fn AppRow(app: DesktopAppView, on_detach: EventHandler<()>) -> Element {
    let (variant, state) = if app.running { (StatusDotVariant::Success, t!("Running")) } else { (StatusDotVariant::Neutral, t!("Not running")) };
    rsx! {
        PanelRow {
            label_lines: 1,
            title: app.name.clone(),
            start_content: rsx! { StatusDot { variant, label: state } },
            label: rsx! {
                "{app.name}"
                if let Some(detail) = &app.detail {
                    span { class: "dk-app-detail", "{detail}" }
                }
            },
            description: rsx! { "{app.policy}" },
            end_content: rsx! {
                Button { variant: ButtonVariant::Ghost, size: Size::Xs, title: t!("Detach from the session. The app keeps running."), on_click: move |_| on_detach.call(()), {t!("Detach")} }
            },
        }
    }
}

fn local_hour_minute(iso: &str) -> Option<String> {
    let at = jskit::time::here(from_iso(iso)?);
    Some(hour_minute(at.hour(), at.minute()))
}

#[component]
fn ActivityRow(entry: DesktopActivityView, fresh: bool) -> Element {
    let detail = (entry.app.is_some() || entry.detail.is_some()).then(|| {
        rsx! {
            span { class: "selectable",
                {entry.app.clone()}
                if entry.app.is_some() && entry.detail.is_some() {
                    " · "
                }
                if let Some(detail) = &entry.detail {
                    span { class: "dk-failure", "{detail}" }
                }
            }
        }
    });
    rsx! {
        PanelRow {
            label_lines: 1,
            description_lines: 2,
            title: entry.detail.clone().unwrap_or_else(|| entry.label.clone()),
            class: fresh.then(|| "ui-flash".to_owned()),
            label: rsx! { "{entry.label}" },
            description: detail,
            end_content: rsx! {
                time { class: "dk-time", datetime: "{entry.at}", {local_hour_minute(&entry.at)} }
            },
        }
    }
}

#[allow(non_snake_case)]
pub fn DesktopBadge(props: PanelBadgeProps) -> Element {
    let session = use_topic::<DesktopSessionValue>(desktop_session_topic(&props.session_id));
    let attached = session.read().as_ref().is_some_and(|session| !session.apps.is_empty());
    rsx! {
        if attached {
            StatusDot { variant: StatusDotVariant::Success, label: t!("App attached") }
        }
    }
}

#[allow(non_snake_case)]
pub fn DesktopWatch(props: PanelWatchProps) -> Element {
    let open = props.open;
    use_core_event::<Value>(desktop_open_topic(&props.session_id), move |_| open.call(()));
    VNode::empty()
}

pub fn desktop_panels() -> Vec<SessionPanelSpec> {
    vec![SessionPanelSpec {
        badge: Some(DesktopBadge),
        watch: Some(DesktopWatch),
        ..SessionPanelSpec::new(PANEL_ID, t!("Desktop control"), MousePointer2, DesktopPanel)
    }]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 조작_시각은_이_기기의_시와_분이다() {
        let at = jskit::time::from_local(2026, 11, 23, 9, 5, 40).unwrap();
        assert_eq!(local_hour_minute(&shared_base::to_iso(at)).as_deref(), Some("09:05"));
        assert_eq!(local_hour_minute("어제"), None);
    }
}
