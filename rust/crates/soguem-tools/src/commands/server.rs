use std::rc::Rc;

use jskit::rt::sleep;
use jskit::{Map, Result, Value, json, time, value};
use serde::{Deserialize, Serialize};
use shared_protocol::CLI_PROTOCOL;

use crate::app::client::{
    app_home, call_app, is_unknown_operation, protocol_mismatch, read_endpoint, relaunch_server, reply_of, server_agent, server_agent_state, server_protocol,
    wake_server,
};
use crate::app::gateway::system::{SYSTEM_OPERATIONS as OPS, ServerLeaving, ServerStatus};
use crate::app::protocol::{APP_OPERATIONS, AppServerSetup, AppServerSetupJobState};
use crate::core::command::{CommandDef, Ctx, FlagSpec, NamespaceDef, assert_confirmed, confirmed, given};
use crate::core::errors::{is_app_unavailable, wt_error};
use crate::core::output::{Renderable, emit};

const LEAVE_WAIT_MS: i64 = 15_000;
const LOG_HINT: &str = "soguem server status 와 데이터 폴더의 logs/server.log 를 보세요.";

fn running_pid() -> Result<Option<i64>> {
    match read_endpoint(&app_home()) {
        Ok(endpoint) => Ok(Some(endpoint.pid)),
        Err(error) if is_app_unavailable(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn down_status() -> ServerStatus {
    let home = app_home();
    let state = server_agent_state(&home);
    ServerStatus {
        label: server_agent(&home).label,
        installed: state.installed,
        loaded: state.loaded,
        home,
        reachable: false,
        pid: None,
        attended: None,
        started_at: None,
        build: None,
    }
}

async fn when_gone(pid: i64) -> Result<()> {
    let deadline = time::now_ms() + LEAVE_WAIT_MS;
    while running_pid()? == Some(pid) {
        if time::now_ms() > deadline {
            return Err(wt_error("서버가 내려가지 않았습니다.", Some(LOG_HINT)));
        }
        sleep(100).await;
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
struct ShownProtocol {
    server: Option<i64>,
    cli: i64,
}

#[derive(Clone, Serialize, Deserialize)]
struct ShownStatus {
    #[serde(flatten)]
    status: ServerStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    protocol: Option<ShownProtocol>,
}

fn status_text(shown: &ShownStatus) -> String {
    let value = &shown.status;
    let state = match value.pid {
        None if !value.installed => {
            return format!("서버가 설치되어 있지 않습니다 ({})\n앱을 한 번 열거나 레포의 scripts/install-server.sh 를 실행하세요.", value.label);
        }
        None => "내려가 있음".to_owned(),
        Some(pid) => format!("도는 중 (pid {pid}{})", if value.installed { "" } else { " · launchd 에이전트 없이 띄움" }),
    };
    let mut lines = vec![
        format!("{}  {state}", value.label),
        format!("데이터 폴더  {}", value.home),
        format!("CLI·MCP 접속  {}", if value.reachable { "됨" } else { "안 됨" }),
    ];
    if let Some(attended) = value.attended {
        lines.push(format!("붙은 앱  {}", if attended == 0 { "없음".to_owned() } else { format!("{attended}개") }));
    }
    if let Some(build) = &value.build {
        lines.push(format!("실행본  {build}"));
    }
    if let Some(started) = &value.started_at {
        lines.push(format!("시작  {started}"));
    }
    if let Some(protocol) = &shown.protocol {
        lines.push(format!("계약 판  {}", protocol_mismatch(protocol.server).unwrap_or_else(|| format!("{} (서버·CLI 같음)", protocol.cli))));
    }
    lines.join("\n")
}

fn spread(value: Value) -> Map<String, Value> {
    let indexed = |items: Vec<Value>| items.into_iter().enumerate().map(|(index, item)| (index.to_string(), item)).collect();
    match value {
        Value::Object(fields) => fields,
        Value::Array(items) => indexed(items),
        Value::String(text) => indexed(text.chars().map(|letter| Value::from(letter.to_string())).collect()),
        _ => Map::new(),
    }
}

async fn emit_status(ctx: &Ctx, label: &str) -> Result<()> {
    emit(Renderable::new(label, call_app(OPS.server_status, &value!({})).await?, status_text), &ctx.out)
}

fn status() -> CommandDef {
    CommandDef::new("status", "서버가 도는지, CLI·MCP 가 붙는지, 앱이 붙어 있는지 본다", "soguem server status", |ctx: Rc<Ctx>| async move {
        let value = if running_pid()?.is_none() {
            json::to_value(down_status())
        } else {
            let mut shown = spread(call_app(OPS.server_status, &value!({})).await?);
            shown.insert("protocol".to_owned(), json::to_value(ShownProtocol { server: server_protocol().flatten(), cli: CLI_PROTOCOL }));
            Value::Object(shown)
        };
        emit(Renderable::new("server-status", value, status_text), &ctx.out)
    })
    .examples(&["soguem server status", "soguem server status --format json"])
}

fn start() -> CommandDef {
    CommandDef::new("start", "내려간 서버를 띄운다 — 이미 돌면 그대로 둔다", "soguem server start", |ctx: Rc<Ctx>| async move {
        let home = app_home();
        if !server_agent_state(&home).installed {
            return Err(wt_error("서버가 설치되어 있지 않습니다.", Some("앱을 한 번 열거나 soguem 레포의 scripts/install-server.sh 를 실행하세요.")));
        }
        if !wake_server(&home).await {
            return Err(wt_error("서버를 띄웠지만 접속 정보가 생기지 않았습니다.", Some(LOG_HINT)));
        }
        emit_status(&ctx, "server-start").await
    })
    .writes_app()
}

fn stop() -> CommandDef {
    CommandDef::new(
        "stop",
        "서버를 내린다 — 도는 세션과 미팅 정리가 끊긴다. 다음에 앱을 열거나 CLI 가 부르면 다시 뜬다",
        "soguem server stop --confirm",
        |ctx: Rc<Ctx>| async move {
            let shown = |label: String, text: String| emit(Renderable::new("server-stop", value!({ "label": label }), move |_: &Value| text.clone()), &ctx.out);
            if running_pid()?.is_none() {
                let label = server_agent(&app_home()).label;
                let text = format!("이미 내려가 있습니다: {label}");
                return shown(label, text);
            }
            let left: ServerLeaving = reply_of(&call_app(OPS.server_stop, &value!({ "confirm": confirmed(&ctx) })).await?)?;
            when_gone(left.pid).await?;
            let text = format!("내렸습니다: {}", left.label);
            shown(left.label, text)
        },
    )
    .mutating()
}

async fn leave_for_restart(ctx: &Ctx) -> Result<ServerLeaving> {
    let error = match call_app(OPS.server_restart, &value!({ "confirm": confirmed(ctx) })).await {
        Ok(left) => return reply_of(&left),
        Err(error) if is_unknown_operation(&error) => error,
        Err(error) => return Err(error),
    };
    let home = app_home();
    let pid = running_pid()?;
    let label = server_agent(&home).label;
    assert_confirmed(ctx, &format!("서버를 다시 띄운다 ({label} — 이 CLI 보다 옛 서버라 launchd 로)"), None)?;
    match pid {
        Some(pid) if relaunch_server(&home) => Ok(ServerLeaving { label, pid }),
        _ => Err(error),
    }
}

fn restart() -> CommandDef {
    CommandDef::new(
        "restart",
        "서버를 다시 띄운다 — 도는 세션과 미팅 정리가 끊긴다",
        "soguem server restart --confirm",
        |ctx: Rc<Ctx>| async move {
            let left = leave_for_restart(&ctx).await?;
            when_gone(left.pid).await?;
            emit_status(&ctx, "server-restart").await
        },
    )
    .mutating()
}

fn setup_text(value: &AppServerSetup) -> String {
    let modules = if value.modules.is_empty() { "(없음)".to_owned() } else { value.modules.join(", ") };
    let mut lines = vec![format!("vault  {}", if value.vault_path.is_empty() { "(없음)" } else { &value.vault_path }), format!("켠 모듈  {modules}")];
    if value.restarting {
        lines.push("켠 모듈이 바뀌어 서버가 다시 뜹니다.".to_owned());
    }
    for job in &value.jobs {
        let state = match job.state {
            AppServerSetupJobState::Running => "도는 중",
            AppServerSetupJobState::Done => "끝남",
            AppServerSetupJobState::Failed => "실패",
        };
        lines.push(format!("설치 {}  {state} — {}", job.id, job.detail));
    }
    lines.join("\n")
}

const SETUP_POLL_MS: u64 = 2000;
const SETUP_WAIT_MS: i64 = 40 * 60_000;

struct Setup {
    data: Value,
    typed: AppServerSetup,
}

async fn call_setup(args: Value) -> Result<Setup> {
    let data = call_app(APP_OPERATIONS.server_setup, &args).await?;
    Ok(Setup { typed: reply_of(&data)?, data })
}

async fn watch_setup(ctx: &Ctx, models: bool, first: Setup) -> Setup {
    let deadline = time::now_ms() + SETUP_WAIT_MS;
    let mut value = first;
    if value.typed.restarting {
        sleep(SETUP_POLL_MS).await;
    }
    while time::now_ms() < deadline && (value.typed.restarting || value.typed.jobs.iter().any(|job| job.state == AppServerSetupJobState::Running)) {
        sleep(SETUP_POLL_MS).await;
        let Ok(next) = call_setup(value!({})).await else { continue };
        value = next;
        if models
            && value.typed.jobs.is_empty()
            && let Ok(next) = call_setup(value!({ "models": true, "confirm": confirmed(ctx) })).await
        {
            value = next;
        }
    }
    value
}

fn setup() -> CommandDef {
    CommandDef::new(
        "setup",
        "앱이 없는 맥의 서버 설정 — vault·켤 모듈·지식 검색 모델 설치",
        "soguem server setup [--vault <폴더>] [--module wiki,…] [--models] [--wait] --confirm",
        |ctx: Rc<Ctx>| async move {
            let models = ctx.flags.bool("models")?;
            let args = given([
                ("vaultPath", ctx.flags.str("vault")?.map(Value::from)),
                ("modules", ctx.flags.list("module")?.map(Value::from)),
                ("models", models.then_some(Value::Bool(true))),
                ("confirm", Some(Value::Bool(confirmed(&ctx)))),
            ]);
            let mut value = call_setup(args).await?;
            if ctx.flags.bool("wait")? {
                value = watch_setup(&ctx, models, value).await;
            }
            emit(Renderable::new("server-setup", value.data, setup_text), &ctx.out)
        },
    )
    .details(
        "앱의 설정 화면과 [설치]가 하는 일을 CLI 로 한다. 켠 모듈이 바뀌면 서버가 다시 뜬다(도는 세션이 끊긴다). \
         --models 는 llama.cpp·임베딩 GGUF·재순위 GGUF 를 갖춘다(재순위는 처음 한 번 uv 로 변환해 몇 분 걸린다). --wait 면 설치가 끝날 때까지 지켜본다. 인자 없이 부르면 지금 설정만 보인다.",
    )
    .mutating()
    .flags(vec![
        FlagSpec::string("vault", "vault 폴더(vault.json 이 있는 지식 저장소)"),
        FlagSpec::list("module", "더 켤 모듈(쉼표로) — 지식 검색에 위키를 넣으려면 wiki"),
        FlagSpec::boolean("models", "지식 검색 모델을 설치한다"),
        FlagSpec::boolean("wait", "설치가 끝날 때까지 지켜본다"),
    ])
    .examples(&["soguem server setup --vault ~/notes --module wiki --models --wait --confirm", "soguem server setup --confirm"])
}

pub fn server_namespace() -> NamespaceDef {
    NamespaceDef {
        name: "server".to_owned(),
        summary: "soguem-server(launchd 에이전트)의 상태·켜고 끄기·앱 없는 맥의 설정".to_owned(),
        commands: vec![status(), start(), stop(), restart(), setup()],
    }
}
