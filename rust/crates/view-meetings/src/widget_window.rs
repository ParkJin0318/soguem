use shared_protocol::protocol::{MeetingsSessionValue, RecordingPhase};
use ui_base::prelude::*;
use ui_base::shell::{WIDGET_METRICS, WIDGET_ROUTE};
use ui_base::{ListenerOptions, Target, document_element, use_layout, use_listener_when, use_mount, use_topic, window};
use wasm_bindgen::JsCast;

use crate::overlays::MeetingOverlays;

fn widget_hash() -> String {
    format!("#/{WIDGET_ROUTE}")
}

pub fn is_widget_window() -> bool {
    window().location().hash().is_ok_and(|hash| hash.starts_with(&widget_hash()))
}

#[component]
pub fn MeetingWidgetWindow(set_visible: EventHandler<bool>, on_navigate: Option<EventHandler<String>>) -> Element {
    let session = use_topic::<MeetingsSessionValue>("meetings.session");
    let visible = session.read().as_ref().is_some_and(|session| session.phase != RecordingPhase::Idle || session.prompt.is_some());

    use_mount(|| {
        let root = document_element();
        let _ = root.class_list().add_1("widget-window");
        if let Ok(root) = root.dyn_into::<web_sys::HtmlElement>() {
            let _ = root.style().set_property("--widget-inset", &format!("{}px", WIDGET_METRICS.inset));
        }
    });

    use_layout((set_visible, visible), move || set_visible.call(visible));

    use_listener_when(on_navigate.is_some(), Target::Window, "hashchange", ListenerOptions::default(), move |_| {
        if is_widget_window() {
            return;
        }
        if let Some(on_navigate) = on_navigate {
            on_navigate.call(window().location().hash().unwrap_or_default());
            let _ = window().location().set_hash(&widget_hash());
        }
    });

    rsx! { MeetingOverlays {} }
}
