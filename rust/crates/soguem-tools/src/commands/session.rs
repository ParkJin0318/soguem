use std::rc::Rc;

use jskit::{Result, Value, err, json, value};

use crate::app::client::call_app_with;
use crate::app::protocol::{APP_OPERATIONS, SESSION_GATE_AGENTS, SESSION_GATE_ENV, SessionGateAgent};
use crate::core::command::{CommandDef, Ctx, FlagSpec, NamespaceDef};
use crate::core::paths::env_text;

const GATE_DEADLINE_MS: u64 = 20_000;

pub fn ask_output(agent: SessionGateAgent, reason: &str) -> Value {
    match agent {
        SessionGateAgent::Claude => {
            value!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "ask", "permissionDecisionReason": reason } })
        }
        SessionGateAgent::Agy => value!({ "decision": "force_ask", "reason": reason }),
    }
}

async fn judged(ctx: &Ctx, agent: SessionGateAgent) -> Result<Value> {
    let raw = ctx.io.stdin().await?;
    let payload = json::parse(&raw).ok_or_else(|| err!("JSON Parse error"))?;
    let key = env_text(SESSION_GATE_ENV).filter(|key| !key.is_empty()).ok_or_else(|| err!("앱 세션이 아닙니다"))?;
    let args = value!({ "key": key, "agent": agent, "payload": payload });
    let reply = call_app_with(APP_OPERATIONS.session_gate, &args, None, Some(GATE_DEADLINE_MS)).await?;
    if reply.is_null() {
        return Err(err!("null is not an object (evaluating 'reply.output')"));
    }
    Ok(reply.get("output").cloned().unwrap_or_else(|| value!({})))
}

fn hook() -> CommandDef {
    CommandDef::new(
        "hook",
        "에이전트의 PreToolUse 훅 — 앱 세션의 관문에 묻고 답을 그대로 쓴다",
        "soguem session hook pre-tool-use --agent <claude|agy>",
        |ctx: Rc<Ctx>| async move {
            let agent = ctx.flags.str("agent")?.and_then(|agent| SessionGateAgent::parse(&agent));
            let output = match agent.filter(|_| ctx.positional.first().is_some_and(|event| event == "pre-tool-use")) {
                None => ask_output(SESSION_GATE_AGENTS[0], "알 수 없는 훅입니다."),
                Some(agent) => judged(&ctx, agent).await.unwrap_or_else(|_| ask_output(agent, "발신 관문이 이 호출을 판정하지 못해 묻습니다.")),
            };
            if !output.is_null() {
                ctx.io.stdout(&format!("{}\n", json::stringify(&output)));
            }
            Ok(())
        },
    )
    .details(&format!("앱이 띄운 세션의 에이전트가 도구를 부르기 전에 부른다. 세션은 env {SESSION_GATE_ENV} 로 가른다. 판정하지 못하면 묻는 답을 낸다."))
    .flags(vec![FlagSpec::string("agent", "훅을 부른 에이전트").choices(SESSION_GATE_AGENTS).required()])
    .examples(&["soguem session hook pre-tool-use --agent claude < hook-input.json"])
}

pub fn session_namespace() -> NamespaceDef {
    NamespaceDef {
        name: "session".to_owned(), summary: "앱이 띄운 세션의 에이전트가 부르는 것 — 관문 훅".to_owned(), commands: vec![hook()]
    }
}
