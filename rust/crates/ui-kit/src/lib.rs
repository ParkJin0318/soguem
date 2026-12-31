// A signal is called through `Deref`, so `|| signal()` has no shorter form that reads as well.
#![allow(clippy::redundant_closure)]

pub mod appear;
pub mod chart;
pub mod combo;
pub mod form;
pub mod frame_contract;
pub mod gallery;
pub mod genui;
pub mod html_frame;
pub mod kit;
pub mod list_detail;
pub mod markdown;
pub mod markdown_html;
pub mod reading;
pub mod ui;
pub mod virtual_list;

pub use ui_base::{icons, theme};

pub use appear::*;
pub use combo::*;
pub use form::*;
pub use frame_contract::*;
pub use html_frame::*;
pub use kit::*;
pub use list_detail::*;
pub use markdown::*;
pub use markdown_html::*;
pub use reading::*;
pub use ui_base::cn::cn;
pub use ui_base::time_text::*;
pub use ui_base::use_now::*;
pub use ui_base::use_resize::*;
pub use virtual_list::*;
