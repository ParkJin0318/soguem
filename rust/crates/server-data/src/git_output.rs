use jskit::text;

use crate::process_runner::{ProcessRunOptions, ProcessRunning, succeeded};

const TIMEOUT: f64 = 60.0;

pub async fn git_output(runner: &dyn ProcessRunning, directory: &str, args: &[&str], timeout: Option<f64>) -> Option<String> {
    let args = [&["-C", directory], args].concat();
    let options = ProcessRunOptions { timeout: Some(timeout.unwrap_or(TIMEOUT)), ..Default::default() };
    let result = runner.run("git", &args, options).await.ok()?;
    succeeded(&result).then_some(result.stdout)
}

pub async fn git_text(runner: &dyn ProcessRunning, directory: &str, args: &[&str], timeout: Option<f64>) -> Option<String> {
    Some(text::trim(&git_output(runner, directory, args, timeout).await?).to_owned())
}
