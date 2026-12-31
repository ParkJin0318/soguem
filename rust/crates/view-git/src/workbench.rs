use ui_base::prelude::*;
use ui_kit::ui::{EntryAnimationPreset, ResizableDirection, ResizableOptions, ResizeHandle, use_entry_animation, use_resizable};

const DEFAULT_WIDTH: f64 = 320.0;
const MIN_WIDTH: f64 = 260.0;
const MAX_WIDTH: f64 = 520.0;

#[component]
pub fn Workbench(editor: Element, inspector: Element, label: String) -> Element {
    let region = use_resizable(ResizableOptions {
        default_size: DEFAULT_WIDTH,
        min_size: MIN_WIDTH,
        max_size: MAX_WIDTH,
        auto_save_id: Some("soguem.git.inspector".to_owned()),
        ..Default::default()
    });
    let entry = use_entry_animation(EntryAnimationPreset::FadeIn);
    rsx! {
        div { class: "git-workbench",
            div { class: "git-editor", {editor} }
            ResizeHandle {
                class: "git-inspector-handle",
                direction: ResizableDirection::Horizontal,
                has_divider: true,
                is_reversed: true,
                is_always_visible: false,
                resizable: region.props,
                label: t!("Resize {label}", label = label.clone()),
            }
            aside { class: classes!("git-inspector", entry), "aria-label": "{label}", style: "--git-inspector-width: {region.size}px", {inspector} }
        }
    }
}

#[component]
pub fn EntryPane(class: &'static str, children: Element) -> Element {
    let entry = use_entry_animation(EntryAnimationPreset::FadeIn);
    rsx! { div { class: classes!(class, entry), {children} } }
}
