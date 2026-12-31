use std::rc::Rc;

use jskit::{Result, Value, json, text, value};
use serde::{Deserialize, Serialize};
use shared_protocol::CLI_PROTOCOL;

use crate::app::client::{call_app, protocol_mismatch, reply_of, server_protocol};
use crate::app::gateway::system::{DoctorArgs, DoctorCheck, DoctorStatus, SYSTEM_OPERATIONS as OPS, VoiceSkill, doctor_env_snapshot};
use crate::core::command::{CommandDef, Ctx, FlagSpec, NamespaceDef};
use crate::core::errors::{is_app_unavailable, wt_error_of};
use crate::core::output::{Format, Renderable, emit};
use crate::core::paths::process_env;

pub fn voice_command() -> CommandDef {
    CommandDef::new("voice", "앱 설정의 말투 스킬을 본다 — 팩 스킬이 부를 스킬 이름과 그 폴더", "soguem voice", |ctx: Rc<Ctx>| async move {
        let value = call_app(OPS.voice, &value!({})).await?;
        let compact = |d: &VoiceSkill| match &d.skill {
            None => "말투 스킬 없음 — 앱 설정의 「말투 스킬」이 비어 있습니다".to_owned(),
            Some(skill) => format!("{skill}\n{}", d.path.as_deref().unwrap_or("(폴더를 찾지 못했습니다)")),
        };
        emit(Renderable::new("voice", value, compact), &ctx.out)
    })
    .details(
        "말투 스킬은 앱 설정(공통 > Claude)에서 정한다. 비었으면 skill 이 null 이고 부르는 스킬은 말투 단계를 건너뛴다. \
         path 는 전역(~/.claude/skills·~/.agents/skills)이나 앱에 실린 팩에서 그 스킬의 SKILL.md 를 찾았을 때만 있다.",
    )
    .examples(&["soguem voice", "soguem voice --format json"])
}

async fn diagnose(args: &DoctorArgs, env: bool) -> Result<Vec<Value>> {
    let mut results: Vec<Value> = reply_of(&call_app(OPS.doctor, args).await?)?;
    if env {
        let after_server = results.first().is_some_and(|first| first["name"] == "server");
        results.insert(usize::from(after_server), json::to_value(protocol_check(server_protocol().flatten())));
    }
    Ok(results)
}

pub fn doctor_command() -> CommandDef {
    CommandDef::new("doctor", "서버·프록시·CA·도구 상태를 진단한다", "soguem doctor [env]", |ctx: Rc<Ctx>| async move {
        let group = ctx.positional.first().filter(|group| !group.is_empty()).cloned();
        let env = group.as_ref().is_none_or(|group| group == "env");
        let args = DoctorArgs { group, shell: env.then(|| doctor_env_snapshot(&process_env())) };
        let results = match diagnose(&args, env).await {
            Ok(results) => results,
            Err(error) => {
                let Some(down) = wt_error_of(&error).filter(|_| is_app_unavailable(&error)).cloned() else { return Err(error) };
                ctx.exit_code.set(Some(down.exit_code));
                let hint = down.hint.clone().filter(|hint| !hint.is_empty());
                vec![json::to_value(DoctorCheck { name: "server".to_owned(), status: DoctorStatus::Fail, detail: error.message(), hint })]
            }
        };
        let checks: Vec<DoctorCheck> = reply_of(&json::to_value(&results))?;
        let shown = if ctx.out.format == Format::Json { json::pretty(&json::to_value(&results)) } else { render_checks(&checks) };
        ctx.io.stdout(&format!("{shown}\n"));
        if ctx.exit_code.get().is_none() && checks.iter().any(|check| check.status == DoctorStatus::Fail) {
            ctx.exit_code.set(Some(1));
        }
        Ok(())
    })
    .details("인자를 주면 해당 그룹만 검사한다. 실패 항목이 있으면 exit code 1.")
    .examples(&["soguem doctor", "soguem doctor env"])
}

fn protocol_check(server: Option<i64>) -> DoctorCheck {
    let name = "protocol".to_owned();
    match protocol_mismatch(server) {
        None => DoctorCheck { name, status: DoctorStatus::Ok, detail: format!("계약 판 {CLI_PROTOCOL} (서버·CLI 같음)"), hint: None },
        mismatch => {
            let shown = server.map_or_else(|| "표시 없음".to_owned(), |server| server.to_string());
            DoctorCheck { name, status: DoctorStatus::Warn, detail: format!("계약 판 서버 {shown} · CLI {CLI_PROTOCOL}"), hint: mismatch }
        }
    }
}

fn icon(status: DoctorStatus) -> &'static str {
    match status {
        DoctorStatus::Ok => "✔",
        DoctorStatus::Warn => "!",
        DoctorStatus::Fail => "✖",
        DoctorStatus::Skip => "–",
    }
}

pub fn render_checks(results: &[DoctorCheck]) -> String {
    let width = results.iter().map(|check| text::len(&check.name)).max().unwrap_or(0);
    let mut lines = Vec::new();
    for check in results {
        lines.push(format!("{} {}  {}", icon(check.status), text::pad_end(&check.name, width, ' '), check.detail));
        if let Some(hint) = check.hint.as_ref().filter(|hint| !hint.is_empty()) {
            lines.push(format!("  {}  → {hint}", " ".repeat(width)));
        }
    }
    let count = |status: DoctorStatus| results.iter().filter(|check| check.status == status).count();
    let (failed, skipped) = (count(DoctorStatus::Fail), count(DoctorStatus::Skip));
    lines.push(String::new());
    lines.push(if failed == 0 { format!("모든 검사 통과 (건너뜀 {skipped})") } else { format!("실패 {failed}건 · 건너뜀 {skipped}") });
    lines.join("\n")
}

fn placed(ns: &str, name: &str) -> String {
    if ns.is_empty() { name.to_owned() } else { format!("{ns} {name}") }
}

pub fn make_permissions_command(namespaces: fn() -> Vec<NamespaceDef>) -> CommandDef {
    CommandDef::new(
        "permissions",
        "읽기 전용 커맨드용 Claude Code 권한 규칙을 생성한다",
        "soguem permissions [--format json]",
        move |ctx: Rc<Ctx>| async move {
            let rules: Vec<String> = namespaces()
                .iter()
                .flat_map(|ns| ns.commands.iter().filter(|cmd| !cmd.mutating && !cmd.writes_app).map(|cmd| placed(&ns.name, &cmd.name)))
                .map(|name| format!("Bash(soguem {name}:*)"))
                .collect();
            emit(
                Renderable::new("permissions", json::to_value(rules), |d: &Vec<String>| d.join("\n")).summary(|d| format!("읽기 전용 규칙 {}개", d.len())),
                &ctx.out,
            )
        },
    )
    .details("출력을 .claude/settings.json 의 permissions.allow 에 넣으면 조회 커맨드에서 승인 프롬프트가 사라진다.")
}

#[derive(Serialize, Deserialize)]
struct FlagFace {
    name: String,
    r#type: String,
    description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    alias: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    required: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    choices: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    default: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommandFace {
    name: String,
    summary: String,
    usage: String,
    mutating: bool,
    writes_app: bool,
    flags: Vec<FlagFace>,
}

#[derive(Serialize, Deserialize)]
struct NamespaceFace {
    namespace: String,
    summary: String,
    commands: Vec<CommandFace>,
}

fn flag_face(flag: &FlagSpec) -> FlagFace {
    FlagFace {
        name: flag.name.clone(),
        r#type: flag.r#type.to_string(),
        description: flag.description.clone(),
        alias: flag.alias.clone().filter(|alias| !alias.is_empty()),
        required: flag.required.then_some(true),
        choices: flag.choices.clone(),
        default: flag.default.clone().filter(|value| !value.is_empty()),
    }
}

fn namespace_face(ns: &NamespaceDef) -> NamespaceFace {
    let commands = ns.commands.iter().map(|cmd| CommandFace {
        name: placed(&ns.name, &cmd.name),
        summary: cmd.summary.clone(),
        usage: cmd.usage.clone(),
        mutating: cmd.mutating,
        writes_app: cmd.writes_app,
        flags: cmd.flags.iter().map(flag_face).collect(),
    });
    NamespaceFace { namespace: ns.name.clone(), summary: ns.summary.clone(), commands: commands.collect() }
}

fn namespace_lines(ns: &NamespaceFace) -> Vec<String> {
    let place = if ns.namespace.is_empty() { "(최상위)" } else { &ns.namespace };
    let mut lines = vec![format!("# {place} — {}", ns.summary)];
    lines.extend(ns.commands.iter().map(|cmd| {
        let mark = if cmd.mutating {
            " [쓰기]"
        } else if cmd.writes_app {
            " [앱 쓰기]"
        } else {
            ""
        };
        format!("  {} {}{mark}", text::pad_end(&cmd.usage, 52, ' '), cmd.summary)
    }));
    lines.push(String::new());
    lines
}

pub fn make_commands_command(namespaces: fn() -> Vec<NamespaceDef>) -> CommandDef {
    CommandDef::new(
        "commands",
        "사용 가능한 모든 커맨드를 나열한다 (--format json이면 기계 판독용)",
        "soguem commands [--format json]",
        move |ctx: Rc<Ctx>| async move {
            let data: Vec<NamespaceFace> = namespaces().iter().map(namespace_face).collect();
            let compact = |d: &Vec<NamespaceFace>| text::trim_end(&d.iter().flat_map(namespace_lines).collect::<Vec<_>>().join("\n")).to_owned();
            emit(
                Renderable::new("commands", json::to_value(data), compact)
                    .summary(|d| format!("{}개 커맨드", d.iter().map(|ns| ns.commands.len()).sum::<usize>())),
                &ctx.out,
            )
        },
    )
    .details("플러그인 스킬 문서 생성과 기능 발견에 쓰인다.")
}
