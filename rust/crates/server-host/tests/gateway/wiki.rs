use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{Value, json};
use server_data::{open_vault, sys, write_index};
use shared_content::wiki::VAULT_RULES_FILE;
use soguem_tools::core::io::MemoryIOInput;
use soguem_tools::{WIKI_OPERATIONS, WIKI_VAULT_FILE};

use super::cli::{Outcome, patch_env, run_cli, sandbox, stdin};
use super::support::run;
use super::{Folder, InProcess, executable, now, packs_root, repo};

const PAGE: &str = r#"<!doctype html>
<html lang="ko">
<head>
<meta charset="utf-8">
<title>{title}</title>
<meta name="description" content="한 줄 요약">
<meta name="kb:type" content="{type}">
<meta name="kb:created" content="2026-10-26">
<meta name="kb:updated" content="2026-10-26">
{extra}
<link rel="stylesheet" href="../kb.css">
</head>
<body>
<article>
<h1>{title}</h1>
<p>{body}</p>
</article>
</body>
</html>
"#;

fn page(title: &str, kind: &str, extra: &str, body: &str) -> String {
    PAGE.replace("{title}", title).replacen("{type}", kind, 1).replacen("{extra}", extra, 1).replacen("{body}", body, 1)
}

fn make_vault() -> Folder {
    let folder = Folder::new("wiki-vault-");
    let fixture = repo().join("rust/crates/server-host/tests/gateway/fixtures/wiki/vault.json");
    folder.write(&["vault.json"], &fs::read_to_string(fixture).unwrap());
    folder.write(&["raw", "20261026-sample", "sample.md"], "# 원본\n");
    let record = json!({
        "item": "20261026-sample", "added": "2026-10-26", "origin": "https://example.com/a.pdf",
        "kind": "pdf", "via": "doc-extract", "original_sha256": "0".repeat(64), "original_bytes": 10,
    });
    folder.write(&["raw", "manifest.jsonl"], &format!("{record}\n"));
    folder.write(&["wiki", "kb.css"], "");
    let concept = page("하이브리드 검색", "concept", "", r#"<a rel="uses" href="../sources/sample.html">원본</a>"#);
    folder.write(&["wiki", "concepts", "hybrid-search.html"], &concept);
    let raw = r#"<meta name="kb:raw" content="20261026-sample">"#;
    let source = page("표본", "source", raw, r#"<a href="../../raw/20261026-sample/sample.md">추출본</a>"#);
    folder.write(&["wiki", "sources", "sample.html"], &source);
    write_index(&open_vault(Some(&folder.path), &folder.path).unwrap()).unwrap();
    folder
}

fn broken_page(vault: &Folder) -> String {
    let path = vault.at(&["wiki", "concepts", "hybrid-search.html"]);
    let text = fs::read_to_string(&path).unwrap().replacen("<p>", "<p><span>강조</span> ", 1);
    fs::write(&path, text).unwrap();
    path
}

fn outcome(code: i32, stdout: &str, stderr: &str) -> Outcome {
    Outcome { code, stdout: stdout.to_owned(), stderr: stderr.to_owned() }
}

fn test(work: impl AsyncFnOnce(InProcess, &str)) {
    let sandbox = sandbox();
    run(async { work(InProcess::start(), &sandbox.cache_dir).await });
}

mod 계약 {
    use super::*;

    #[test]
    fn cli_가_따로_든_값은_서버의_것과_같다() {
        assert_eq!(WIKI_VAULT_FILE, VAULT_RULES_FILE);
    }
}

mod hook {
    use super::*;

    #[test]
    fn 쪽_훅은_vault_의_쪽만_서버에_넘긴다_새_규칙_위반은_2_같은_결과는_말없이() {
        test(async |gateway, _| {
            let vault = make_vault();
            let path = broken_page(&vault);
            let session = format!("t-{}", now());
            let input = json!({ "session_id": session, "tool_input": { "file_path": path } }).to_string();
            let first = run_cli(&["wiki", "hook", "page", "--stdin"], stdin(&input)).await;
            assert_eq!(first.code, 2, "{first:?}");
            assert_eq!(first.stdout, "");
            assert!(first.stderr.contains("wiki/concepts/hybrid-search.html verify: 새 결과 error"), "{}", first.stderr);
            assert!(first.stderr.contains("허용하지 않는 태그 <span>"), "{}", first.stderr);
            assert_eq!(
                gateway.calls(),
                [(WIKI_OPERATIONS.hook_page.to_owned(), json!({ "event": { "session_id": session, "tool_input": { "file_path": path } } }))]
            );
            assert_eq!(run_cli(&["wiki", "hook", "page", "--stdin"], stdin(&input)).await, outcome(0, "", ""));
        });
    }

    #[test]
    fn vault_밖의_파일_없는_파일이면_서버에_묻지_않고_0_이다() {
        test(async |gateway, _| {
            let outside = Folder::new("wiki-gw-out-");
            let file = outside.write(&["a.html"], "<p>x</p>");
            for file in [file, sys::join(&[&sys::tmpdir(), "nonexistent-wiki-gw", "a.html"])] {
                let input = json!({ "tool_input": { "file_path": file } }).to_string();
                assert_eq!(run_cli(&["wiki", "hook", "page", "--stdin"], stdin(&input)).await, outcome(0, "", ""));
            }
            let plain = Folder::new("wiki-gw-plain-");
            let input = json!({ "cwd": plain.path }).to_string();
            assert_eq!(run_cli(&["wiki", "hook", "git", "--stdin"], stdin(&input)).await, outcome(0, "", ""));
            assert_eq!(gateway.calls(), []);
        });
    }
}

mod 에이전트를_밝힌_훅 {
    use super::*;

    #[test]
    fn 고친_직후에_글을_싣지_못하는_에이전트_빈_답을_내고_글을_미뤘다가_다음_훅이_싣는다() {
        test(async |gateway, cache| {
            let vault = make_vault();
            let path = broken_page(&vault);
            let conversation = format!("c-{}", now());
            let input = json!({
                "conversationId": conversation, "hookEventName": "PostToolUse",
                "toolCall": { "name": "write_file", "args": { "Path": path, "Content": "…" } },
            });
            let edited = run_cli(&["wiki", "hook", "page", "--stdin", "--agent", "agy"], stdin(&input.to_string())).await;
            assert_eq!(edited, outcome(0, "{}\n", ""));
            assert_eq!(gateway.operations(), [WIKI_OPERATIONS.hook_agent]);
            let pending = sys::join(&[cache, "wiki-hook", &format!("{conversation}.txt")]);
            assert!(fs::read_to_string(&pending).unwrap().contains("허용하지 않는 태그 <span>"));

            let argv = ["wiki", "hook", "report", "--stdin", "--agent", "agy", "--key", conversation.as_str()];
            let report = run_cli(&argv, stdin(&json!({ "conversationId": conversation }).to_string())).await;
            assert_eq!(report.code, 0);
            let answer: Value = serde_json::from_str(&report.stdout).unwrap();
            let injected = answer["injectSteps"][0]["systemMessage"]["systemMessage"].as_str().unwrap();
            assert!(injected.contains("wiki/concepts/hybrid-search.html verify: 새 결과 error"), "{injected}");
            assert!(!sys::exists(&pending));
            assert_eq!(run_cli(&argv, stdin("{}")).await.stdout, "{}\n");
        });
    }

    #[test]
    fn 그_자리에서_싣는_에이전트는_미루지_않는다_에이전트를_밝혀도_같은_답이다() {
        test(async |_gateway, cache| {
            let vault = make_vault();
            let path = broken_page(&vault);
            let input = json!({ "session_id": format!("t-{}", now()), "tool_input": { "file_path": path } }).to_string();
            let reply = run_cli(&["wiki", "hook", "page", "--stdin", "--agent", "claude"], stdin(&input)).await;
            assert_eq!(reply.code, 2, "{reply:?}");
            assert!(reply.stderr.contains("허용하지 않는 태그 <span>"));
            assert!(!sys::exists(&sys::join(&[cache, "wiki-hook"])));
        });
    }

    #[test]
    fn 파일을_쓴_호출이_아니거나_vault_밖이면_서버에_묻지_않는다() {
        test(async |gateway, _| {
            let (outside, cwd) = (Folder::new("wiki-gw-out-"), Folder::new("wiki-gw-cwd-"));
            let file = outside.write(&["a.html"], "<p>x</p>");
            let input = json!({ "conversationId": "c", "toolCall": { "name": "write_file", "args": { "Path": file } }, "cwd": cwd.path }).to_string();
            assert_eq!(run_cli(&["wiki", "hook", "page", "--stdin", "--agent", "agy"], stdin(&input)).await, outcome(0, "", ""));
            assert_eq!(gateway.calls(), []);
        });
    }

    #[test]
    fn 팩의_post_invocation_훅_스크립트_미뤄_둔_글이_없으면_cli_를_부르지_않고_빈_답을_낸다() {
        let _env = sandbox();
        let (dir, bin) = (Folder::new("wiki-gw-cache-"), Folder::new("wiki-gw-bin-"));
        let program = bin.at(&["soguem"]);
        executable(&program, "#!/bin/sh\ncat >/dev/null\nprintf 'CALLED %s\\n' \"$*\"\n");
        let report = format!("{}/soguem-knowledge/hooks/agy-report.sh", packs_root());
        let run = |input: &str| {
            let mut child = Command::new("sh")
                .arg(&report)
                .env("SOGUEM_CLI_CACHE_DIR", &dir.path)
                .env("SOGUEM_CLI_BIN", &program)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
            String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap().trim().to_owned()
        };
        let id = "2b2a297c-c402-4342-b584-d5c43a6e2741";
        let input = json!({ "artifactDirectoryPath": "/x", "conversationId": id, "hookEventName": "PostInvocation" }).to_string();
        assert_eq!(run(&input), "{}");
        assert_eq!(run("{}"), "{}");
        dir.write(&["wiki-hook", &format!("{id}.txt")], "고칠 것\n");
        assert_eq!(run(&input), format!("CALLED wiki hook report --stdin --agent agy --key {id}"));
    }
}

mod 파이썬_도구 {
    use super::*;

    const UV: &str = r#"#!/bin/sh
shift 6
if [ "$1" = "--help" ]; then echo usage; exit 0; fi
printf "cwd=%s\nargs=%s\n" "$PWD" "$*"
printf '  쪽 1/2\r  쪽 2/2\r\n' >&2
printf '끝\n' >&2
exit 3
"#;

    fn with_uv(work: impl AsyncFnOnce(InProcess, &str)) {
        test(async |gateway, cache| {
            let bin = Folder::new("wiki-gw-uv-");
            let uv = bin.at(&["uv"]);
            executable(&uv, UV);
            let _env = patch_env(&[("UV", Some(&uv))]);
            work(gateway, cache).await;
        });
    }

    #[test]
    fn extract_는_인자를_그대로_넘겨_cli_의_작업_폴더에서_돌리고_stderr_는_진행_줄로_stdout_과_종료_코드는_그대로_낸다() {
        with_uv(async |gateway, _| {
            let quiet = MemoryIOInput::default;
            let out = run_cli(&["wiki", "extract", "slides.pptx", "--out-dir", "./out", "--pages", "1-3"], quiet()).await;
            assert_eq!(out.code, 3, "{out:?}");
            let cwd = std::env::current_dir().unwrap();
            assert_eq!(out.stdout, format!("cwd={}\nargs=slides.pptx --out-dir ./out --pages 1-3\n", cwd.display()));
            assert_eq!(out.stderr, "  쪽 1/2\n  쪽 2/2\n끝\n");
            assert_eq!(gateway.calls(), [(WIKI_OPERATIONS.extract.to_owned(), json!({ "args": ["slides.pptx", "--out-dir", "./out", "--pages", "1-3"] }))]);
            assert_eq!(run_cli(&["wiki", "transcribe", "-q", "a.m4a", "--out-dir", "w01"], quiet()).await.stderr, "");
        });
    }

    #[test]
    fn setup_은_고른_도구의_환경을_갖추며_진행_줄을_흘리고_바깥_명령이_있는지_적는다() {
        with_uv(async |_gateway, cache| {
            let out = run_cli(&["wiki", "setup", "--only", "web"], MemoryIOInput::default()).await;
            assert_eq!(out.code, 0, "{out:?}");
            assert_eq!(out.stderr, "▸ 웹 원본 넣기 환경\n");
            let lines: Vec<&str> = out.stdout.trim_end().split('\n').collect();
            assert!(lines[0].starts_with(&format!("스크립트 {cache}/wiki-tools")), "{}", lines[0]);
            assert_eq!(lines[1], "ingest_helper  웹 원본 넣기 환경 갖춤");
            let names: Vec<&str> = lines[2..]
                .iter()
                .map(|line| line.strip_prefix("있음  ").or_else(|| line.strip_prefix("없음  ")).unwrap_or(line))
                .map(|line| line.split(" — ").next().unwrap())
                .collect();
            assert_eq!(names, ["LibreOffice", "pandoc", "poppler", "ffmpeg"]);
        });
    }
}

mod 커맨드 {
    use super::*;

    fn asked(argv: &[&str], vault: &Folder) -> Vec<String> {
        argv.iter().chain(&["--vault", &vault.path]).map(|arg| (*arg).to_owned()).collect()
    }

    async fn wiki(argv: &[&str], vault: &Folder) -> Outcome {
        let argv = asked(argv, vault);
        run_cli(&argv.iter().map(String::as_str).collect::<Vec<_>>(), MemoryIOInput::default()).await
    }

    fn parsed(out: &Outcome) -> Value {
        serde_json::from_str(&out.stdout).unwrap_or_else(|error| panic!("{error}: {out:?}"))
    }

    #[test]
    fn check_는_위반이_있으면_1_로_끝나고_json_으로도_낸다() {
        test(async |_gateway, _| {
            let vault = make_vault();
            assert_eq!(wiki(&["wiki", "check", "--no-git"], &vault).await, outcome(0, "위반 없음\n", ""));
            vault.write(&["wiki", "concepts", "hybrid-search.html"], &page("하이브리드 검색", "entity", "", "본문"));
            let found = wiki(&["wiki", "check", "--no-git", "--format", "json"], &vault).await;
            assert_eq!(found.code, 1, "{found:?}");
            let problem = json!({ "path": "wiki/concepts/hybrid-search.html", "line": 0, "msg": "kb:type=entity 인데 concepts/ 에 있다" });
            assert!(parsed(&found).as_array().unwrap().contains(&problem), "{found:?}");
        });
    }

    #[test]
    fn index_는_목록_쪽을_다시_쓰고_vault_를_못_찾으면_까닭과_길을_알린다() {
        test(async |_gateway, _| {
            let vault = make_vault();
            vault.write(&["wiki", "concepts", "new-page.html"], &page("새 쪽", "concept", "", "본문"));
            assert_eq!(wiki(&["wiki", "index"], &vault).await, outcome(0, "wiki/index.html 를 다시 만들었다 (쪽 3개)\n", ""));
            let index = fs::read_to_string(vault.at(&["wiki", "index.html"])).unwrap();
            assert!(index.contains(r#"<a href="concepts/new-page.html">새 쪽</a>"#), "{index}");
            let missing = run_cli(&["wiki", "check", "--vault", &vault.at(&["raw"])], MemoryIOInput::default()).await;
            assert_eq!(missing.code, 1);
            assert!(missing.stderr.contains("vault.json"), "{missing:?}");
        });
    }

    #[test]
    fn add_는_넣은_자리_파일_다음_할_일을_알리고_실패는_까닭과_함께_1_로_끝난다() {
        test(async |_gateway, _| {
            let (vault, from) = (make_vault(), Folder::new("src-"));
            let source = from.write(&["note.txt"], "x");
            let out = wiki(&["wiki", "add", &source], &vault).await;
            assert_eq!(out.code, 0, "{out:?}");
            assert!(out.stdout.starts_with(&format!("raw/{}", &jskit::time::iso(now())[..4])), "{}", out.stdout);
            assert!(out.stdout.contains("(text, copy)"), "{}", out.stdout);
            assert!(out.stdout.contains("다음: source 쪽을 쓰고 soguem wiki index → soguem wiki check"), "{}", out.stdout);
            let again = wiki(&["wiki", "add", &source], &vault).await;
            assert_eq!(again.code, 1);
            assert!(again.stderr.contains("넣지 못했다"), "{again:?}");
        });
    }

    #[test]
    fn verify_는_쪽을_주면_그_쪽_규칙_위반은_1_로_끝나고_위키_쪽이_아니면_2() {
        const SOURCE: &str = include_str!("../../../server-data/tests/support/rrf.html");
        test(async |_gateway, _| {
            let vault = make_vault();
            let raw = vault.write(&["raw", "20261026-rrf", "rrf.md"], include_str!("../../../server-data/tests/support/rrf.md"));
            let record = json!({
                "item": "20261026-rrf", "added": "2026-10-26", "origin": "https://arxiv.org/abs/2210.09984", "kind": "pdf", "via": "doc-extract",
                "original_sha256": "0".repeat(64), "original_bytes": 10,
            });
            vault.write(&["raw", "manifest.jsonl"], &format!("{record}\n"));
            let text = SOURCE.replacen("{extra}", "", 1);
            let path = vault.write(&["wiki", "sources", "rrf.html"], &text);
            let good = wiki(&["wiki", "verify", &path, "--format", "json"], &vault).await;
            assert_eq!((good.code, parsed(&good)), (0, json!([])), "{good:?}");
            vault.write(&["wiki", "sources", "rrf.html"], &text.replacen(r#"<html lang="ko">"#, "<html>", 1));
            let bad = wiki(&["wiki", "verify", &path], &vault).await;
            assert_eq!(bad.code, 1);
            assert!(bad.stdout.contains("error 규칙"), "{bad:?}");
            assert_eq!(wiki(&["wiki", "verify", &raw], &vault).await.code, 2);
        });
    }

    #[test]
    fn hook_은_stdin_의_훅_입력을_읽고_읽을_수_없는_입력이면_0_이다() {
        test(async |_gateway, _| {
            assert_eq!(run_cli(&["wiki", "hook", "page", "--stdin"], stdin("not json")).await.code, 0);
            let missing = json!({ "tool_input": { "file_path": "/nonexistent/a.html" } }).to_string();
            assert_eq!(run_cli(&["wiki", "hook", "page", "--stdin"], stdin(&missing)).await.code, 0);
            assert_eq!(run_cli(&["wiki", "hook", "nope"], MemoryIOInput::default()).await.code, 2);
        });
    }

    #[test]
    fn 커밋_훅은_훅으로_불리면_말하지_않고_손으로_부르면_상태를_보인다() {
        test(async |_gateway, _| {
            let vault = make_vault();
            assert!(Command::new("git").args(["-C", &vault.path, "init", "-q"]).status().unwrap().success());
            let input = json!({ "cwd": vault.path }).to_string();
            assert_eq!(run_cli(&["wiki", "hook", "git", "--stdin"], stdin(&input)).await, outcome(0, "", ""));
            assert!(sys::exists(&vault.at(&[".git", "hooks", "pre-commit"])));
            let loud = wiki(&["wiki", "hook", "git"], &vault).await;
            assert!(loud.stdout.contains("current"), "{loud:?}");
        });
    }

    #[test]
    fn 지식_검색이_없는_서버면_lint_는_겹치는_쪽_가까운_쪽만_비우고_까닭을_남긴다() {
        test(async |_gateway, _| {
            let vault = make_vault();
            let out = wiki(&["wiki", "lint"], &vault).await;
            assert_eq!(out.code, 0, "{out:?}");
            assert!(out.stdout.contains("들어오는 링크가 없는 쪽"), "{}", out.stdout);
            let note = "주의: 겹치는 쪽·가까운 쪽은 soguem 서버의 지식 검색이 있어야 센다: soguem 서버에 지식 검색이 아직 없다(온보딩 전)";
            assert!(out.stdout.contains(note), "{}", out.stdout);
        });
    }
}
