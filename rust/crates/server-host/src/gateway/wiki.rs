use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::LazyLock;

use agent_drivers::{AgentHookNote, AgentKind};
use jskit::regex::{Regex, RegexExt, js};
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, Value};
use serde::Deserialize;
use server_data::{
    AddOptions, CheckOptions, Ingest, LintKnowledge, LintOptions, PageHookNote, PageHookOptions, PythonTool, ToolRunOptions, ToolWrite, Vault, Verifier,
    WikiPrepareOptions, caller_directory, check_vault, ensure_git_hook, from_caller, knowledge_pairs, line_splitter, lint_text, lint_vault, open_vault,
    page_hook, page_hook_note, prepare_wiki_tools, problem_text, relative_path, stream_tool, sys, tools_folder, user_tool_path, verify_text, write_index,
};
use server_engine::{server_agents, which_executable};
use shared_base::error_message;
use shared_protocol::{CliCall, UsageError, WtError};
use soguem_tools::{
    AppKnowledgePair, AppKnowledgeSync, KnowledgePairsArgs, KnowledgeSyncArgs, WIKI_OPERATIONS as OPS, WIKI_SETUP_GROUPS, WikiAddArgs, WikiAddReply,
    WikiCheckArgs, WikiCheckReply, WikiHookAgentDefer, WikiHookAgentEvent, WikiHookAgentReply, WikiHookGitArgs, WikiHookPageArgs, WikiIndexReply, WikiLintArgs,
    WikiLintReply, WikiPageHookEvent, WikiPageHookToolInput, WikiSetupArgs, WikiSetupReply, WikiToolArgs, WikiToolReply, WikiVaultArgs, WikiVerifyArgs,
    WikiVerifyReply,
};
use zodlite::{array, boolean, enumeration, number, object, record, shape, string, unknown};

use super::gateway::Gateway;
use crate::host::app_host::AppHost;
use crate::host::seams::KnowledgeSeam;

const KNOWLEDGE_MODULE: &str = "knowledge";

const EXTERNAL: [(&str, &str); 4] = [
    ("/Applications/LibreOffice.app/Contents/MacOS/soffice", "LibreOffice — 슬라이드·오피스 파일을 PDF·HTML 로 (brew install --cask libreoffice)"),
    ("pandoc", "pandoc — docx 를 HTML 로 (brew install pandoc)"),
    ("pdftotext", "poppler — 슬라이드 PDF 의 한글 폰트 확인 (brew install poppler)"),
    ("ffmpeg", "ffmpeg — 전사의 길이 측정·빈 구간 자르기 (brew install ffmpeg)"),
];

const DEFAULT_LINT_TOP: i64 = 20;

#[derive(Deserialize)]
struct HookAgentArgs {
    agent: AgentKind,
    event: WikiHookAgentEvent,
    #[serde(default)]
    payload: Value,
    text: Option<String>,
}

fn vault_of(given: Option<&str>) -> Result<Vault> {
    open_vault(given, &caller_directory())
}

pub fn register(gateway: &Gateway, host: &Rc<AppHost>, _packs_root: &str) -> Result<()> {
    let vault = || string().optional();

    gateway.op(OPS.check, object(shape! { "vault": vault(), "git": boolean().optional() }), async |args: WikiCheckArgs, _: CliCall| {
        let problems = check_vault(&vault_of(args.vault.as_deref())?, CheckOptions { git: Some(args.git != Some(false)) });
        let summary = if problems.is_empty() { "위반 없음".to_owned() } else { format!("위반 {}건", problems.len()) };
        let rendered = problems.iter().map(problem_text).chain([summary]).collect::<Vec<_>>().join("\n");
        Ok(WikiCheckReply { problems, rendered })
    })?;

    gateway.op(OPS.index, object(shape! { "vault": vault() }), async |args: WikiVaultArgs, _: CliCall| {
        let vault = vault_of(args.vault.as_deref())?;
        let written = write_index(&vault)?;
        Ok(WikiIndexReply { path: relative_path(&vault, &written.path), pages: written.pages })
    })?;

    let verify = object(shape! { "vault": vault(), "pages": array(string()).optional(), "all": boolean().optional() });
    gateway.op(OPS.verify, verify, async |args: WikiVerifyArgs, _: CliCall| verify_pages(&args))?;

    let own = Rc::downgrade(host);
    gateway.op(OPS.lint, object(shape! { "vault": vault(), "top": number().optional() }), async move |args: WikiLintArgs, _: CliCall| {
        let vault = vault_of(args.vault.as_deref())?;
        let top = args.top.map_or(DEFAULT_LINT_TOP, |top| top.0 as i64);
        let pairs = knowledge_pairs(&vault, Rc::new(HostKnowledge(own.clone())));
        let report = lint_vault(&vault, LintOptions { pairs, top: Some(top) }).await;
        let rendered = lint_text(&vault, &report, top);
        Ok(WikiLintReply { report, rendered })
    })?;

    let add = object(shape! {
        "vault": vault(), "source": string(), "slug": string().optional(), "origin": string().optional(), "ocr": boolean().optional(),
        "rename": record(string()).optional(),
    });
    gateway.op(OPS.add, add, async |args: WikiAddArgs, call: CliCall| add_source(args, call).await)?;

    let tool_args = object(shape! { "args": array(string()) });
    gateway.op(OPS.extract, tool_args.clone(), async |args: WikiToolArgs, call: CliCall| pass_tool(PythonTool::DocExtract, &args.args, &call).await)?;
    gateway.op(OPS.transcribe, tool_args, async |args: WikiToolArgs, call: CliCall| pass_tool(PythonTool::Transcribe, &args.args, &call).await)?;

    let setup = object(shape! { "only": array(enumeration(WIKI_SETUP_GROUPS)).optional() });
    gateway.op(OPS.setup, setup, async |args: WikiSetupArgs, call: CliCall| prepare(args, &call).await)?;

    let tool_input = object(shape! { "file_path": string().optional() });
    let event = object(shape! { "session_id": string().optional(), "agent_id": string().optional(), "tool_input": tool_input.optional() });
    gateway
        .op(OPS.hook_page, object(shape! { "event": event }), async |args: WikiHookPageArgs, _: CliCall| page_hook(&args.event, &PageHookOptions::default()))?;

    let hook_agent = object(shape! {
        "agent": enumeration(AgentKind::ALL), "event": enumeration(WikiHookAgentEvent::ALL), "payload": unknown(), "text": string().optional(),
    });
    gateway.op(OPS.hook_agent, hook_agent, async |args: HookAgentArgs, _: CliCall| hook_for_agent(&args))?;

    gateway.op(OPS.hook_git, object(shape! { "start": string() }), async |args: WikiHookGitArgs, _: CliCall| ensure_git_hook(&from_caller(&args.start)))
}

fn verify_pages(args: &WikiVerifyArgs) -> Result<WikiVerifyReply> {
    let vault = vault_of(args.vault.as_deref())?;
    let verifier = Verifier::new(&vault, None);
    let pages = if args.all == Some(true) {
        verifier.all_pages()
    } else if let Some(given) = args.pages.as_ref().filter(|pages| !pages.is_empty()) {
        let pages: Vec<String> = given.iter().map(|page| from_caller(page)).collect();
        let bad: Vec<&str> = pages.iter().filter(|page| !(sys::exists(page) && verifier.is_page(page))).map(String::as_str).collect();
        if !bad.is_empty() {
            let hint = format!("쪽은 {}/<갈래 폴더>/<slug>.html 입니다.", vault.rules.wiki.dir);
            return Err(UsageError::new(format!("위키 쪽이 아닙니다: {}", bad.join(" ")), Some(&hint)).into());
        }
        pages
    } else {
        verifier.changed_pages()
    };
    if pages.is_empty() {
        return Ok(WikiVerifyReply { rendered: "검증할 쪽이 없다 (HEAD 와 달라진 위키 쪽이 없다)".to_owned(), ..WikiVerifyReply::default() });
    }
    let findings = verifier.findings(&pages)?;
    let rendered = verify_text(&vault, &pages, &findings);
    Ok(WikiVerifyReply { pages: pages.len() as i64, findings, rendered })
}

async fn add_source(args: WikiAddArgs, call: CliCall) -> Result<WikiAddReply> {
    static WEB: LazyLock<Regex> = LazyLock::new(|| js(r"^https?:\/\/", "i"));
    let vault = vault_of(args.vault.as_deref())?;
    let source = if WEB.test(&args.source) || args.source.starts_with('~') { args.source } else { from_caller(&args.source) };
    let options =
        AddOptions { slug: args.slug, origin: args.origin, ocr: Some(args.ocr == Some(true)), rename: args.rename, today: None, signal: Some(call.signal) };
    let added = async { Ingest::new(&vault)?.add(&source, options).await }.await;
    let result = added.map_err(|error| WtError::new(format!("넣지 못했다: {}", error_message(error)), None))?;
    let raw = vault.rules.raw.as_ref().map(|raw| raw.dir.as_str()).unwrap_or_default();
    let field = |name: &str| result.record.get(name).and_then(Value::as_str).unwrap_or("undefined");
    let rendered = [format!("{raw}/{} ({}, {})", result.item, field("kind"), field("via"))]
        .into_iter()
        .chain(result.files.iter().map(|file| format!("  {file}")))
        .chain(result.notes.iter().map(|note| format!("  주의: {note}")))
        .chain(["다음: source 쪽을 쓰고 soguem wiki index → soguem wiki check".to_owned()])
        .collect::<Vec<_>>()
        .join("\n");
    Ok(WikiAddReply { result, rendered })
}

async fn prepare(args: WikiSetupArgs, call: &CliCall) -> Result<WikiSetupReply> {
    let groups = args.only.filter(|only| !only.is_empty()).unwrap_or_else(|| WIKI_SETUP_GROUPS.to_vec());
    let mut lines = vec![format!("스크립트 {}", tools_folder()?)];
    let log = call.log.clone();
    let options = WikiPrepareOptions { step: Some(Rc::new(move |step| log(&format!("▸ {}", step.label)))), signal: Some(call.signal.clone()), run: None };
    let done = prepare_wiki_tools(Some(&groups), options).await?;
    lines.extend(done.iter().map(|step| format!("{}  {} 갖춤", step.tool, step.label)));
    let path = user_tool_path(None);
    for (command, what) in EXTERNAL {
        let found = if command.starts_with('/') { sys::exists(command) } else { which_executable(command, &path).is_some() };
        lines.push(format!("{}  {what}", if found { "있음" } else { "없음" }));
    }
    Ok(WikiSetupReply { lines })
}

fn hook_for_agent(args: &HookAgentArgs) -> Result<WikiHookAgentReply> {
    let agents = server_agents(None);
    let definition = agents.get(args.agent)?;
    let Some(dialect) = definition.hooks() else { return Ok(WikiHookAgentReply::default()) };
    let reply = |reply: agent_drivers::AgentHookReply, defer| WikiHookAgentReply { code: reply.code.into(), stdout: reply.stdout, stderr: reply.stderr, defer };
    if args.event == WikiHookAgentEvent::Report {
        return Ok(reply(dialect.inject(args.text.as_deref()), None));
    }
    let Some(edit) = dialect.edit(&args.payload) else { return Ok(reply(dialect.after_edit(None), None)) };
    let key: String =
        edit.conversation.iter().flat_map(|conversation| conversation.chars()).filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-')).collect();
    let event = WikiPageHookEvent {
        session_id: edit.conversation,
        agent_id: edit.subagent,
        tool_input: Some(WikiPageHookToolInput { file_path: Some(from_caller(&edit.path)) }),
    };
    let note = page_hook_note(&event, &PageHookOptions::default())?.map(|PageHookNote { text, blocking }| AgentHookNote { text, blocking });
    let answer = dialect.after_edit(note.as_ref());
    let defer = note.filter(|_| answer.deferred == Some(true) && !key.is_empty()).map(|note| WikiHookAgentDefer { key, text: note.text });
    Ok(reply(answer, defer))
}

async fn pass_tool(tool: PythonTool, args: &[String], call: &CliCall) -> Result<WikiToolReply> {
    let stdout = Rc::new(RefCell::new(String::new()));
    let lines = Rc::new(line_splitter(call.log.clone()));
    let (written, told) = (stdout.clone(), lines.clone());
    let write = ToolWrite { stdout: Rc::new(move |text| written.borrow_mut().push_str(text)), stderr: Rc::new(move |text| told.write(text)) };
    let code = stream_tool(tool, args, write, ToolRunOptions { cwd: Some(caller_directory()), signal: Some(call.signal.clone()) }).await?;
    lines.flush();
    Ok(WikiToolReply { code, stdout: stdout.take() })
}

struct HostKnowledge(Weak<AppHost>);

impl HostKnowledge {
    fn module(&self) -> Result<Rc<dyn KnowledgeSeam>> {
        let found = self.0.upgrade().and_then(|host| host.module::<dyn KnowledgeSeam>(KNOWLEDGE_MODULE));
        found.ok_or_else(|| WtError::new("soguem 서버에 지식 검색이 아직 없다(온보딩 전)", None).into())
    }
}

impl LintKnowledge for HostKnowledge {
    fn sync(&self, args: KnowledgeSyncArgs) -> LocalFuture<Result<AppKnowledgeSync>> {
        self.module().map_or_else(|error| ready(Err(error)), |knowledge| knowledge.sync_now(args))
    }

    fn pairs(&self, args: KnowledgePairsArgs) -> LocalFuture<Result<Vec<AppKnowledgePair>>> {
        self.module().map_or_else(|error| ready(Err(error)), |knowledge| knowledge.pairs(args))
    }
}
