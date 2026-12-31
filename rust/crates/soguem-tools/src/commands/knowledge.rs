use std::rc::Rc;

use jskit::rt::{LocalFuture, boxed, ready};
use jskit::{Map, Num, Result, Value, json, num, text, value};
use shared_protocol::{KNOWLEDGE_SOURCES, KnowledgeIndexStatus};

use crate::app::call_scope::{CallScope, call_scope, with_call_scope};
use crate::app::client::{AppTransport, call_app, call_app_with, reply_of};
use crate::app::invoke::InvokeScope;
use crate::app::knowledge_text::{
    FRAME_HEADINGS_DESCRIPTION, FRAME_TYPES_DESCRIPTION, GET_DESCRIPTION, LINKS_DESCRIPTION, QUERY_DESCRIPTION, SEARCH_DESCRIPTION, WITHIN_DESCRIPTION,
    document_reply, knowledge_instructions, links_text, search_text,
};
use crate::app::mcp::{McpToolDefinition, StdioToolServer, ToolReply, call_tool, serve_stdio, tool_definitions};
use crate::app::protocol::{APP_OPERATIONS, AppKnowledgePair, AppKnowledgeSearch, AppKnowledgeSync, SERVER_SESSION_ENV};
use crate::core::command::{CommandDef, Ctx, FlagSpec, NamespaceDef, ToolArg, ToolFace, given};
use crate::core::errors::usage_error;
use crate::core::io::{MemoryIOInput, memory_io};
use crate::core::output::{Renderable, emit};
use crate::core::paths::{current_dir, env_filled, resolve_from};

pub const KNOWLEDGE_MCP_NAME: &str = "knowledge";

#[derive(Clone, Copy, Debug)]
pub struct KnowledgeToolNames {
    pub search: &'static str,
    pub get: &'static str,
    pub links: &'static str,
}

pub const KNOWLEDGE_TOOL_NAMES: KnowledgeToolNames = KnowledgeToolNames { search: "search", get: "get", links: "links" };

const LONG_TIMEOUT_MS: u64 = 5 * 60_000;

fn number(value: Option<f64>) -> Option<Value> {
    value.map(|value| json::to_value(Num::from(value)))
}

fn listed(ctx: &Ctx, flag: &str) -> Result<Option<Value>> {
    Ok(ctx.flags.list(flag)?.filter(|list| !list.is_empty()).map(Value::from))
}

fn on(flag: bool) -> Option<Value> {
    flag.then_some(Value::Bool(true))
}

fn search() -> CommandDef {
    CommandDef::new(
        "search",
        "위키·미팅·지난 세션에서 주제로 문서를 찾는다(뜻으로 찾고 재순위까지)",
        "soguem knowledge search <질의> [--source wiki,meeting,session] [--within meeting:<id>|session:<id>] [-n 10] [--no-rerank] [--fresh]",
        |ctx: Rc<Ctx>| async move {
            let query = ctx.positional.join(" ");
            let query = text::trim(&query);
            let within = ctx.flags.str("within")?;
            if query.is_empty() {
                return Err(usage_error("찾을 주제를 주세요.", Some("soguem knowledge search 재순위 모델")));
            }
            let args = given([
                ("query", Some(Value::from(query))),
                ("sources", listed(&ctx, "source")?),
                ("k", number(ctx.out.limit)),
                ("rerank", (!ctx.flags.bool_or("rerank", true)?).then_some(Value::Bool(false))),
                ("fresh", on(ctx.flags.bool("fresh")?)),
                ("within", within.as_deref().map(text::trim).filter(|within| !within.is_empty()).map(Value::from)),
            ]);
            let result = call_app(APP_OPERATIONS.knowledge_search, &args).await?;
            let kind = if within.is_none() { "문서" } else { "조각" };
            emit(
                Renderable::new("knowledge-search", result, |d: &AppKnowledgeSearch| search_text(query, d)).summary(|d| format!("{kind} {}건", d.hits.len())),
                &ctx.out,
            )
        },
    )
    .details(&format!(
        "{QUERY_DESCRIPTION}. 결과의 id 로 `soguem knowledge get <id>` 를 부르면 전문을 읽는다. \
         임베딩 모델이 없으면(설정의 준비 상태에서 설치한다) 낱말로만 찾는다."
    ))
    .flags(vec![
        FlagSpec::list("source", "찾을 소스(쉼표로) — 지난 세션(session)은 줄 때만 찾는다").choices(KNOWLEDGE_SOURCES),
        FlagSpec::boolean("no-rerank", "재순위를 건너뛴다(0.4초 → 0.1초)"),
        FlagSpec::boolean("fresh", "찾기 전에 색인을 지금 맞춘다 — 방금 쓴 위키 쪽까지"),
        FlagSpec::string("within", WITHIN_DESCRIPTION),
    ])
    .examples(&[
        "soguem knowledge search 재순위 모델",
        "soguem knowledge search 로그인 기기 정책 --source meeting,wiki",
        "soguem knowledge search 환불 기준 --within meeting:A1B2C3D4",
        "soguem knowledge search 계기가 된 스레드 --source session",
        "soguem knowledge search 결정 --format json",
        "soguem knowledge search 겹침 --fresh",
    ])
    .tool(ToolFace {
        name: KNOWLEDGE_TOOL_NAMES.search.to_owned(),
        description: SEARCH_DESCRIPTION.to_owned(),
        args: vec![
            ToolArg::new("query").description(QUERY_DESCRIPTION).required(),
            ToolArg::new("sources").flag("source").description("찾을 소스 — 없으면 wiki·meeting. 지난 세션은 session 을 줄 때만 찾는다"),
            ToolArg::new("within").flag("within").description(WITHIN_DESCRIPTION),
            ToolArg::new("k").flag("limit").description("결과 수(기본 10)").schema(&between(1, 30)),
        ],
    })
}

fn between(minimum: i64, maximum: i64) -> [(&'static str, Value); 3] {
    [("type", Value::from("integer")), ("minimum", Value::from(minimum)), ("maximum", Value::from(maximum))]
}

fn get() -> CommandDef {
    CommandDef::new("get", "검색 결과의 id 로 문서 전문을 읽는다", "soguem knowledge get <id> [--offset 0]", |ctx: Rc<Ctx>| async move {
        let Some(id) = ctx.positional.first().filter(|id| !id.is_empty()) else {
            return Err(usage_error("문서 id 를 주세요(search 결과의 id).", Some("soguem knowledge get wiki:wiki/concepts/rag.html")));
        };
        let args = given([("id", Some(Value::from(id.as_str()))), ("offset", number(ctx.flags.num("offset")?))]);
        let doc = call_app(APP_OPERATIONS.knowledge_get, &args).await?;
        emit(Renderable::new("knowledge-get", doc, document_reply).whole(), &ctx.out)
    })
    .details("절마다 `## ` 머리가 붙는다. 2만 자가 넘으면 끝에 이어 읽을 --offset 을 알린다.")
    .flags(vec![FlagSpec::number("offset", "글자 위치 — 앞 답이 알린 값")])
    .examples(&["soguem knowledge get wiki:wiki/concepts/rag.html", "soguem knowledge get meeting:1A2B3C4D-… --offset 20000"])
    .tool(ToolFace {
        name: KNOWLEDGE_TOOL_NAMES.get.to_owned(),
        description: GET_DESCRIPTION.to_owned(),
        args: vec![
            ToolArg::new("id").description("search 결과의 id(`<소스>:<열쇠>`)").required(),
            ToolArg::new("offset").flag("offset").description("앞 답의 next").schema(&[("type", Value::from("integer")), ("minimum", Value::from(0))]),
        ],
    })
}

fn status_text(d: &KnowledgeIndexStatus) -> String {
    let sources: Vec<String> = d.sources.iter().map(|source| format!("{} {}건", source.label, source.documents)).collect();
    let there = |present: bool| if present { "있음" } else { "없음" };
    let indexing = if d.indexing.running { d.indexing.paused.as_deref().unwrap_or("벡터를 채우는 중") } else { "쉬는 중" };
    [
        format!("소스: {}", if sources.is_empty() { "없음".to_owned() } else { sources.join(", ") }),
        format!("조각 {}개 · 의미 색인 {}개 가운데 벡터 {}개", d.chunks, d.dense_chunks, d.embedded_chunks),
        format!("모델: 임베딩 {} · 재순위 {}", there(d.embedding), there(d.rerank)),
        format!("색인: {indexing}"),
    ]
    .join("\n")
}

fn status() -> CommandDef {
    CommandDef::new("status", "색인의 지금 — 소스별 문서 수, 벡터를 채운 정도, 모델", "soguem knowledge status", |ctx: Rc<Ctx>| async move {
        let value = call_app(APP_OPERATIONS.knowledge_status, &value!({})).await?;
        emit(Renderable::new("knowledge-status", value, status_text), &ctx.out)
    })
    .examples(&["soguem knowledge status", "soguem knowledge status --format json"])
}

fn links() -> CommandDef {
    CommandDef::new(
        "links",
        "위키 쪽 하나의 나가는·들어오는 링크(rel 포함)와 링크 없이 가까운 쪽",
        "soguem knowledge links <id|경로|slug> [-n 5] [--frame-heading …] [--frame-head-type source] | --file <위키 파일>",
        |ctx: Rc<Ctx>| async move {
            let id = ctx.positional.first().filter(|id| !id.is_empty());
            let file = ctx.flags.str("file")?;
            if id.is_none() && file.is_none() {
                return Err(usage_error("쪽(id·경로·slug)이나 --file 을 주세요.", Some("soguem knowledge links concepts/rag.html")));
            }
            let file = match file {
                Some(file) => {
                    let cwd = match call_scope() {
                        Some(scope) => scope.cwd.clone(),
                        None => current_dir()?,
                    };
                    Some(Value::from(resolve_from(&cwd, &file)?))
                }
                None => None,
            };
            let args = given([
                ("id", id.map(|id| Value::from(id.as_str()))),
                ("file", file),
                ("k", number(ctx.out.limit)),
                ("frameHeadings", listed(&ctx, "frame-heading")?),
                ("frameHeadTypes", listed(&ctx, "frame-head-type")?),
            ]);
            let value = call_app(APP_OPERATIONS.knowledge_links, &args).await?;
            emit(Renderable::new("knowledge-links", value, links_text).whole(), &ctx.out)
        },
    )
    .details(
        "쪽을 쓰거나 고친 뒤 빠진 링크와 같은 내용을 다 풀어 쓴 다른 쪽을 본다. 가까운 쪽은 조각 코사인으로 세고 이미 이어진 쪽은 뺀다. \
         --file 은 색인 밖의 파일(worktree 에서 방금 쓴 쪽)을 그 자리에서 잘라 임베딩한다 — 들어오는 링크는 없다.",
    )
    .flags(vec![
        FlagSpec::string("file", "색인 밖의 위키 파일(마크다운·HTML)"),
        FlagSpec::list("frame-heading", "틀 절 이름(쉼표로) — 둘 다 틀 자리인 조각끼리는 견주지 않는다. 없으면 vault.json 의 것"),
        FlagSpec::list("frame-head-type", "머리 문단이 틀 자리인 쪽 갈래(쉼표로, 예: source)"),
    ])
    .examples(&[
        "soguem knowledge links concepts/rag.html",
        "soguem knowledge links wiki:wiki/concepts/rag.html -n 10",
        "soguem knowledge links --file ./wiki/concepts/new.html --format json",
    ])
    .tool(ToolFace {
        name: KNOWLEDGE_TOOL_NAMES.links.to_owned(),
        description: LINKS_DESCRIPTION.to_owned(),
        args: vec![
            ToolArg::new("id").description("search 결과의 id·vault 상대 경로(`wiki/concepts/x.html`)·slug"),
            ToolArg::new("file").flag("file").description("색인 밖의 위키 파일 절대 경로 — worktree 에서 방금 쓴 쪽"),
            ToolArg::new("k").flag("limit").description("가까운 쪽 수(기본 5)").schema(&between(1, 30)),
            ToolArg::new("frameHeadings").flag("frame-heading").description(FRAME_HEADINGS_DESCRIPTION),
            ToolArg::new("frameHeadTypes").flag("frame-head-type").description(FRAME_TYPES_DESCRIPTION),
        ],
    })
}

fn pairs() -> CommandDef {
    CommandDef::new(
        "pairs",
        "다른 문서의 조각끼리 뜻이 가까운 쌍 — 위키 점검의 겹치는 쪽·가까운 쪽 후보",
        "soguem knowledge pairs [--min 0.8] [--source wiki] [--frame-heading 한계,이어진 쪽] [--frame-head-type source] [--skip-heading …] [-n 500]",
        |ctx: Rc<Ctx>| async move {
            let args = given([
                ("min", number(ctx.flags.num("min")?)),
                ("source", ctx.flags.str("source")?.map(Value::from)),
                ("skipHeadings", listed(&ctx, "skip-heading")?),
                ("limit", number(ctx.out.limit)),
                ("perDocument", on(ctx.flags.bool("per-document")?)),
                ("frameHeadings", listed(&ctx, "frame-heading")?),
                ("frameHeadTypes", listed(&ctx, "frame-head-type")?),
            ]);
            let value = call_app_with(APP_OPERATIONS.knowledge_pairs, &args, None, Some(LONG_TIMEOUT_MS)).await?;
            let line = |pair: &AppKnowledgePair| {
                let (a, b) = (&pair.a, &pair.b);
                format!("{}  {} 「{}」 ↔ {} 「{}」", num::to_fixed(pair.score.0, 3), a.title, a.heading, b.title, b.heading)
            };
            let compact = |d: &Vec<AppKnowledgePair>| {
                if d.is_empty() { "문턱을 넘는 쌍이 없습니다.".to_owned() } else { d.iter().map(line).collect::<Vec<_>>().join("\n") }
            };
            emit(Renderable::new("knowledge-pairs", value, compact).summary(|d| format!("쌍 {}개", d.len())), &ctx.out)
        },
    )
    .details(
        "조각 코사인이 --min 이상인 쌍을 큰 순으로 낸다. 같은 문서 안의 쌍은 없다. --skip-heading 은 「문서 > 절」 의 마지막 이름이 그것인 조각을 견주지 않는다(틀이 같은 말을 쓰게 하는 절).",
    )
    .flags(vec![
        FlagSpec::number("min", "코사인 문턱 0~1").default_value("0.8"),
        FlagSpec::string("source", "소스").choices(KNOWLEDGE_SOURCES).default_value("wiki"),
        FlagSpec::list("skip-heading", "견주지 않을 절 이름(쉼표로) — 그 조각이 든 쌍은 전부 빠진다"),
        FlagSpec::list("frame-heading", "틀 절 이름(쉼표로) — 둘 다 틀 자리인 쌍만 뺀다. 없으면 vault.json 의 것"),
        FlagSpec::list("frame-head-type", "머리 문단이 틀 자리인 쪽 갈래(쉼표로, 예: source)"),
        FlagSpec::boolean("per-document", "문서 쌍마다 가장 가까운 조각 쌍 하나만 — 상한이 문서 쌍에 걸린다"),
    ])
    .examples(&[
        "soguem knowledge pairs --min 0.94 --format json",
        "soguem knowledge pairs --skip-heading 한계,근거의 한계,이어진 쪽",
        "soguem knowledge pairs --per-document -n 20000",
    ])
}

fn sync() -> CommandDef {
    CommandDef::new(
        "sync",
        "색인을 지금 맞춘다 — 방금 쓴 위키 쪽을 바로 찾게",
        "soguem knowledge sync [--source wiki] [--wait]",
        |ctx: Rc<Ctx>| async move {
            let wait = ctx.flags.bool("wait")?;
            let args = given([("sources", listed(&ctx, "source")?), ("wait", on(wait))]);
            let value = call_app_with(APP_OPERATIONS.knowledge_sync, &args, None, wait.then_some(LONG_TIMEOUT_MS)).await?;
            let compact = |d: &AppKnowledgeSync| {
                let synced = d.synced.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
                let pending = if d.pending_embeddings > 0 { format!(" · 벡터를 기다리는 조각 {}개", d.pending_embeddings) } else { String::new() };
                format!("맞췄습니다: {}{pending}", if synced.is_empty() { "없음" } else { &synced })
            };
            emit(Renderable::new("knowledge-sync", value, compact), &ctx.out)
        },
    )
    .details("서버는 vault 가 30초 조용해진 뒤에 저절로 맞춘다. 낱말 색인은 바로 들고 벡터는 뒤에서 채운다 — --wait 면 벡터까지(상한 2분) 기다린다.")
    .writes_app()
    .flags(vec![FlagSpec::list("source", "맞출 소스(쉼표로)").choices(KNOWLEDGE_SOURCES), FlagSpec::boolean("wait", "벡터를 다 채울 때까지 기다린다")])
    .examples(&["soguem knowledge sync", "soguem knowledge sync --source wiki --wait"])
}

#[derive(Clone, Default)]
pub struct KnowledgeMcpEnvironment {
    pub app_session: bool,
    pub transport: Option<AppTransport>,
}

struct KnowledgeStdioServer(KnowledgeMcpEnvironment);

impl StdioToolServer for KnowledgeStdioServer {
    fn name(&self) -> String {
        KNOWLEDGE_MCP_NAME.to_owned()
    }

    fn always_load(&self) -> bool {
        true
    }

    fn tools(&self) -> Result<Vec<McpToolDefinition>> {
        if self.0.app_session { Ok(Vec::new()) } else { tool_definitions(&knowledge_namespace()) }
    }

    fn instructions(&self) -> LocalFuture<Result<String>> {
        if self.0.app_session {
            return ready(Ok("soguem 서버가 띄운 세션이다. 지식 검색은 서버가 싣는 같은 이름의 도구(mcp__knowledge__search)를 쓴다.".to_owned()));
        }
        let transport = self.0.transport.clone();
        boxed(async move {
            let scope = CallScope { transport, ..CallScope::new(memory_io(MemoryIOInput::default()), true, &current_dir()?) };
            let status = with_call_scope(scope, call_app(APP_OPERATIONS.knowledge_status, &value!({}))).await;
            let status: Option<KnowledgeIndexStatus> = status.ok().and_then(|value| reply_of(&value).ok());
            let away = if status.is_none() { "\nsoguem 서버에 닿지 않으면 도구가 까닭과 길을 알린다." } else { "" };
            Ok(format!("{}{away}", knowledge_instructions(status.as_ref())))
        })
    }

    fn call(&self, name: &str, args: Map<String, Value>) -> LocalFuture<Result<ToolReply>> {
        let name = name.to_owned();
        let scope = InvokeScope { transport: self.0.transport.clone(), ..InvokeScope::default() };
        boxed(async move { call_tool(&knowledge_namespace(), &name, &args, scope).await })
    }
}

pub fn knowledge_stdio_server(environment: KnowledgeMcpEnvironment) -> Rc<dyn StdioToolServer> {
    Rc::new(KnowledgeStdioServer(environment))
}

fn mcp() -> CommandDef {
    CommandDef::new("mcp", "터미널의 Claude Code 세션이 붙는 지식 검색 MCP 서버(stdio)", "soguem knowledge mcp", |ctx: Rc<Ctx>| async move {
        let environment = KnowledgeMcpEnvironment { app_session: env_filled(SERVER_SESSION_ENV).is_some(), transport: None };
        serve_stdio(knowledge_stdio_server(environment).as_ref(), &ctx.io).await
    })
    .details(&format!(
        "어느 폴더에서 연 세션도 쓰게 사용자 범위로 한 번 등록한다: `claude mcp add --scope user {KNOWLEDGE_MCP_NAME} -- soguem knowledge mcp`(agy 는 `agy mcp add {KNOWLEDGE_MCP_NAME} -- soguem knowledge mcp`). \
         앱이 깔린 맥은 soguem 서버가 없을 때 한 번 등록해 둔다(rust/crates/soguem-server/src/terminal_mcp.rs). \
         도구는 search·get·links 이고 같은 이름의 커맨드를 그대로 돌린다(인자는 그 커맨드의 플래그다). soguem 서버에 묻고, 앱을 꺼도 서버는 남고, 내려가 있으면 깨운다. \
         서버가 띄운 세션에서는 도구를 내지 않는다 — 서버가 같은 이름의 도구를 프로세스 안에 싣는다."
    ))
    .examples(&["claude mcp add --scope user knowledge -- soguem knowledge mcp"])
}

pub fn knowledge_namespace() -> NamespaceDef {
    NamespaceDef {
        name: "knowledge".to_owned(),
        summary: "soguem 서버의 지식 검색 — 위키·미팅·지난 세션을 뜻으로 찾고, 위키의 링크·겹침을 본다. 터미널 세션용 MCP 서버도 낸다".to_owned(),
        commands: vec![search(), get(), status(), links(), pairs(), sync(), mcp()],
    }
}
