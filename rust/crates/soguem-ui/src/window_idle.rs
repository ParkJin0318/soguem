use ui_base::{document_element, shell};

pub fn watch_window_idle() {
    let watched = shell::bridge().and_then(|bridge| {
        bridge.on_window_front(|front| {
            let _ = document_element().toggle_attribute_with_force("data-window-idle", !front);
        })
    });
    if let Some(watched) = watched {
        watched.keep();
    }
}
