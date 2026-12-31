use ui_base::prelude::*;

#[component]
pub fn GenuiSettingsForm() -> Element {
    rsx! {
        div { class: "form-note",
            {t!("Generated UI runs in an isolated frame. Typing into a field or opening a link needs your confirmation.")}
        }
    }
}
