use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::rc::Rc;

use jskit::{Num, Result, Value, json, re, regex::RegexExt, text, value};

use crate::app::client::{call_app, reply_of};
use crate::app::gateway::wiki::{
    WIKI_OPERATIONS as OPS, WIKI_SETUP_GROUPS, WIKI_VAULT_FILE, WikiAddReply, WikiCheckReply, WikiHookAgentReply, WikiHookGitReply, WikiHookReply,
    WikiIndexReply, WikiLintReply, WikiPageHookEvent, WikiPageHookToolInput, WikiToolReply, WikiVerifyReply,
};
use crate::app::protocol::SESSION_GATE_AGENTS;
use crate::core::command::{CommandDef, Ctx, FlagSpec, NamespaceDef, absolute_path, given};
use crate::core::errors::{fs_error, read_error, usage_error};
use crate::core::json_text::parse_json;
use crate::core::output::{Renderable, emit};
use crate::core::paths::{cache_dir, current_dir, join_path, parent_dir, resolve_path};

fn vault_flag() -> FlagSpec {
    FlagSpec::string("vault", "vault 루트(vault.json 이 있는 폴더) — 없으면 지금 폴더에서 위로 찾는다")
}

fn vault_of(ctx: &Ctx) -> Result<Option<Value>> {
    ctx.flags.str("vault")?.map(|given| resolve_path(&given).map(Value::from)).transpose()
}

fn vault_root_of(start: &str) -> Result<Option<String>> {
    let mut at = resolve_path(start)?;
    loop {
        if Path::new(&join_path(&[&at, WIKI_VAULT_FILE])).exists() {
            return Ok(Some(at));
        }
        let up = parent_dir(&at);
        if up == at {
            return Ok(None);
        }
        at = up;
    }
}

fn rendered<'a>(label: &str, data: Value, text: &'a str) -> Renderable<'a, Value> {
    Renderable::new(label, data, move |_: &Value| text.to_owned())
}

fn entries(data: &Value) -> usize {
    data.as_array().map_or(0, Vec::len)
}

fn check() -> CommandDef {
    CommandDef::new(
        "check",
        "원본(raw/)·위키(wiki/) 규칙 검사 — 위반이 있으면 1 로 끝난다",
        "soguem wiki check [--no-git] [--vault <폴더>]",
        |ctx: Rc<Ctx>| async move {
            let args = given([("vault", vault_of(&ctx)?), ("git", Some(Value::Bool(ctx.flags.bool_or("git", true)?)))]);
            let data = call_app(OPS.check, &args).await?;
            let reply: WikiCheckReply = reply_of(&data)?;
            emit(rendered("wiki-check", data["problems"].clone(), &reply.rendered).summary(|d| format!("위반 {}건", entries(d))), &ctx.out)?;
            if !reply.problems.is_empty() {
                ctx.exit_code.set(Some(1));
            }
            Ok(())
        },
    )
    .details(
        "금지 확장자·크기 상한·장부와 디렉터리의 짝·커밋한 원본의 수정, 쪽의 자리·이름·허용 태그·class·필수 meta·rel·링크, 목록 쪽이 지금 쪽들과 같은지를 본다. \
         위반이 없어야 커밋한다.",
    )
    .flags(vec![vault_flag(), FlagSpec::boolean("no-git", "커밋한 원본의 수정·삭제 검사를 건너뛴다")])
    .examples(&["soguem wiki check", "soguem wiki check --no-git --format json"])
}

fn index() -> CommandDef {
    CommandDef::new(
        "index",
        "위키 목록 쪽(wiki/index.html)을 쪽들의 제목·설명으로 다시 만든다",
        "soguem wiki index [--vault <폴더>]",
        |ctx: Rc<Ctx>| async move {
            let written = call_app(OPS.index, &given([("vault", vault_of(&ctx)?)])).await?;
            emit(Renderable::new("wiki-index", written, |d: &WikiIndexReply| format!("{} 를 다시 만들었다 (쪽 {}개)", d.path, d.pages)), &ctx.out)
        },
    )
    .details("손으로 고치지 않는다 — check 가 지금 쪽 목록과 견준다. 쪽을 더하거나 제목·설명·고친 날을 바꾼 뒤 부른다.")
    .flags(vec![vault_flag()])
    .examples(&["soguem wiki index"])
}

fn verify() -> CommandDef {
    CommandDef::new(
        "verify",
        "위키 쪽을 쓴 뒤의 검증 — 규칙·짜임(있어야 하는 절·제목·근거 링크)·원본 대조(수치·인용이 근거에 있는지)",
        "soguem wiki verify [<쪽>…] [--all] [--vault <폴더>]",
        |ctx: Rc<Ctx>| async move {
            let pages = ctx.positional.iter().map(|page| resolve_path(page)).collect::<Result<Vec<_>>>()?;
            let all = ctx.flags.bool("all")?;
            let args = given([
                ("vault", vault_of(&ctx)?),
                ("all", all.then_some(Value::Bool(true))),
                ("pages", (!all && !pages.is_empty()).then(|| Value::from(pages))),
            ]);
            let data = call_app(OPS.verify, &args).await?;
            let reply: WikiVerifyReply = reply_of(&data)?;
            if reply.pages == 0 {
                return emit(rendered("wiki-verify", value!([]), &reply.rendered), &ctx.out);
            }
            let summary = |d: &Value| format!("쪽 {}개 · 찾은 것 {}개", reply.pages, entries(d));
            emit(rendered("wiki-verify", data["findings"].clone(), &reply.rendered).summary(summary), &ctx.out)?;
            if reply.findings.iter().any(|finding| finding.level == "error") {
                ctx.exit_code.set(Some(1));
            }
            Ok(())
        },
    )
    .details(
        "쪽을 주지 않으면 HEAD 와 달라진 위키 쪽을 본다. 규칙 위반은 error(1 로 끝난다), 짜임·원본은 판정할 후보(warn)다. \
         파일을 고치지 않는다. 말투는 보지 않는다 — 앱 설정의 말투 스킬(soguem voice)이 맡는다.",
    )
    .flags(vec![vault_flag(), FlagSpec::boolean("all", "위키 쪽 전부")])
    .examples(&["soguem wiki verify", "soguem wiki verify wiki/concepts/rag.html --format json", "soguem wiki verify --all"])
}

fn lint() -> CommandDef {
    CommandDef::new(
        "lint",
        "사람이 판단할 점검 후보 — 들어오는 링크 없는 쪽·source 쪽 없는 원본·링크 없는 제목 언급·한쪽 contradicts·같은 제목·겹치는 쪽·가까운 쪽",
        "soguem wiki lint [--top 20] [--vault <폴더>]",
        |ctx: Rc<Ctx>| async move {
            let top = Num::from(ctx.flags.num("top")?.unwrap_or(20.0));
            let data = call_app(OPS.lint, &given([("vault", vault_of(&ctx)?), ("top", Some(json::to_value(top)))])).await?;
            let reply: WikiLintReply = reply_of(&data)?;
            emit(rendered("wiki-lint", data["report"].clone(), &reply.rendered).whole(), &ctx.out)
        },
    )
    .details(
        "위반이 아니라 후보라서 늘 0 으로 끝난다. 겹치는 쪽·가까운 쪽은 서버의 지식 검색에 위키를 지금 맞추게 한 뒤(벡터까지) 묻는다 — \
         지식 검색이 없으면(온보딩 전) 그 둘만 비우고 까닭을 「주의」로 적는다. 문턱·틀 절은 vault.json 의 wiki.lint·wiki.frame 이다.",
    )
    .flags(vec![vault_flag(), FlagSpec::number("top", "이어지지 않은 가까운 쪽을 몇 쌍까지 보일지").default_value("20")])
    .examples(&["soguem wiki lint", "soguem wiki lint --top 50 --format json"])
}

fn read_rename(file: &str) -> Result<Value> {
    let bytes = std::fs::read(file).map_err(|error| read_error(&error, file))?;
    parse_json(&String::from_utf8_lossy(&bytes))
}

fn add() -> CommandDef {
    CommandDef::new(
        "add",
        "원본 하나를 바꿔 raw/<YYYYMMDD>-<slug>/ 에 넣고 장부(raw/manifest.jsonl)에 한 줄을 더한다",
        "soguem wiki add <파일|디렉터리|http(s) 주소> [--slug <slug>] [--origin <다시 구할 곳>] [--ocr] [--rename <JSON 파일>] [--vault <폴더>]",
        |ctx: Rc<Ctx>| async move {
            let Some(source) = ctx.positional.first().filter(|source| !source.is_empty()) else {
                return Err(usage_error("넣을 원본(파일·디렉터리·주소)을 주세요.", Some("soguem wiki add ~/Downloads/paper.pdf --slug rrf")));
            };
            let rename = ctx.flags.str("rename")?.map(|file| read_rename(&file)).transpose()?;
            let args = given([
                ("vault", vault_of(&ctx)?),
                ("source", Some(Value::from(if re!(r"(?i)^https?://").test(source) { source.clone() } else { absolute_path(source)? }))),
                ("slug", ctx.flags.str("slug")?.map(Value::from)),
                ("origin", ctx.flags.str("origin")?.map(Value::from)),
                ("ocr", Some(Value::Bool(ctx.flags.bool("ocr")?))),
                ("rename", rename),
            ]);
            let data = call_app(OPS.add, &args).await?;
            let reply: WikiAddReply = reply_of(&data)?;
            emit(rendered("wiki-add", data["result"].clone(), &reply.rendered), &ctx.out)
        },
    )
    .details(
        "PDF·슬라이드는 추출(PaddleOCR-VL), 음성·영상은 전사(TinyASR), docx 는 pandoc, 엑셀 등은 LibreOffice, 그림은 webp 로 줄이고, \
         글은 그대로, 디렉터리는 이미 바뀐 묶음을 옮긴다. 웹 주소는 본문만 HTML 로 남기고 GitHub 레포는 README 원문을 받는다. \
         원래 파일은 남기지 않고 sha256·크기·다시 구할 곳만 적는다. 결과가 원본 규칙을 어기면 넣지 않는다. 다음은 source 쪽을 쓰고 wiki index → wiki check 다.",
    )
    .flags(vec![
        vault_flag(),
        FlagSpec::string("slug", "raw/<날짜>-<slug>. 파일 이름이 한글이면 꼭 준다"),
        FlagSpec::string("origin", "다시 구할 곳 — 기본은 파일의 절대 경로나 주소"),
        FlagSpec::boolean("ocr", "그림을 줄이기 전에 추출로 글자를 뽑는다"),
        FlagSpec::string(
            "rename",
            "디렉터리 안 이름 줄기를 바꾸는 JSON 파일 {\"옛 줄기\": \"새 줄기\"} — X.md·X_imgs/ 가 함께 바뀌고, 글 안에서는 링크·그림 경로(](…)·src·href 의 대상과 X_imgs/)만 고쳐 본문 낱말은 그대로 둔다",
        ),
    ])
    .examples(&[
        "soguem wiki add ~/Downloads/paper.pdf --slug rrf",
        "soguem wiki add https://github.com/owner/repo",
        "soguem wiki add ./w03 --slug lecture-w03 --rename names.json",
    ])
}

fn end_with(ctx: &Ctx, code: i64) {
    if code != 0 {
        ctx.exit_code.set(Some(code as i32));
    }
}

fn pass_tool(name: &str, operation: &'static str, summary: &str, usage: &str, details: &str, examples: &'static [&'static str]) -> CommandDef {
    CommandDef::new(name, summary, usage, move |ctx: Rc<Ctx>| async move {
        if ctx.positional.is_empty() {
            return Err(usage_error("넘길 파일을 주세요.", Some(examples[0])));
        }
        let reply: WikiToolReply = reply_of(&call_app(operation, &value!({ "args": ctx.positional })).await?)?;
        if !reply.stdout.is_empty() {
            ctx.io.stdout(&reply.stdout);
        }
        end_with(&ctx, reply.code);
        Ok(())
    })
    .details(details)
    .examples(examples)
    .passthrough()
}

fn extract() -> CommandDef {
    pass_tool(
        "extract",
        OPS.extract,
        "PDF·PPTX·DOCX·이미지 → Markdown + 블록 JSON + 그림 폴더(PaddleOCR-VL, 이 맥에서만 돈다)",
        "soguem wiki extract <파일…> --out-dir <곳> [--name …] [--pages 1-5,8] [--scale 2.8] [--overwrite]",
        "원본을 넣지 않고 결과만 볼 때 쓴다(원본을 넣을 때는 add 가 부른다). 인자는 스크립트로 그대로 간다. 환경·모델을 아직 갖추지 않았으면 첫 실행이 받느라 몇 분 걸린다 — 미리 갖추려면 wiki setup.",
        &["soguem wiki extract slides.pptx --out-dir ./out", "soguem wiki extract scan.pdf --out-dir ./out --pages 1-3 --scale 2.8"],
    )
}

fn transcribe() -> CommandDef {
    pass_tool(
        "transcribe",
        OPS.transcribe,
        "음성·영상 → 시각이 붙은 전사본 <이름>-전사.md(TinyASR, 빈 구간 다시 전사·커버리지 검사)",
        "soguem wiki transcribe <파일…> --out-dir <곳> [--name …] [--prompt 고유명사] [--lang ko] [--overwrite]",
        "원본을 넣지 않고 결과만 볼 때 쓴다(원본을 넣을 때는 add 가 부른다). 인자는 스크립트로 그대로 간다. --prompt 에 고유명사·전문용어를 쉼표로 나열하면 그 낱말을 더 잘 알아듣는다. ffmpeg·ffprobe 가 있어야 한다.",
        &["soguem wiki transcribe lecture.mp4 --out-dir ./w01 --prompt '컨테이너, 쿠버네티스'"],
    )
}

fn setup() -> CommandDef {
    CommandDef::new(
        "setup",
        "add·extract·transcribe 의 파이썬 환경과 모델(OCR·전사)을 미리 갖추고 바깥 명령(LibreOffice·pandoc·poppler·ffmpeg)이 있는지 본다",
        "soguem wiki setup [--only extract,transcribe,web]",
        |ctx: Rc<Ctx>| async move {
            let only = ctx.flags.choices("only", WIKI_SETUP_GROUPS)?;
            let reply = call_app(OPS.setup, &given([("only", only.map(Value::from))])).await?;
            emit(Renderable::new("wiki-setup", reply["lines"].clone(), |d: &Vec<String>| d.join("\n")), &ctx.out)
        },
    )
    .details("uv 가 스크립트마다 lock 대로 전용 환경을 만들고(처음엔 몇 분 — 추출 1GB·VLM 서버 800MB 남짓) OCR 모델(약 900MB)·전사 모델(약 40MB)을 받는다. 이미 갖췄으면 바로 끝난다. 위키를 켠 앱은 뜰 때 빠진 것을 스스로 갖춘다.")
    .flags(vec![FlagSpec::list("only", "갖출 도구(쉼표로) — 없으면 전부").choices(WIKI_SETUP_GROUPS)])
    .examples(&["soguem wiki setup", "soguem wiki setup --only transcribe"])
}

fn hook() -> CommandDef {
    CommandDef::new(
        "hook",
        "knowledge 팩의 훅 — page(쪽을 쓴 직후 검증)·git(vault 의 커밋 전 검사를 깐다)·report(미뤄 둔 검증 글을 싣는다)",
        "soguem wiki hook page --stdin [--agent <에이전트>] | soguem wiki hook git [--stdin] [--vault <폴더>] | soguem wiki hook report --stdin --agent <에이전트> --key <대화>",
        |ctx: Rc<Ctx>| async move { run_hook(&ctx).await },
    )
    .details(
        &[
            "page 는 PostToolUse 훅이다. stdin 의 훅 입력에서 고친 파일을 읽어, vault 의 위키 쪽이면 verify(규칙·짜임·원본)를 돌린다.",
            "앞서 알린 것은 개수로만 적고 새로 생긴 것만 보인다. 새 규칙 위반이 있으면 stderr 에 적고 2 로 끝난다(Claude 가 읽는다), 그 밖에는 additionalContext 로 알린다.",
            "git 은 SessionStart 훅이다. 세션의 폴더가 vault 면 그 git 공용 폴더의 hooks/pre-commit 에 soguem wiki check 를 깐다(worktree 가 함께 쓴다).",
            "core.hooksPath 가 없어진 폴더를 가리키면 그 설정을 걷고, 사람이 깐 훅·다른 훅 폴더는 건드리지 않는다. 손으로 부르면 결과를 보인다.",
            "vault 밖이면 둘 다 아무것도 하지 않고 0 으로 끝난다.",
            "--agent 를 주면 그 에이전트의 훅 입력으로 읽고 그 에이전트의 훅 출력으로 답한다(주지 않으면 Claude Code 다). 고친 직후의 훅이 글을 싣지 못하는",
            "에이전트는 글을 캐시 폴더에 미뤄 두고, 다음 모델 호출 앞의 훅이 report 로 싣는다(--key 는 그 대화의 id — 팩의 훅 스크립트가 준다).",
        ]
        .join("\n"),
    )
    .flags(vec![
        vault_flag(),
        FlagSpec::boolean("stdin", "훅 입력(JSON)을 stdin 에서 읽는다"),
        FlagSpec::string("agent", "훅을 부른 에이전트 — 주지 않으면 Claude Code 의 훅 입력으로 읽는다").choices(SESSION_GATE_AGENTS),
        FlagSpec::string("key", "report — 미뤄 둔 글을 찾을 대화의 id"),
    ])
    .examples(&["soguem wiki hook page --stdin", "soguem wiki hook git"])
}

async fn read_event(ctx: &Ctx) -> Option<Value> {
    let parsed = json::parse(&ctx.io.stdin().await.ok()?)?;
    Some(if parsed.is_object() || parsed.is_array() { parsed } else { value!({}) })
}

async fn run_hook(ctx: &Ctx) -> Result<()> {
    let kind = ctx.positional.first().map(String::as_str).unwrap_or_default();
    if !["page", "git", "report"].contains(&kind) {
        return Err(usage_error("page·git·report 가운데 하나를 주세요.", Some("soguem wiki hook page --stdin")));
    }
    let agent = ctx.flags.str("agent")?;
    let stdin = ctx.flags.bool("stdin")?;
    let event = if stdin {
        let Some(event) = read_event(ctx).await else { return Ok(()) };
        event
    } else {
        value!({})
    };
    match (kind, agent) {
        ("report", None) => Err(usage_error("report 는 --agent 가 있어야 합니다.", Some("soguem wiki hook report --stdin --agent agy --key <대화>"))),
        ("report", Some(agent)) => {
            let text = take_deferred(&ctx.flags.str("key")?.unwrap_or_default())?;
            let args =
                given([("agent", Some(Value::from(agent))), ("event", Some(Value::from("report"))), ("payload", Some(event)), ("text", text.map(Value::from))]);
            let reply: WikiHookReply = reply_of(&call_app(OPS.hook_agent, &args).await?)?;
            write_hook_reply(ctx, &reply);
            Ok(())
        }
        ("page", Some(agent)) => {
            if !touches_vault(&event, 0) {
                return Ok(());
            }
            let data = call_app(OPS.hook_agent, &value!({ "agent": agent, "event": "page", "payload": event })).await?;
            if let Some(defer) = reply_of::<WikiHookAgentReply>(&data)?.defer {
                defer_note(&defer.key, &defer.text)?;
            }
            write_hook_reply(ctx, &reply_of(&data)?);
            Ok(())
        }
        ("page", None) => {
            let Some(event) = page_hook_event(&event)? else { return Ok(()) };
            let reply: WikiHookReply = reply_of(&call_app(OPS.hook_page, &value!({ "event": event })).await?)?;
            write_hook_reply(ctx, &reply);
            Ok(())
        }
        _ => run_git_hook(ctx, &event, stdin).await,
    }
}

async fn run_git_hook(ctx: &Ctx, event: &Value, stdin: bool) -> Result<()> {
    let given = ctx.flags.str("vault")?.or_else(|| event.get("cwd").and_then(Value::as_str).map(str::to_owned));
    let start = match given {
        Some(given) => resolve_path(&given)?,
        None => current_dir()?,
    };
    if stdin && vault_root_of(&start)?.is_none() {
        return Ok(());
    }
    let result = call_app(OPS.hook_git, &value!({ "start": start })).await?;
    if stdin {
        return Ok(());
    }
    let compact = |d: &WikiHookGitReply| [Some(d.state.to_string()), d.path.clone(), d.note.clone()].into_iter().flatten().collect::<Vec<_>>().join("  ");
    emit(Renderable::new("wiki-hook", result, compact), &ctx.out)
}

fn write_hook_reply(ctx: &Ctx, reply: &WikiHookReply) {
    if let Some(stdout) = &reply.stdout {
        ctx.io.stdout(stdout);
    }
    if let Some(stderr) = &reply.stderr {
        ctx.io.stderr(stderr);
    }
    end_with(ctx, reply.code);
}

fn deferred_file(key: &str) -> Result<Option<String>> {
    let safe: String = key.chars().filter(|unit| unit.is_ascii_alphanumeric() || matches!(unit, '_' | '-')).collect();
    if safe.is_empty() {
        return Ok(None);
    }
    Ok(Some(join_path(&[&cache_dir()?, "wiki-hook", &format!("{safe}.txt")])))
}

fn defer_note(key: &str, text: &str) -> Result<()> {
    let Some(file) = deferred_file(key)? else { return Ok(()) };
    let folder = parent_dir(&file);
    std::fs::create_dir_all(&folder).map_err(|error| fs_error(&error, "mkdir", &folder))?;
    let mut notes = OpenOptions::new().append(true).create(true).open(&file).map_err(|error| fs_error(&error, "open", &file))?;
    notes.write_all(format!("{text}\n\n").as_bytes()).map_err(|error| fs_error(&error, "write", &file))
}

fn take_deferred(key: &str) -> Result<Option<String>> {
    let Some(file) = deferred_file(key)? else { return Ok(None) };
    let Ok(bytes) = std::fs::read(&file) else { return Ok(None) };
    if std::fs::remove_file(&file).is_err_and(|error| error.kind() != ErrorKind::NotFound) {
        return Ok(None);
    }
    let read = String::from_utf8_lossy(&bytes);
    Ok(Some(text::trim(&read).to_owned()).filter(|text| !text.is_empty()))
}

fn real_path(path: &str) -> Option<String> {
    Some(std::fs::canonicalize(path).ok()?.to_string_lossy().into_owned())
}

fn in_vault(path: &str) -> bool {
    matches!(vault_root_of(&parent_dir(path)), Ok(Some(_)))
}

fn touches_vault(value: &Value, depth: usize) -> bool {
    match value {
        Value::String(path) => {
            path.starts_with('/')
                && text::len(path) <= 4096
                && !path.contains('\n')
                && std::fs::metadata(path).is_ok_and(|found| found.is_file())
                && real_path(path).is_some_and(|path| in_vault(&path))
        }
        Value::Array(entries) if depth < 4 => entries.iter().any(|entry| touches_vault(entry, depth + 1)),
        Value::Object(entries) if depth < 4 => entries.values().any(|entry| touches_vault(entry, depth + 1)),
        _ => false,
    }
}

fn page_hook_event(event: &Value) -> Result<Option<WikiPageHookEvent>> {
    let given = event.get("tool_input").and_then(|input| input.get("file_path")).and_then(Value::as_str).filter(|given| !given.is_empty());
    let Some(given) = given else { return Ok(None) };
    let Some(path) = real_path(&resolve_path(given)?).filter(|path| in_vault(path)) else { return Ok(None) };
    let field = |key: &str| event.get(key).and_then(Value::as_str).map(str::to_owned);
    Ok(Some(WikiPageHookEvent {
        session_id: field("session_id"),
        agent_id: field("agent_id"),
        tool_input: Some(WikiPageHookToolInput { file_path: Some(path) }),
    }))
}

pub fn wiki_namespace() -> NamespaceDef {
    NamespaceDef {
        name: "wiki".to_owned(),
        summary: "vault(원본·HTML 위키)의 쓰기 도구 — 규칙 검사·목록·쪽 검증·점검·원본 넣기·추출·전사·훅·업무 기록 수집".to_owned(),
        commands: vec![check(), index(), verify(), lint(), add(), extract(), transcribe(), setup(), hook()],
    }
}
