#[cfg(feature = "server")]
pub mod eval_database;
pub mod fake_knowledge;
pub mod flags;
pub mod gpu;
#[cfg(feature = "server")]
pub mod meetings;
pub mod metrics;
#[cfg(feature = "server")]
pub mod models;
#[cfg(feature = "server")]
pub mod run;
#[cfg(feature = "server")]
pub mod session_greps;
#[cfg(feature = "server")]
pub mod sessions;
#[cfg(feature = "server")]
pub mod table;

use std::path::PathBuf;

use crate::workspace::repo_folder;

pub const STEPS: &str = "run|sessions|session-greps|meetings";

pub fn results_folder() -> PathBuf {
    repo_folder().join("rust/crates/xtask/results/retrieval-eval")
}

#[cfg(feature = "server")]
pub async fn command(args: Vec<String>) -> jskit::Result<i32> {
    let mut args = args.into_iter();
    let step = args.next().unwrap_or_default();
    let rest: Vec<String> = args.collect();
    match step.as_str() {
        "run" => run::command(rest).await?,
        "sessions" => sessions::command(rest).await?,
        "session-greps" => session_greps::command(rest)?,
        "meetings" => meetings::command(rest).await?,
        fake_knowledge::STEP => return fake_knowledge::command(rest).await,
        _ => jskit::bail!("cargo xtask retrieval-eval {STEPS}"),
    }
    Ok(0)
}
