use zodlite::{Schema, object, shape, string};

use crate::wire::IntentSpec;

macro_rules! intents {
    ($($name:literal => $marker:ident($args:ty) -> $reply:ty = $schema:expr;)+) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub struct $marker;

            impl $crate::wire::Intent for $marker {
                const NAME: &'static str = $name;
                type Args = $args;
                type Result = $reply;

                fn schema() -> Option<zodlite::Schema> {
                    static SCHEMA: std::sync::LazyLock<Option<zodlite::Schema>> = std::sync::LazyLock::new(|| $schema.into());
                    SCHEMA.clone()
                }
            }
        )+

        pub(super) const SPECS: &[$crate::wire::IntentSpec] = &[$($crate::wire::IntentSpec::of::<$marker>()),+];
    };
}

fn none() -> Option<Schema> {
    None
}

fn by_id() -> Schema {
    object(shape! { "id": string() })
}

fn no_args() -> Schema {
    object(shape! {})
}

mod app;
mod browser;
mod desktop;
mod devices;
mod git;
mod knowledge;
mod meetings;
mod onboarding;
mod overview;
mod plugins;
mod remote;
mod sessions;
mod usage;
mod wiki;

pub use app::*;
pub use browser::*;
pub use desktop::*;
pub use devices::*;
pub use git::*;
pub use knowledge::*;
pub use meetings::*;
pub use onboarding::*;
pub use overview::*;
pub use plugins::*;
pub use remote::*;
pub use sessions::*;
pub use usage::*;
pub use wiki::*;

pub fn intent_specs() -> impl Iterator<Item = &'static IntentSpec> {
    [
        app::SPECS,
        browser::SPECS,
        desktop::SPECS,
        devices::SPECS,
        git::SPECS,
        knowledge::SPECS,
        meetings::SPECS,
        onboarding::SPECS,
        overview::SPECS,
        plugins::SPECS,
        remote::SPECS,
        sessions::SPECS,
        usage::SPECS,
        wiki::SPECS,
    ]
    .into_iter()
    .flatten()
}
