mod field;
mod live;
mod selector;
mod slider;
mod tabs;
mod text_input;
mod time_input;
mod toggle;
mod tokenizer;

use ui_base::prelude::*;
use web_sys::{FocusOptions, HtmlElement};

use super::layout::{Length, styled};

pub(crate) use live::use_checked;
pub use live::{LiveText, is_ime_key, use_live_text, use_undo_steps};

pub use field::*;
pub use selector::*;
pub use slider::*;
pub use tabs::*;
pub use text_input::*;
pub use time_input::*;
pub use toggle::*;
pub use tokenizer::*;

jskit::string_enum! {
    pub enum ControlSize { Sm = "sm", Md = "md", Lg = "lg" }
    pub enum ControlLayout { Hug = "hug", Fill = "fill" }
}

fn width_style(width: Option<&Length>) -> Vec<Attribute> {
    styled([("width", width.map(Length::css))], None)
}

fn described_by<const N: usize>(ids: [Option<String>; N]) -> Option<String> {
    let ids: Vec<String> = ids.into_iter().flatten().filter(|id| !id.is_empty()).collect();
    (!ids.is_empty()).then(|| ids.join(" "))
}

fn focus_quietly(node: &HtmlElement) {
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    let _ = node.focus_with_options(&options);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 설명_이름은_있는_것만_잇는다() {
        assert_eq!(described_by([None, None]), None);
        assert_eq!(described_by([Some(String::new()), Some("a".to_owned())]).as_deref(), Some("a"));
        assert_eq!(described_by([Some("b c".to_owned()), None, Some("a".to_owned())]).as_deref(), Some("b c a"));
    }
}
