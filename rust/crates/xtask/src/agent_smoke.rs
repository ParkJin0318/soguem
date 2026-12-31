use std::rc::Rc;

use agent_drivers::{AgentSessionSpec, LocalAgentOptions, PermissionOptionKind, SessionClose, SessionPreferences};
use jskit::{Result, Value, bail, json, text, time, value};
use server_data::sys::{env, join};
use server_session::{AgentSessionStart, LiveSessionController, LiveSessionControllerInit};
use shared_session::{AgentKind, ConversationContent, ConversationItem, ConversationModel, NoticeKind, PendingInteraction};

use crate::agent_arguments::{SmokeArguments, smoke_arguments};
use crate::agent_checks::{agents, claims, compact, person_env, selected, which};

pub type Print = Rc<dyn Fn(String)>;

fn executable(agent: AgentKind) -> String {
    match agent {
        AgentKind::Claude => env("AGENT_SMOKE_CLAUDE").or_else(|| which("claude")).unwrap_or_else(|| "claude".to_owned()),
        AgentKind::Agy => which("agy").unwrap_or_else(|| "agy".to_owned()),
        AgentKind::Local => env("AGENT_SMOKE_LOCAL").or_else(|| which("qwen4")).unwrap_or_default(),
    }
}

fn finished(model: &ConversationModel) -> bool {
    let closing = |item: &Rc<ConversationItem>| matches!(&item.content, ConversationContent::Notice { notice } if matches!(notice.kind, NoticeKind::TurnStats | NoticeKind::Error));
    !model.status.is_turn_active && model.items.iter().any(closing)
}

fn status_line(model: &ConversationModel, seconds: f64) -> String {
    let status = &model.status;
    json::stringify(&compact(value!({
        "secs": seconds,
        "sessionID": status.session_id,
        "model": status.model,
        "effort": status.effort,
        "mode": status.permission_mode,
        "modes": status.modes.iter().map(|mode| mode.id.as_str()).collect::<Vec<_>>(),
        "config": status.config_options.iter().map(|option| format!("{}:{}", option.id, option.category.as_deref().unwrap_or("undefined"))).collect::<Vec<_>>(),
        "commands": status.commands.len(),
        "usage": status.context_usage,
        "title": status.session_title,
    })))
}

fn item_line(item: &ConversationItem) -> String {
    let content = json::to_value(&item.content);
    let said = match &item.content {
        ConversationContent::Tool { call } => {
            let shown = |value: Value| if value.is_null() { "undefined".to_owned() } else { json::display(&value) };
            let (kind, title) = (shown(json::to_value(call.kind)), shown(json::to_value(&call.title)));
            format!("{} kind={kind} state={} title={title}", call.name, call.state)
        }
        ConversationContent::Notice { notice } => text::slice(&json::stringify(notice), 0, 200).to_owned(),
        _ => text::slice(&json::stringify(content.get("text").unwrap_or(&value!(""))), 0, 200).to_owned(),
    };
    format!("ITEM {} {said}", json::display(&content["kind"]))
}

pub async fn smoke(controller: &Rc<LiveSessionController>, prompt: &str, print: Print) -> Result<()> {
    let (own, said) = (Rc::downgrade(controller), print.clone());
    let observer = move |pending: &[Rc<PendingInteraction>]| {
        let Some(controller) = own.upgrade() else { return };
        for item in pending {
            let asked = item.permission();
            let kind = json::display(&json::to_value(item)["kind"]);
            said(format!("PENDING {kind} {}", asked.map_or("", |asked| asked.request.tool_name.as_str())));
            let allow = asked.and_then(|asked| asked.request.options.iter().find(|option| option.kind == PermissionOptionKind::AllowOnce));
            if let Some(option) = allow {
                controller.respond(item.request_id(), selected(option));
            }
        }
    };
    controller.set_observers(Some(Rc::new(observer)), None);
    let started = time::now_ms();
    let snapshots = controller.snapshots();
    controller.start(Some(prompt), None, None)?;
    while let Some(model) = snapshots.next().await {
        if finished(&model) {
            print(status_line(&model, (time::now_ms() - started) as f64 / 1000.0));
            model.items.iter().for_each(|item| print(item_line(item)));
            break;
        }
    }
    controller.close(SessionClose::default()).await;
    print("closed".to_owned());
    Ok(())
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let Some(SmokeArguments { agent, cwd, prompt }) = smoke_arguments(&args) else { bail!("인자가 모자랍니다") };
    let endpoint = env("AGENT_SMOKE_LOCAL_URL").map(|url| -> Rc<dyn Fn() -> Option<String>> { Rc::new(move || Some(url.clone())) });
    let local = LocalAgentOptions { data_directory: join(&[&cwd, ".local-app"]), endpoint, ..Default::default() };
    let definition = agents(&join(&[&cwd, ".agy-app"]), Some(local)).get(agent)?;
    let mut spec = AgentSessionSpec::new(agent, cwd, executable(agent));
    spec.env = person_env();
    spec.system_prompt_append = Some("Answer tersely.".to_owned());
    let mut start = AgentSessionStart::new(definition, spec);
    start.preferences = Some(SessionPreferences { model: env("AGENT_SMOKE_MODEL"), mode: env("AGENT_SMOKE_MODE"), effort: None });
    let mut init = LiveSessionControllerInit::new("smoke", start);
    init.claims = Some(claims());
    smoke(&LiveSessionController::new(init), &prompt, Rc::new(|line| println!("{line}"))).await?;
    Ok(0)
}
