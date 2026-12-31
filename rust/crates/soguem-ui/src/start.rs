use ui_base::prelude::*;
use ui_base::{Core, CoreClient, DaemonEndpoint, NavOptions, UIHost, UIHostProvider, launch, nav_focus, navigate, use_locale_sync, use_theme_sync};
use view_meetings::{MeetingWidgetWindow, is_widget_window};
use web_sys::UrlSearchParams;

use crate::addons::addons;
use crate::app::App;
use crate::initial_hash::initial_hash;
use crate::window_idle::watch_window_idle;

async fn endpoint() -> Option<DaemonEndpoint> {
    if let Some(bridge) = shell::bridge() {
        return bridge.core_endpoint().await.ok().flatten();
    }
    let query = UrlSearchParams::new_with_str(&window().location().search().unwrap_or_default()).ok()?;
    let port = query.get("port")?.parse().ok().filter(|port| *port != 0)?;
    let token = query.get("token").filter(|token| !token.is_empty())?;
    Some(DaemonEndpoint { port, token })
}

#[component]
fn ThemeSync() -> Element {
    use_theme_sync();
    use_locale_sync();
    VNode::empty()
}

#[component]
fn Root(core: Core) -> Element {
    let show_meeting = use_callback(|id: String| navigate("meetings", Some(nav_focus([("meetingID", &id)])), NavOptions::default()));
    let widget = use_hook(is_widget_window);
    rsx! {
        UIHostProvider { host: UIHost { core, show_meeting },
            ThemeSync {}
            if widget {
                MeetingWidgetWindow {
                    set_visible: move |visible| {
                        if let Some(bridge) = shell::bridge() {
                            let _ = bridge.set_widget_visible(visible);
                        }
                    },
                    on_navigate: move |hash: String| {
                        if let Some(bridge) = shell::bridge() {
                            let _ = bridge.open_section(&hash);
                        }
                    },
                }
            } else {
                App {}
            }
        }
    }
}

pub fn start() {
    initial_hash();
    addons();
    let client = CoreClient::new();
    watch_window_idle();
    let connecting = client.clone();
    wasm_bindgen_futures::spawn_local(async move {
        if let Some(endpoint) = endpoint().await {
            connecting.connect(endpoint);
        }
    });
    if let Some(bridge) = shell::bridge() {
        let connecting = client.clone();
        let _ = bridge.on_core_up(move |endpoint| connecting.connect(endpoint));
    }
    let root = VirtualDom::new_with_props(Root, RootProps { core: Core::new(client) });
    launch(root);
}
