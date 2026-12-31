macro_rules! js {
    ($source:expr) => {
        js!($source, "")
    };
    ($source:expr, $flags:expr) => {{
        static REGEX: ::std::sync::LazyLock<::jskit::regex::Regex> = ::std::sync::LazyLock::new(|| ::jskit::regex::js($source, $flags));
        &*REGEX
    }};
}

pub mod branches;
pub mod cleanup;
pub mod clone;
pub mod diff;
pub mod file_diff;
pub mod git_runner;
pub mod github;
pub mod history;
pub mod log;
pub mod module;
pub mod presentation;
pub mod rebase;
pub mod repositories;
pub mod repository;
pub mod selection;
pub mod snapshot;
pub mod status;
pub mod trash;
pub mod worktrees;
pub mod wyhash;

pub use branches::*;
pub use cleanup::*;
pub use clone::*;
pub use diff::*;
pub use file_diff::*;
pub use git_runner::*;
pub use github::*;
pub use history::*;
pub use log::*;
pub use module::*;
pub use presentation::*;
pub use rebase::*;
pub use repositories::*;
pub use repository::*;
pub use selection::*;
pub use snapshot::*;
pub use status::*;
pub use trash::*;
pub use worktrees::*;
pub use wyhash::*;
