use ui_base::prelude::*;

use crate::ui::hooks::{EntryAnimationPreset, use_entry_animation};
use crate::ui::layout::joined;

const STAGGER_STEP_MS: i64 = 40;
const STAGGER_STEPS: i64 = 3;

#[component]
pub fn Appear(
    #[props(default = EntryAnimationPreset::SlideUp)] preset: EntryAnimationPreset,
    index: Option<i64>,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let entry = use_entry_animation(preset);
    let delay = index.filter(|index| entry.is_some() && *index > 0).map(|index| index.min(STAGGER_STEPS) * STAGGER_STEP_MS);
    let stagger = delay.map(|delay| format!("animation-delay:{delay}ms;animation-fill-mode:backwards"));
    rsx! {
        div {
            class: Some(classes!(class, entry)).filter(|class| !class.is_empty()),
            style: joined(style.as_deref(), stagger.as_deref()),
            ..attributes,
            {children}
        }
    }
}
