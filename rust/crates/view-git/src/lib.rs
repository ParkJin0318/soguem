pub mod changes;
pub mod cleanup;
pub mod clone;
pub mod co_authors;
mod desk;
pub mod dev_fixture;
pub mod diff;
pub mod dropdown;
pub mod fixture_route;
pub mod history;
pub mod image_diff;
mod index;
pub mod parts;
pub mod rewrite;
#[cfg(test)]
mod samples;
pub mod status_bar;
pub mod toolbar;
pub mod workbench;

pub use desk::Report;
pub use fixture_route::git_fixture_requested;
pub use index::GitView;
