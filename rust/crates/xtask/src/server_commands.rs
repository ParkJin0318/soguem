use jskit::Result;

#[cfg(feature = "server")]
pub async fn command(name: &str, args: Vec<String>) -> Result<i32> {
    match name {
        "seed-dev-data" => crate::seed_dev_data::command(args),
        "check-dev-data" => crate::check_dev_data::command(args),
        "retrieval-eval" => crate::retrieval_eval::command(args).await,
        _ => Err(jskit::err!("서버 크레이트로 도는 명령이 아닙니다: {name}")),
    }
}

/// The server crates take minutes to build, so the other commands are built without them.
#[cfg(not(feature = "server"))]
pub async fn command(name: &str, args: Vec<String>) -> Result<i32> {
    use std::process::Stdio;

    if name == "retrieval-eval" && args.first().is_some_and(|step| step == crate::retrieval_eval::fake_knowledge::STEP) {
        return crate::retrieval_eval::fake_knowledge::command(args.into_iter().skip(1).collect()).await;
    }
    let mut cargo = crate::workspace::cargo();
    cargo.args(["run", "-q", "-p", "xtask", "--features", "server", "--", name]).args(args);
    let status = cargo.stdin(Stdio::inherit()).stdout(Stdio::inherit()).status().await?;
    Ok(status.code().unwrap_or(1))
}
