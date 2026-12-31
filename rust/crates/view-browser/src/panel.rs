use std::collections::HashMap;

use serde::Serialize;
use shared_protocol::{
    BROWSER_STATUS_TOPIC, BROWSER_VIEWPORTS, BrowserAllowDomainArgs, BrowserHistoryAction, BrowserHistoryArgs, BrowserNavigateArgs, BrowserPickedElement,
    BrowserReadiness, BrowserSessionValue, BrowserStatusValue, BrowserTabCloseArgs, BrowserTabNewArgs, BrowserTabSelectArgs, BrowserTabView,
    BrowserViewportArgs, BrowserViewportID, ComposerInjection, IDArgs, Intent, NoArgs, SessionPreviewStartArgs, SessionPreviewStopArgs, browser_open_topic,
    browser_session_topic, browser_viewport_label, intents,
};
use shared_session::{PreviewServerState, PreviewServerStatus, PreviewState, preview_topic};
use ui_base::prelude::*;
use ui_kit::icons::{ArrowLeft, ArrowRight, ChevronDown, Crosshair, ExternalLink, Globe, Play, Plus, RotateCw, ShieldCheck, Smartphone, Square, X};
use ui_kit::ui::{Banner, BannerContainer, BannerStatus, EmptyState, StatusDot, StatusDotVariant, Toolbar, ToolbarSize, use_fresh};
use ui_kit::{Button, ButtonVariant, IconButton, Menu, MenuAlign, MenuItem, MenuTrigger, Size, TextField};
use ui_session::{PanelBadgeProps, PanelWatchProps, SessionPanelProps, SessionPanelSpec, close_session_panel, composer_state};
use url::{Position, Url};

use crate::screen::{BrowserScreen, page_scale};

const PANEL_ID: &str = "browser";
const BLANK: &str = "about:blank";

static VIEWPORT_CHOICES: GlobalSignal<HashMap<String, BrowserViewportID>> = Signal::global(HashMap::new);

fn tab_title(tab: &BrowserTabView) -> String {
    if !tab.title.is_empty() {
        return tab.title.clone();
    }
    if tab.url == BLANK || tab.url.is_empty() {
        return t!("New tab");
    }
    let host = Url::parse(&tab.url).ok().map(|url| url[Position::BeforeHost..Position::AfterPort].to_owned());
    host.filter(|host| !host.is_empty()).unwrap_or_else(|| tab.url.clone())
}

fn picked_draft(picked: &BrowserPickedElement) -> String {
    let selector = picked.selector.replace('"', "&quot;");
    format!("<launch-selected-element url=\"{}\" selector=\"{selector}\">\n{}\n</launch-selected-element>", picked.url, picked.html)
}

fn is_live(server: &PreviewServerState) -> bool {
    matches!(server.status, PreviewServerStatus::Running | PreviewServerStatus::Starting)
}

#[derive(Clone, Copy)]
struct Asking {
    intents: Intents,
    error: Signal<Option<String>>,
}

impl Asking {
    fn ask(self, name: &'static str, args: impl Serialize) {
        let answer = self.intents.call::<Value>(name, args);
        spawn(async move {
            if let Err(failure) = answer.await {
                self.fail(&failure);
            }
        });
    }

    fn fail(self, failure: &jskit::Error) {
        let mut error = self.error;
        if let Ok(mut error) = error.try_write() {
            *error = Some(error_message(failure));
        }
    }
}

#[allow(non_snake_case)]
pub fn BrowserPanel(props: SessionPanelProps) -> Element {
    let SessionPanelProps { session_id, active, .. } = props;
    let intents = use_intent();
    let status = use_topic::<BrowserStatusValue>(BROWSER_STATUS_TOPIC)();
    let published = use_topic::<BrowserSessionValue>(browser_session_topic(&session_id))();
    let preview = use_topic::<PreviewState>(preview_topic(&session_id))();
    let viewport = VIEWPORT_CHOICES.read().get(&session_id).copied().unwrap_or(BrowserViewportID::Fit);
    let mut error = use_signal(|| None::<String>);
    let mut picking = use_signal(|| false);
    let scope = if published.is_some() { session_id.clone() } else { String::new() };
    let session = published.unwrap_or(BrowserSessionValue { trusted: true, ..BrowserSessionValue::default() });
    let active_index = session.tabs.iter().position(|tab| tab.active).or_else(|| session.tabs.len().checked_sub(1));
    let active_tab = active_index.map(|index| session.tabs[index].clone());
    let active_url = active_tab.as_ref().map(|tab| tab.url.clone());
    let fresh_tabs = use_fresh(&session.tabs.iter().map(|tab| tab.id.clone()).collect::<Vec<_>>(), &scope);
    let mut address = use_signal(|| active_url.clone().unwrap_or_default());
    let mut editing = use_signal(|| false);
    let asking = Asking { intents, error };

    use_layout(active, move || {
        if active {
            drop(intents.call::<Value>(intents::BrowserRefresh::NAME, NoArgs));
        }
    });
    use_layout((active_url.clone(), editing()), {
        let url = active_url.clone().filter(|url| url != BLANK).unwrap_or_default();
        move || {
            if !*editing.peek() {
                address.set(url);
            }
        }
    });
    let preset = BROWSER_VIEWPORTS.iter().find(|each| each.id == viewport);
    let fixed = preset.and_then(|preset| preset.width.zip(preset.height));
    use_layout((fixed, active_tab.as_ref().map(|tab| tab.id.clone()), session_id.clone()), {
        let id = session_id.clone();
        let has_tab = active_tab.is_some();
        move || {
            if let Some((width, height)) = fixed.filter(|_| has_tab) {
                asking.ask(intents::BrowserViewport::NAME, BrowserViewportArgs { id, width, height, scale: jskit::Num(page_scale()) });
            }
        }
    });

    let navigate = use_callback({
        let id = session_id.clone();
        move |()| {
            editing.set(false);
            let url = address.peek().clone();
            if jskit::text::trim(&url).is_empty() {
                return;
            }
            error.set(None);
            asking.ask(intents::BrowserNavigate::NAME, BrowserNavigateArgs { id: id.clone(), url });
        }
    });
    let history = use_callback({
        let id = session_id.clone();
        move |action: BrowserHistoryAction| asking.ask(intents::BrowserHistory::NAME, BrowserHistoryArgs { id: id.clone(), action })
    });
    let new_tab = use_callback({
        let id = session_id.clone();
        move |url: Option<String>| asking.ask(intents::BrowserTabNew::NAME, BrowserTabNewArgs { id: id.clone(), url })
    });
    let pick = use_callback({
        let id = session_id.clone();
        move |()| {
            picking.set(true);
            error.set(None);
            let id = id.clone();
            let answer = intents.call::<Option<BrowserPickedElement>>(intents::BrowserPick::NAME, IDArgs { id: id.clone() });
            ScopeHandle::root().run(|| {
                spawn(async move {
                    match answer.await {
                        Ok(Some(picked)) => {
                            composer_state(&id).inject(ComposerInjection { draft: picked_draft(&picked), prepend: Some(true), ..ComposerInjection::default() })
                        }
                        Ok(None) => {}
                        Err(failure) => asking.fail(&failure),
                    }
                    if let Ok(mut picking) = picking.try_write() {
                        *picking = false;
                    }
                })
            });
        }
    });
    let start_server = use_callback({
        let id = session_id.clone();
        move |name: String| asking.ask(intents::SessionPreviewStart::NAME, SessionPreviewStartArgs { id: id.clone(), name: Some(name) })
    });
    let stop_server = use_callback({
        let id = session_id.clone();
        move |name: String| asking.ask(intents::SessionPreviewStop::NAME, SessionPreviewStopArgs { id: id.clone(), name: Some(name) })
    });
    let check_again = move |_| asking.ask(intents::BrowserRefresh::NAME, NoArgs);

    let configurations = preview.as_ref().map(|preview| preview.configurations.clone()).unwrap_or_default();
    let servers = preview.map(|preview| preview.servers).unwrap_or_default();
    let running: Vec<PreviewServerState> = servers.iter().filter(|server| is_live(server)).cloned().collect();
    let mut server_items: Vec<MenuItem> = configurations
        .iter()
        .map(|name| {
            let live = servers.iter().find(|server| server.name == *name).is_some_and(is_live);
            let label = rsx! {
                if live {
                    Square { size: 12 }
                    {t!("Stop {name}", name = name)}
                } else {
                    Play { size: 12 }
                    {t!("Start {name}", name = name)}
                }
            };
            let name = name.clone();
            MenuItem::new(label, move || if live { stop_server.call(name.clone()) } else { start_server.call(name.clone()) })
        })
        .collect();
    server_items.extend(running.iter().filter_map(|server| {
        let url = server.url.clone()?;
        let label = t!("Open {name} · {url}", name = &server.name, url = &url);
        Some(MenuItem::new(label, move || new_tab.call(Some(url.clone()))).section(t!("Running servers")))
    }));
    let server_live = running.iter().any(|server| server.status == PreviewServerStatus::Running);
    let server_name = running.first().map(|server| server.name.clone()).unwrap_or_else(|| t!("Server"));
    let (server_look, server_state) = match (server_live, running.is_empty()) {
        (true, _) => (StatusDotVariant::Success, t!("Running")),
        (false, false) => (StatusDotVariant::Warning, t!("Starting")),
        (false, true) => (StatusDotVariant::Neutral, t!("Stopped")),
    };
    let server_starting = !server_live && !running.is_empty();
    let has_servers = !server_items.is_empty();
    let server_trigger = use_callback(move |MenuTrigger { open, .. }: MenuTrigger| {
        rsx! {
            Button { variant: ButtonVariant::Ghost, size: Size::Sm, class: "bw-server", title: t!("Dev server"), on_click: move |_| open.call(()),
                StatusDot { variant: server_look, is_pulsing: server_starting, label: server_state.clone() }
                span { class: "bw-server-name", "{server_name}" }
                ChevronDown { size: 12 }
            }
        }
    });

    let viewport_items: Vec<MenuItem> = BROWSER_VIEWPORTS
        .iter()
        .map(|each| {
            let (id, session_id) = (each.id, session_id.clone());
            let choose = move || {
                VIEWPORT_CHOICES.write().insert(session_id.clone(), id);
            };
            MenuItem::new(browser_viewport_label(id), choose).checked(id == viewport)
        })
        .collect();
    let viewport_trigger = use_callback(move |MenuTrigger { open, .. }: MenuTrigger| {
        rsx! {
            IconButton { label: t!("Screen size: {viewport}", viewport = browser_viewport_label(viewport)), aria_pressed: fixed.is_some(), on_click: move |_| open.call(()),
                Smartphone { size: 16 }
            }
        }
    });

    let no_tab = active_tab.is_none();
    let trust = session.host.clone().filter(|_| !no_tab).map(|host| {
        let trusted = session.trusted;
        let label = if trusted {
            t!("{host}: the session uses it without asking. Click to revoke", host = &host)
        } else {
            t!("Always allow {host}: the session opens and clicks this site without asking", host = &host)
        };
        let allow = move |_| asking.ask(intents::BrowserAllowDomain::NAME, BrowserAllowDomainArgs { host: host.clone(), allow: !trusted });
        rsx! {
            IconButton { label, aria_pressed: trusted, on_click: allow,
                ShieldCheck { size: 16 }
            }
        }
    });
    let outside = active_url.clone().filter(|url| url != BLANK);
    let close = {
        let id = session_id.clone();
        move |_| close_session_panel(&id, PANEL_ID)
    };

    let head = rsx! {
        Toolbar {
            class: "bw-head",
            label: t!("Browser"),
            size: ToolbarSize::Sm,
            gap: 1,
            start_content: rsx! {
                if has_servers {
                    Menu { items: server_items, trigger: server_trigger }
                }
            },
            end_content: rsx! {
                {trust}
                IconButton {
                    label: t!("Pick element: attaches the element you click to the input box. Press Esc to stop"),
                    aria_pressed: picking(),
                    disabled: picking() || no_tab,
                    on_click: move |_| pick.call(()),
                    Crosshair { size: 16 }
                }
                Menu { align: MenuAlign::Right, items: viewport_items, trigger: viewport_trigger }
                IconButton {
                    label: t!("Open in default browser"),
                    disabled: outside.is_none(),
                    on_click: move |_| outside.iter().for_each(|url| open_external(url)),
                    ExternalLink { size: 16 }
                }
                IconButton { label: t!("Close"), on_click: close,
                    X { size: 16 }
                }
            },
            form {
                class: "bw-address",
                onsubmit: move |event| {
                    event.prevent_default();
                    navigate.call(());
                },
                TextField {
                    size: Size::Sm,
                    aria_label: t!("Address"),
                    value: address(),
                    spell_check: false,
                    placeholder: t!("Enter an address or localhost:5173"),
                    pending: session.starting,
                    on_change: move |value| {
                        editing.set(true);
                        address.set(value);
                    },
                    on_blur: move |_| editing.set(false),
                    on_key_down: move |event: KeyboardEvent| {
                        if event.key() == Key::Escape {
                            editing.set(false);
                            if let Some(field) = event.native().and_then(|event| event.target_html()) {
                                let _ = field.blur();
                            }
                        }
                    },
                }
            }
        }
    };

    let tab_rows = session.tabs.iter().enumerate().map(|(index, tab)| {
        let is_active = Some(index) == active_index;
        let args = BrowserTabSelectArgs { id: session_id.clone(), tab: tab.id.clone() };
        let select = move |_| {
            if !is_active {
                asking.ask(intents::BrowserTabSelect::NAME, args.clone());
            }
        };
        let args = BrowserTabCloseArgs { id: session_id.clone(), tab: tab.id.clone() };
        let close = move |_| asking.ask(intents::BrowserTabClose::NAME, args.clone());
        rsx! {
            div {
                key: "{tab.id}",
                class: classes!["bw-tab", "ui-flash" => fresh_tabs.contains(&tab.id)],
                "data-active": is_active.then_some(""),
                button { r#type: "button", role: "tab", "aria-selected": "{is_active}", class: "bw-tab-button", title: "{tab.url}", onclick: select,
                    Globe { size: 12 }
                    span { class: "bw-tab-title", {tab_title(tab)} }
                }
                IconButton { label: t!("Close tab"), size: Size::Sm, on_click: close,
                    X { size: 12 }
                }
            }
        }
    });

    let startable = configurations.first().filter(|_| running.is_empty()).cloned();
    let unready = status.as_ref().filter(|status| status.state == BrowserReadiness::Missing);
    let failed = status.as_ref().filter(|status| status.state == BrowserReadiness::Failed);
    let body = if let Some(status) = unready {
        let title = status.title.clone().unwrap_or_else(|| t!("The browser isn't ready"));
        rsx! {
            div { class: "bw-center",
                EmptyState {
                    is_compact: true,
                    title: rsx! { "{title}" },
                    description: status.detail.clone().map(|detail| rsx! { "{detail}" }),
                    actions: rsx! {
                        Button { size: Size::Sm, on_click: check_again,
                            RotateCw { size: 14 }
                            {t!("Check again")}
                        }
                    },
                }
            }
        }
    } else if let Some(tab) = &active_tab {
        rsx! {
            if active {
                BrowserScreen { session_id: session_id.clone(), tab: tab.id.clone(), fixed }
            }
        }
    } else {
        let title = if session.starting { t!("Starting the browser") } else { t!("No open tabs") };
        let description = match failed {
            Some(status) => status.detail.clone().unwrap_or_else(|| t!("Couldn't start the browser.")),
            None => t!("Enter an address or start a dev server. When the session uses the browser, its tabs appear here."),
        };
        rsx! {
            div { class: "bw-center",
                EmptyState {
                    is_compact: true,
                    title: rsx! { "{title}" },
                    description: rsx! { "{description}" },
                    actions: rsx! {
                        div { class: "bw-quick",
                            if let Some(startable) = startable {
                                Button {
                                    size: Size::Sm,
                                    variant: ButtonVariant::Primary,
                                    on_click: {
                                        let name = startable.clone();
                                        move |_| start_server.call(name.clone())
                                    },
                                    Play { size: 14 }
                                    {t!("Start {startable}", startable = startable)}
                                }
                            }
                            Button { size: Size::Sm, on_click: move |_| new_tab.call(None),
                                Plus { size: 14 }
                                {t!("New tab")}
                            }
                        }
                    },
                }
            }
        }
    };

    rsx! {
        div { class: "bw-panel",
            {head}
            div { class: "bw-tabs",
                span { class: "bw-nav",
                    IconButton { label: t!("Back"), size: Size::Sm, disabled: no_tab, on_click: move |_| history.call(BrowserHistoryAction::Back),
                        ArrowLeft { size: 14 }
                    }
                    IconButton { label: t!("Forward"), size: Size::Sm, disabled: no_tab, on_click: move |_| history.call(BrowserHistoryAction::Forward),
                        ArrowRight { size: 14 }
                    }
                    IconButton { label: tc!("browser", "Reload"), size: Size::Sm, disabled: no_tab, on_click: move |_| history.call(BrowserHistoryAction::Reload),
                        RotateCw { size: 13 }
                    }
                }
                div { class: "bw-tab-list", role: "tablist", "aria-label": t!("Tabs"), {tab_rows} }
                IconButton { label: t!("New tab"), size: Size::Sm, on_click: move |_| new_tab.call(None),
                    Plus { size: 14 }
                }
            }
            if let Some(message) = error().or_else(|| session.error.clone()) {
                Banner {
                    class: "bw-banner",
                    container: BannerContainer::Section,
                    status: BannerStatus::Error,
                    role: "alert",
                    title: rsx! { span { class: "selectable", "{message}" } },
                    is_dismissable: true,
                    dismiss_label: t!("Close"),
                    on_dismiss: move |()| error.set(None),
                }
            }
            for server in servers.iter().filter(|server| server.status == PreviewServerStatus::Failed) {
                Banner {
                    key: "{server.name}",
                    class: "bw-banner",
                    container: BannerContainer::Section,
                    status: BannerStatus::Warning,
                    title: {
                        let problem = server.error.clone().unwrap_or_else(|| t!("The server didn't start."));
                        rsx! { "{server.name}: {problem}" }
                    },
                }
            }
            if picking() {
                Banner {
                    class: "bw-banner",
                    container: BannerContainer::Section,
                    status: BannerStatus::Info,
                    title: rsx! { {t!("Click the element to pick. Press Esc to stop.")} },
                }
            }
            div { class: "bw-body", {body} }
        }
    }
}

#[allow(non_snake_case)]
pub fn BrowserBadge(props: PanelBadgeProps) -> Element {
    let session = use_topic::<BrowserSessionValue>(browser_session_topic(&props.session_id));
    let open = session.read().as_ref().is_some_and(|session| !session.tabs.is_empty());
    rsx! {
        if open {
            StatusDot { variant: StatusDotVariant::Success, label: t!("Tabs open") }
        }
    }
}

#[allow(non_snake_case)]
pub fn BrowserWatch(props: PanelWatchProps) -> Element {
    let open = props.open;
    use_core_event::<Value>(browser_open_topic(&props.session_id), move |_| open.call(()));
    VNode::empty()
}

pub fn browser_panels() -> Vec<SessionPanelSpec> {
    vec![SessionPanelSpec { badge: Some(BrowserBadge), watch: Some(BrowserWatch), ..SessionPanelSpec::new(PANEL_ID, t!("Browser"), Globe, BrowserPanel) }]
}

#[cfg(test)]
mod tests {
    use shared_base::locales::{UI_CATALOGS, load_catalogs};
    use shared_base::{Locale, scoped_locale};

    use super::*;

    #[test]
    fn 탭의_이름은_원본과_같다() {
        load_catalogs(&[Locale::Ko], UI_CATALOGS).unwrap();
        let path = format!("{}/tests/golden/panel.json", env!("CARGO_MANIFEST_DIR"));
        let golden: HashMap<Locale, Vec<HashMap<String, String>>> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for (locale, cases) in golden {
            let _scope = scoped_locale(locale);
            for case in cases {
                let tab = BrowserTabView { id: "T".to_owned(), title: case["title"].clone(), url: case["url"].clone(), active: true };
                assert_eq!(tab_title(&tab), case["shown"], "{case:?}");
            }
        }
    }

    #[test]
    fn 고른_요소를_입력칸에_붙일_글로_만든다() {
        let picked = BrowserPickedElement {
            url: "http://localhost/".into(),
            selector: "[id=\"save\"]".into(),
            html: "<button id=\"save\">저장</button>".into(),
            text: "저장".into(),
        };
        assert_eq!(
            picked_draft(&picked),
            "<launch-selected-element url=\"http://localhost/\" selector=\"[id=&quot;save&quot;]\">\n<button id=\"save\">저장</button>\n</launch-selected-element>"
        );
    }
}
