pub mod app;
pub mod view;

use std::cell::RefCell;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::rc::Rc;

use agent_drivers::PermissionOptionKind;
use jskit::rt::{self, sleep};
use jskit::{Result, Value, bail, err, json, text, time, value};
use server_data::server_cli_path;
use server_data::sys::{basename, dirname, env, exists, join, mkdir_all, read_text, resolve};
use server_session::{LiveSession, SessionEngineOptions};
use shared_base::new_id;
use shared_session::{
    AgentKind, CONSULT_FULL_NAME, DELEGATE_FULL_NAME, PendingInteraction, SEND_MESSAGE_TOOL, SESSION_MCP_SERVER, STOP_WORKER_FULL_NAME,
    TerminalLaunchTargetKind, ToolCallState, ToolKind,
};
use tokio::signal::unix::{SignalKind, signal};

use crate::agent_arguments::{DelegateArguments, delegate_arguments};
use crate::agent_checks::{Ledger, cli_binary, compact, seconds_between, selected, temporary, until, write_executable};
use app::{App, EngineOptions};
use view::{calls, idle, notices, replies, result_turns, session_tools, tools_used, users, worker_of};

const HOME_ENV: &str = "SOGUEM_HOME";
const HOME_PREFIX: &str = "soguem-delegate-check-";
const DIRECTORY_MARK: &str = "/worktrees/";

fn send_message_name() -> String {
    format!("mcp__{SESSION_MCP_SERVER}__{SEND_MESSAGE_TOOL}")
}

fn tag() -> String {
    new_id()[..6].to_uppercase()
}

fn head(texts: &[String], limit: i64) -> Option<String> {
    texts.first().map(|first| text::slice(first, 0, limit).to_owned())
}

struct Check {
    arguments: DelegateArguments,
    home: String,
    options: EngineOptions,
    app: RefCell<Rc<App>>,
    report: Ledger,
    passed: RefCell<Vec<&'static str>>,
}

impl Check {
    fn app(&self) -> Rc<App> {
        self.app.borrow().clone()
    }

    fn pass(&self, stage: &'static str) {
        self.passed.borrow_mut().push(stage);
    }

    async fn until(&self, what: &str, seconds: i64, condition: impl Fn() -> bool) -> Result<()> {
        until(&format!("시간 초과 — {what}"), 300, seconds * 1000, || Ok(condition())).await
    }

    async fn submit(&self, session: &LiveSession, text: &str) -> Result<()> {
        self.app().call::<Value>("session.submit", value!({ "id": session.id, "images": [], "text": text })).await?;
        Ok(())
    }

    async fn delegated(&self) -> Result<(Rc<LiveSession>, Rc<LiveSession>)> {
        let app = self.app();
        let DelegateArguments { worker: worker_agent, .. } = self.arguments;
        let parent = app.open(&self.arguments.cwd).await?;
        self.until("맡기는 세션이 뜬다", 90, || idle(&parent)).await?;
        let mut models = value!({ "parent": parent.model().status.model });
        self.report.put("models", &models);
        self.report.put("parentTools", session_tools(&parent).await?);

        let first = format!("WORKER-OK-{}", tag());
        let prompt = [
            format!("Call the delegate tool ({DELEGATE_FULL_NAME}) exactly once with agent \"{worker_agent}\", title \"probe\" and this prompt: \"Reply with exactly: {first}\"."),
            "After the tool returns, end your turn with the single word WAITING and do nothing else.".to_owned(),
            "Whenever a message with a worker's result arrives later, reply with exactly: PARENT-GOT followed by a space and that result text, and do nothing else.".to_owned(),
        ];
        self.submit(&parent, &prompt.join(" ")).await?;
        self.until("delegate 호출이 일꾼의 id 를 돌려준다", 180, || worker_of(&parent, "probe").is_some()).await?;
        let worker = self.worker(&parent, "probe")?;
        let asked_by = worker.worker_of();
        if worker.agent() != worker_agent || asked_by.as_ref() != Some(&parent.id) {
            bail!("일꾼이 {} 로, 맡긴 세션 {} 로 떴습니다", worker.agent(), asked_by.as_deref().unwrap_or("undefined"));
        }
        self.until("결과가 맡긴 세션에 돌아온다", 240, || result_turns(&parent, "probe").iter().any(|text| text.contains(&first))).await?;
        let got = || replies(&parent).iter().any(|text| text.contains("PARENT-GOT") && text.contains(&first));
        self.until("맡긴 세션이 결과를 읽고 답한다", 240, || got() && idle(&parent)).await?;
        models["worker"] = value!(worker.model().status.model);
        self.report.put("models", compact(models));
        self.report.put("workerTools", session_tools(&worker).await?);
        self.report.put("workerFirstTurn", head(&users(&worker), 100));
        self.report.put("listWhileOpen", app.list());
        self.pass("1 맡기기");
        Ok((parent, worker))
    }

    fn worker(&self, parent: &LiveSession, title: &str) -> Result<Rc<LiveSession>> {
        self.app().engine.need(&worker_of(parent, title).unwrap_or_default())
    }

    async fn followed_up(&self, parent: &LiveSession, worker: &LiveSession) -> Result<()> {
        let second = format!("FOLLOWUP-{}", tag());
        let prompt = format!(
            "Call the send_message tool ({}) exactly once with session_id \"{}\" and message \"Reply with exactly: {second}\". After it returns, end your turn with the single word WAITING.",
            send_message_name(),
            worker.id
        );
        self.submit(parent, &prompt).await?;
        self.until("다시 건 말의 답이 돌아온다", 240, || result_turns(parent, "probe").iter().any(|text| text.contains(&second))).await?;
        self.until("맡긴 세션이 둘째 결과를 읽는다", 240, || replies(parent).iter().any(|text| text.contains(&second)) && idle(parent)).await?;
        self.pass("2 다시 말 걸기");
        Ok(())
    }

    async fn consulted(&self, parent: &LiveSession) -> Result<()> {
        let app = self.app();
        let sessions_before = app.engine.all_sessions().len();
        let third = format!("CONSULT-OK-{}", tag());
        let prompt = format!(
            "Call the consult tool ({CONSULT_FULL_NAME}) exactly once with agent \"{}\" and this prompt: \"Reply with exactly: {third}\". Then reply with exactly the text of the answer you got and nothing else.",
            self.arguments.worker
        );
        self.submit(parent, &prompt).await?;
        let answered = || calls(parent).iter().any(|call| succeeded(call, CONSULT_FULL_NAME) && call.result.as_deref().unwrap_or("").contains(&third));
        self.until("consult 호출이 답을 돌려준다", 240, answered).await?;
        self.until("맡기는 세션의 턴이 끝난다", 180, || idle(parent)).await?;
        if app.engine.all_sessions().len() != sessions_before {
            bail!("묻기가 세션을 띄웠습니다");
        }
        self.pass("3 묻기");
        Ok(())
    }

    async fn isolated(&self, parent: &LiveSession) -> Result<()> {
        let cwd = &self.arguments.cwd;
        if !exists(&join(&[cwd, ".git"])) {
            self.report.put("worktree", "건너뜀 — 작업 폴더가 git 저장소가 아니다");
            return Ok(());
        }
        let mark = format!("WT-{}", tag());
        let prompt = [
            format!(
                "Call the delegate tool ({DELEGATE_FULL_NAME}) exactly once with agent \"{}\", title \"wt-probe\", isolation \"worktree\" and this prompt:",
                self.arguments.worker
            ),
            format!(
                "\"Create a file named wt-probe.txt in your current working directory whose content is the single line {mark}. Then reply with exactly: WT-DONE\"."
            ),
            "After the tool returns, end your turn with the single word WAITING.".to_owned(),
        ];
        self.submit(parent, &prompt.join(" ")).await?;
        self.until("worktree 일꾼이 뜬다", 180, || worker_of(parent, "wt-probe").is_some()).await?;
        let isolated = self.worker(parent, "wt-probe")?;
        self.until("worktree 일꾼의 결과가 돌아온다", 300, || !result_turns(parent, "wt-probe").is_empty()).await?;
        self.until("맡긴 세션이 그 결과를 읽는다", 240, || idle(parent) && idle(&isolated)).await?;
        let target = &isolated.launch_target;
        let (directory, file) = (&target.directory, join(&[&target.directory, "wt-probe.txt"]));
        let leaked = exists(&join(&[cwd, "wt-probe.txt"]));
        let seen = compact(value!({
            "kind": target.kind,
            "apart": directory != cwd,
            "underWorktreesRoot": directory.contains(&join(&[&self.home, "worktrees"])) || directory.contains(DIRECTORY_MARK),
            "written": read_text(&file).is_ok_and(|content| content.contains(&mark)),
            "leaked": leaked,
            "result": head(&result_turns(parent, "wt-probe"), 80),
        }));
        self.report.put("worktree", &seen);
        if target.kind != TerminalLaunchTargetKind::Worktree || directory == cwd {
            bail!("worktree 일꾼이 {directory} ({}) 에서 돌았습니다", target.kind);
        }
        if !exists(&file) || leaked {
            bail!("worktree 일꾼의 파일이 제자리에 없습니다: {}", json::stringify(&seen));
        }
        self.pass("4 worktree 격리");
        Ok(())
    }

    async fn stopped(&self, parent: &Rc<LiveSession>) -> Result<()> {
        let app = self.app();
        let prompt = [
            format!(
                "Call the delegate tool ({DELEGATE_FULL_NAME}) exactly once with agent \"{}\", title \"slow-probe\" and this prompt:",
                self.arguments.worker
            ),
            "\"Run this shell command exactly once with your shell tool: sleep 100 . When it finishes reply with exactly: SLOW-DONE\".".to_owned(),
            "After the tool returns, end your turn with the single word WAITING.".to_owned(),
        ];
        self.submit(parent, &prompt.join(" ")).await?;
        self.until("느린 일꾼이 뜬다", 180, || worker_of(parent, "slow-probe").is_some()).await?;
        let slow = self.worker(parent, "slow-probe")?;
        let runs = || calls(&slow).iter().any(|call| call.state == ToolCallState::Running && call.kind == Some(ToolKind::Execute));
        self.until("느린 일꾼이 명령을 돌린다", 180, runs).await?;
        self.until("맡기는 세션이 쉰다", 120, || idle(parent)).await?;
        let waiting = app.engine.outstanding(parent);
        let prompt =
            format!("Call the stop_worker tool ({STOP_WORKER_FULL_NAME}) exactly once with session_id \"{}\". Then reply with exactly: STOPPED-IT", slow.id);
        self.submit(parent, &prompt).await?;
        self.until("stop_worker 호출이 끝난다", 180, || calls(parent).iter().any(|call| succeeded(call, STOP_WORKER_FULL_NAME))).await?;
        self.until("느린 일꾼의 턴이 멈춘다", 60, || idle(&slow)).await?;
        self.until("맡기는 세션의 턴이 끝난다", 120, || idle(parent)).await?;
        sleep(3000).await;
        let (after, results) = (app.engine.outstanding(parent), result_turns(parent, "slow-probe").len());
        let stop_result = calls(parent).into_iter().find(|call| call.name == STOP_WORKER_FULL_NAME).and_then(|call| call.result.clone());
        let seen = compact(value!({
            "waitingBefore": waiting,
            "waitingAfter": after,
            "workerNotices": notices(&slow),
            "workerStillOpen": slow.is_running(),
            "resultTurns": results,
            "stopResult": stop_result,
        }));
        self.report.put("stop", &seen);
        if results > 0 {
            bail!("멈춘 일꾼의 끝이 맡긴 세션에 돌아왔습니다");
        }
        if after != 0 || !slow.is_running() {
            bail!("멈춘 뒤의 상태가 다릅니다: {}", json::stringify(&seen));
        }
        if !notices(&slow).iter().any(|line| line.starts_with("interrupted")) {
            bail!("느린 일꾼이 멈추지 않았습니다: {}", notices(&slow).join(" | "));
        }
        self.pass("5 멈추기");
        Ok(())
    }

    async fn resumed(&self, session_id: &str, agent: AgentKind, what: &str) -> Result<Rc<LiveSession>> {
        let session = self.app().resume(session_id, &self.arguments.cwd, agent).await?;
        self.until(what, 120, || idle(&session)).await?;
        Ok(session)
    }

    async fn restored(&self, parent: Rc<LiveSession>, worker: Rc<LiveSession>) -> Result<()> {
        let id_of = |session: &LiveSession| session.session_id().ok_or_else(|| err!("세션 id 가 없습니다: {}", session.id));
        let (parent_session, worker_session) = (id_of(&parent)?, id_of(&worker)?);
        drop((parent, worker));
        self.app().stop().await;
        let app = App::boot(&self.home, &self.arguments, (self.options)()).await?;
        self.app.replace(app.clone());
        self.report.put("listAfterRestart", app.list());
        let worker = self.resumed(&worker_session, self.arguments.worker, "이어 연 일꾼이 뜬다").await?;
        let parent = self.resumed(&parent_session, self.arguments.parent, "이어 연 맡긴 세션이 뜬다").await?;
        let (worker_tools, parent_tools) = (session_tools(&worker).await?, session_tools(&parent).await?);
        let seen = compact(value!({
            "workerOf": worker.worker_of(),
            "parentSessionID": parent_session,
            "workerTools": worker_tools,
            "parentTools": parent_tools,
            "list": app.list(),
        }));
        self.report.put("restored", &seen);
        if worker.worker_of().is_none() {
            bail!("이어 연 일꾼이 일꾼으로 뜨지 않았습니다");
        }
        let delegates = |tools: &[String]| tools.iter().any(|tool| tool == "delegate");
        if delegates(&worker_tools) || !delegates(&parent_tools) {
            bail!("이어 연 세션의 도구가 다릅니다: {}", json::stringify(&seen));
        }
        if !app.list().iter().any(|row| row.starts_with("  ↳ ")) {
            bail!("이어 연 일꾼이 맡긴 세션 아래에 서지 않았습니다: {}", app.list().join(" / "));
        }
        let fourth = format!("RESTORED-{}", tag());
        let prompt = format!(
            "Call the send_message tool ({}) exactly once with session_id \"{}\" and message \"Reply with exactly: {fourth}\". After it returns, end your turn with the single word WAITING. When the worker's result arrives, reply with exactly: PARENT-GOT followed by a space and that result text.",
            send_message_name(),
            worker.id
        );
        self.submit(&parent, &prompt).await?;
        self.until("다시 켠 뒤에도 답이 돌아온다", 300, || users(&parent).iter().any(|text| text.starts_with('↩') && text.contains(&fourth))).await?;
        self.until("맡긴 세션이 그 결과를 읽는다", 240, || replies(&parent).iter().any(|text| text.contains(&fourth)) && idle(&parent)).await?;
        self.pass("6 다시 켠 뒤");
        Ok(())
    }

    async fn stages(&self) -> Result<()> {
        let (parent, worker) = self.delegated().await?;
        self.followed_up(&parent, &worker).await?;
        self.consulted(&parent).await?;
        self.isolated(&parent).await?;
        self.stopped(&parent).await?;
        self.report.put("parentToolsUsed", tools_used(&parent));
        self.restored(parent, worker).await
    }

    fn approve(&self) -> Vec<String> {
        let mut asked = Vec::new();
        for session in self.app().engine.all_sessions() {
            for pending in &session.model().pending {
                let PendingInteraction::Permission(pending) = &**pending else { continue };
                let options = &pending.request.options;
                let Some(option) = options.iter().find(|option| option.kind == PermissionOptionKind::AllowOnce).or(options.first()) else { continue };
                asked.push(format!("{}: {}", session.agent(), pending.request.tool_name));
                session.controller.respond(&pending.request_id, selected(option));
            }
        }
        asked
    }
}

fn succeeded(call: &shared_session::ToolCall, name: &str) -> bool {
    call.name == name && call.state == ToolCallState::Succeeded
}

pub struct Checked {
    pub report: Value,
    pub passed: bool,
    pub app: Rc<App>,
}

pub async fn check(arguments: DelegateArguments, home: String, options: EngineOptions) -> Result<Checked> {
    let started = time::now_ms();
    let report = Ledger::default();
    report.put("parentAgent", arguments.parent);
    report.put("workerAgent", arguments.worker);
    report.put("cwd", &arguments.cwd);
    let app = RefCell::new(App::boot(&home, &arguments, options()).await?);
    let check = Rc::new(Check { arguments, home, options, app, report, passed: RefCell::default() });
    let asked = Rc::new(RefCell::new(Vec::new()));
    let (approving, noted) = (check.clone(), asked.clone());
    let approver = rt::set_interval(300, move || {
        let answered = approving.approve();
        noted.borrow_mut().extend(answered);
    });
    let outcome = check.stages().await;
    approver.clear();
    if outcome.is_err() {
        let sessions = check.app().engine.all_sessions();
        check.report.put("sessions", sessions.iter().map(view::session_report).collect::<Vec<_>>());
    }
    check.report.put("passed", &*check.passed.borrow());
    check.report.put("asked", &*asked.borrow());
    check.report.put("seconds", seconds_between(started, time::now_ms()));
    if let Err(error) = &outcome {
        check.report.put("failure", error.message());
    }
    Ok(Checked { report: compact(Value::Object(check.report.entries())), passed: outcome.is_ok(), app: check.app() })
}

async fn serve(arguments: DelegateArguments, home: &str) -> Result<i32> {
    let app = App::boot(home, &arguments, SessionEngineOptions::default()).await?;
    let session = app.open(&arguments.cwd).await?;
    let (port, token) = (app.port, &app.token);
    let url = format!("http://localhost:5173/?port={port}&token={token}#/session");
    println!("{}", json::stringify(&value!({ "port": port, "token": token, "session": session.id, "url": url })));
    let (mut interrupt, mut terminate) = (signal(SignalKind::interrupt())?, signal(SignalKind::terminate())?);
    tokio::select! {
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
    }
    app.stop().await;
    Ok(0)
}

async fn relaunch(args: Vec<String>) -> Result<i32> {
    let cli = cli_binary().await?;
    let (folder, home) = temporary(HOME_PREFIX)?;
    let launcher = server_cli_path(Some(&home));
    mkdir_all(&dirname(&launcher))?;
    write_executable(&launcher, &format!("#!/bin/sh\nexec '{cli}' \"$@\"\n"))?;
    let mut again = Command::new(std::env::current_exe()?);
    for (name, _) in std::env::vars_os() {
        if name.to_str().is_some_and(|name| name.starts_with("CLAUDE") || name.starts_with("SOGUEM_")) {
            again.env_remove(name);
        }
    }
    again.arg("agent-delegate-check").args(args).env(HOME_ENV, &home);
    let failed = again.exec();
    drop(folder);
    Err(failed.into())
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let Some(home) = env(HOME_ENV).filter(|home| basename(home).starts_with(HOME_PREFIX)) else { return relaunch(args).await };
    let Some(arguments) = delegate_arguments(&args) else { bail!("인자가 모자랍니다") };
    let arguments = DelegateArguments { cwd: resolve(&[&arguments.cwd]), ..arguments };
    let checking = async {
        if arguments.serve {
            return serve(arguments, &home).await;
        }
        let Checked { report, passed, app } = check(arguments, home.clone(), Rc::new(SessionEngineOptions::default)).await?;
        println!("{}", json::pretty(&report));
        app.stop().await;
        Ok(i32::from(!passed))
    };
    let outcome = checking.await;
    std::fs::remove_dir_all(&home)?;
    outcome
}
