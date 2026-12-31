use std::fs;
use std::sync::LazyLock;

use indexmap::IndexMap;
use jskit::regex::{Regex, RegexExt, js};
use serde_json::{Value, json};
use server_data::support_directory;
use server_host::{shell_check, voice_skill_path};
use shared_protocol::{AppUnavailableError, CLI_PROTOCOL, IntegrationSettings};
use soguem_tools::core::io::MemoryIOInput;
use soguem_tools::{CommandDef, DoctorStatus, all_namespaces, doctor_env_snapshot, in_process_transport, process_env, set_app_transport};

use super::cli::{Outcome, Sandbox, patch_env, run_cli, sandbox};
use super::support::run;
use super::{Folder, InProcess, packs_root, write};

async fn told(argv: &[&str]) -> Outcome {
    run_cli(argv, MemoryIOInput::default()).await
}

fn test(work: impl AsyncFnOnce(InProcess, &Sandbox)) {
    let sandbox = sandbox();
    run(async { work(InProcess::start(), &sandbox).await });
}

fn parsed(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|error| panic!("{error}: {text}"))
}

fn env(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
}

struct Entry {
    path: String,
    command: CommandDef,
}

fn entries() -> Vec<Entry> {
    all_namespaces()
        .into_iter()
        .flat_map(|ns| {
            let name = ns.name.clone();
            ns.commands
                .into_iter()
                .map(move |command| Entry { path: if name.is_empty() { command.name.clone() } else { format!("{name} {}", command.name) }, command })
        })
        .collect()
}

mod doctor {
    use super::*;

    #[test]
    fn env_는_실패가_없으면_0_으로_끝나고_format_json_은_항목_배열이다_맨_앞은_진단한_서버다() {
        test(async |gateway, sandbox| {
            let text = told(&["doctor", "env"]).await;
            assert_eq!(text.code, 0, "{}", text.stdout);
            assert!(text.stdout.contains(&format!("cache={}", sandbox.cache_dir)), "{}", text.stdout);
            let server = js(&format!("✔ server +pid {} · {}\n", std::process::id(), support_directory()), "");
            assert!(server.test(&text.stdout), "{}", text.stdout);
            assert!(text.stdout.ends_with("모든 검사 통과 (건너뜀 0)\n"), "{}", text.stdout);
            let answer = told(&["doctor", "env", "--format", "json"]).await;
            assert_eq!(answer.code, 0);
            let rows = parsed(&answer.stdout);
            let names: Vec<&str> = rows.as_array().unwrap().iter().map(|row| row["name"].as_str().unwrap()).collect();
            assert_eq!(names, ["server", "protocol", "env.shell", "runtime", "proxy", "tls", "paths", "tools"]);
            assert_eq!(rows[1], json!({ "name": "protocol", "status": "ok", "detail": format!("계약 판 {CLI_PROTOCOL} (서버·CLI 같음)") }));
            assert_eq!(rows[2]["status"], "ok");
            let sent = ("system.doctor".to_owned(), json!({ "group": "env", "shell": doctor_env_snapshot(&process_env()) }));
            assert_eq!(gateway.calls(), [sent.clone(), sent]);
        });
    }

    #[test]
    fn 실패한_항목이_있으면_종료_코드_1_이다() {
        test(async |_gateway, sandbox| {
            let file = format!("{}/../file", sandbox.cache_dir);
            fs::write(format!("{}/file", sandbox.cache_dir.strip_suffix("/cache").unwrap()), "").unwrap();
            let _env = patch_env(&[("SOGUEM_CLI_CACHE_DIR", Some(&format!("{}/cache", server_data::sys::resolve(&[&file]))))]);
            let Outcome { code, stdout, .. } = told(&["doctor", "env"]).await;
            assert_eq!(code, 1, "{stdout}");
            assert!(stdout.ends_with("실패 1건 · 건너뜀 0\n"), "{stdout}");
        });
    }

    #[test]
    fn 모르는_그룹은_검사하지_않고_고를_수_있는_그룹을_알린다() {
        test(async |_gateway, _| {
            let Outcome { code, stdout, stderr } = told(&["doctor", "모르는그룹"]).await;
            assert_eq!((code, stdout.as_str()), (1, ""));
            assert_eq!(stderr, "error: 알 수 없는 검사 그룹: 모르는그룹\nhint:  env 중 하나입니다.\n");
        });
    }

    #[test]
    fn 서버에_닿지_않으면_그것을_검사_한_줄로_그리고_그_오류의_종료_코드_4_로_끝난다() {
        test(async |_gateway, _| {
            set_app_transport(Some(in_process_transport(async |_: String, _: Value, _| {
                Err(AppUnavailableError::new("soguem 서버가 떠 있지 않습니다 (/tmp/x)", Some("soguem server start 를 실행하세요.")).into())
            })));
            assert_eq!(
                told(&["doctor"]).await,
                Outcome {
                    code: 4,
                    stdout: "✖ server  soguem 서버가 떠 있지 않습니다 (/tmp/x)\n          → soguem server start 를 실행하세요.\n\n실패 1건 · 건너뜀 0\n"
                        .to_owned(),
                    stderr: String::new(),
                }
            );
            let answer = told(&["doctor", "--format", "json"]).await;
            assert_eq!(answer.code, 4);
            assert_eq!(
                parsed(&answer.stdout),
                json!([{ "name": "server", "status": "fail", "detail": "soguem 서버가 떠 있지 않습니다 (/tmp/x)", "hint": "soguem server start 를 실행하세요." }])
            );
        });
    }
}

mod doctor_의_셸_비교 {
    use super::*;

    #[test]
    fn 셸에만_있거나_값이_다른_이름을_알리고_프록시의_계정은_가린다() {
        let shell = doctor_env_snapshot(&env(&[("https_proxy", "http://me:secret@proxy.test:8080"), ("SOGUEM_CLI_CA_BUNDLE", "/etc/ca.pem")]));
        assert_eq!(shell, env(&[("HTTPS_PROXY", "http://me:secret@proxy.test:8080"), ("SOGUEM_CLI_CA_BUNDLE", "/etc/ca.pem")]));
        let check = shell_check(&shell, Some(&env(&[("HTTPS_PROXY", "http://other.test:3128")])));
        assert_eq!((check.name.as_str(), check.status), ("env.shell", DoctorStatus::Warn));
        assert_eq!(check.detail, "HTTPS_PROXY 셸 http://***@proxy.test:8080 · 서버 http://other.test:3128, SOGUEM_CLI_CA_BUNDLE 셸에만 있음");
        assert!(check.hint.as_ref().unwrap().contains("launchctl setenv <이름> <값>"));
        assert!(!serde_json::to_string(&check).unwrap().contains("secret"));
    }

    #[test]
    fn 같으면_견준_이름을_셸에_건_것이_없으면_없다고_알린다_이_서버가_모르는_이름은_견주지_않는다() {
        let own = env(&[("HTTPS_PROXY", "http://proxy.test:8080"), ("SOGUEM_CLI_CA_BUNDLE", "/etc/ca.pem")]);
        let mut shell = doctor_env_snapshot(&own);
        shell.insert("SOGUEM_CLI_NEW_THING".to_owned(), "1".to_owned());
        assert_eq!(
            serde_json::to_value(shell_check(&shell, Some(&own))).unwrap(),
            json!({ "name": "env.shell", "status": "ok", "detail": "셸과 서버가 같습니다 (HTTPS_PROXY, SOGUEM_CLI_CA_BUNDLE)" })
        );
        assert_eq!(
            serde_json::to_value(shell_check(&IndexMap::new(), Some(&own))).unwrap(),
            json!({ "name": "env.shell", "status": "ok", "detail": "셸에 건 프록시·CA env 가 없습니다" })
        );
    }
}

mod commands {
    use super::*;

    #[test]
    fn format_json_은_레지스트리의_모든_커맨드와_플래그_선언_별칭_필수_선택지_기본값_을_싣는다() {
        test(async |_gateway, _| {
            let Outcome { code, stdout, .. } = told(&["commands", "--format", "json", "--no-spool"]).await;
            assert_eq!(code, 0);
            let listed: Vec<Value> = parsed(&stdout).as_array().unwrap().iter().flat_map(|ns| ns["commands"].as_array().unwrap().clone()).collect();
            let entries = entries();
            assert_eq!(
                listed.iter().map(|row| row["name"].as_str().unwrap()).collect::<Vec<_>>(),
                entries.iter().map(|entry| entry.path.as_str()).collect::<Vec<_>>()
            );
            for (Entry { path, command }, row) in entries.iter().zip(&listed) {
                assert_eq!(
                    [&row["usage"], &row["mutating"], &row["writesApp"]],
                    [&json!(command.usage), &json!(command.mutating), &json!(command.writes_app)],
                    "{path}"
                );
                let flags: Vec<&str> = row["flags"].as_array().unwrap().iter().map(|flag| flag["name"].as_str().unwrap()).collect();
                assert_eq!(flags, command.flags.iter().map(|flag| flag.name.as_str()).collect::<Vec<_>>(), "{path}");
            }
            let show = listed.iter().find(|row| row["name"] == "meeting show").unwrap();
            let part = show["flags"].as_array().unwrap().iter().find(|flag| flag["name"] == "part").unwrap();
            assert_eq!((&part["type"], &part["default"]), (&json!("string"), &json!("summary")));
            assert!(part["choices"].as_array().unwrap().contains(&json!("summary")));
            let mut keys: Vec<&String> = part.as_object().unwrap().keys().collect();
            keys.sort();
            assert_eq!(keys, ["choices", "default", "description", "name", "type"]);
        });
    }

    #[test]
    fn 기본_출력은_네임스페이스마다_머리_한_줄과_커맨드_줄이고_쓰기_커맨드에_표시를_단다() {
        static DELETE: LazyLock<Regex> = LazyLock::new(|| js(r"soguem meeting delete .* \[쓰기\]\n", ""));
        test(async |_gateway, _| {
            let Outcome { code, stdout, .. } = told(&["commands", "--no-spool"]).await;
            assert_eq!(code, 0);
            assert!(stdout.starts_with("# (최상위) — 최상위 커맨드\n"), "{stdout}");
            assert!(stdout.contains("# meeting — "));
            assert!(DELETE.test(&stdout));
        });
    }

    #[test]
    fn 임계를_넘는_json_은_캐시_폴더의_스풀_파일로_가고_stdout_에는_요약과_경로만_남는다() {
        static PATH: LazyLock<Regex> = LazyLock::new(|| js(r": (\S+\.json)\n", ""));
        test(async |_gateway, sandbox| {
            let Outcome { code, stdout, .. } = told(&["commands", "--format", "json", "--spool-threshold", "50"]).await;
            assert_eq!(code, 0);
            let path = PATH.group(&stdout, 1).unwrap();
            assert!(path.starts_with(&format!("{}/out/commands-", sandbox.cache_dir)), "{path}");
            assert!(stdout.starts_with(&format!("{}개 커맨드\n출력이 커서 파일로 저장했습니다", entries().len())), "{stdout}");
            assert!(parsed(&fs::read_to_string(path).unwrap()).is_array());
        });
    }
}

mod permissions {
    use super::*;

    #[test]
    fn 쓰기_커맨드를_뺀_나머지를_bash_규칙으로_낸다() {
        test(async |_gateway, _| {
            let Outcome { code, stdout, .. } = told(&["permissions", "--format", "json"]).await;
            assert_eq!(code, 0);
            let rules: Vec<String> = serde_json::from_str(&stdout).unwrap();
            let expected: Vec<String> = entries()
                .iter()
                .filter(|entry| !entry.command.mutating && !entry.command.writes_app)
                .map(|entry| format!("Bash(soguem {}:*)", entry.path))
                .collect();
            assert_eq!(rules, expected);
            assert!(rules.iter().any(|rule| rule == "Bash(soguem doctor:*)"));
            assert!(!rules.iter().any(|rule| rule == "Bash(soguem meeting delete:*)"));
        });
    }

    #[test]
    fn 기본_출력은_한_줄에_규칙_하나다() {
        test(async |_gateway, _| {
            let rules: Vec<String> = serde_json::from_str(&told(&["permissions", "--format", "json"]).await.stdout).unwrap();
            assert_eq!(told(&["permissions"]).await.stdout, format!("{}\n", rules.join("\n")));
        });
    }

    #[test]
    fn commands_permissions_는_cli_의_레지스트리만_본다_서버를_부르지_않는다() {
        test(async |gateway, _| {
            told(&["permissions"]).await;
            told(&["commands", "--no-spool"]).await;
            assert_eq!(gateway.calls(), []);
        });
    }
}

mod voice {
    use super::*;

    async fn set(gateway: &InProcess, voice_skill: &str, repo: &str) {
        let settings = IntegrationSettings { voice_skill: voice_skill.to_owned(), soguem_repo_path: repo.to_owned(), ..IntegrationSettings::default() };
        gateway.host.save_settings(settings).await.unwrap();
    }

    #[test]
    fn 말투_스킬이_비었으면_skill_path_가_null_이고_글은_비었다고_알린다() {
        test(async |gateway, _| {
            set(&gateway, "  ", "").await;
            assert_eq!(parsed(&told(&["voice", "--format", "json"]).await.stdout), json!({ "skill": null, "path": null }));
            assert!(told(&["voice"]).await.stdout.contains("말투 스킬 없음"));
        });
    }

    #[test]
    fn 팩_스킬은_세션이_싣는_팩의_플러그인_skills_이름_에서_찾고_설정의_soguem_레포는_보지_않는다() {
        test(async |gateway, _| {
            let repo = Folder::new("voice-repo-");
            repo.write(&["server", "packs", "soguem", "skills", "cli", "SKILL.md"], "");
            set(&gateway, "soguem:cli", &repo.path).await;
            assert_eq!(
                parsed(&told(&["voice", "--format", "json"]).await.stdout),
                json!({ "skill": "soguem:cli", "path": format!("{}/soguem/skills/cli", packs_root()) })
            );
            set(&gateway, "soguem:missing", &repo.path).await;
            assert_eq!(told(&["voice"]).await.stdout, "soguem:missing\n(폴더를 찾지 못했습니다)\n");
        });
    }

    #[test]
    fn 맨_이름은_전역_스킬_폴더에서_플러그인_이름은_팩_폴더에서_찾는다() {
        let _env = sandbox();
        let (home, packs) = (Folder::new("voice-home-"), Folder::new("voice-packs-"));
        home.write(&[".claude", "skills", "my-tone", "SKILL.md"], "");
        packs.write(&["acme", "skills", "tone", "SKILL.md"], "");
        let find = |skill: &str| voice_skill_path(skill, Some(&home.path), &packs.path);
        assert_eq!(find("my-tone"), Some(home.at(&[".claude", "skills", "my-tone"])));
        assert_eq!(find("other"), None);
        assert_eq!(find("acme:tone"), Some(packs.at(&["acme", "skills", "tone"])));
        assert_eq!(find("acme:missing"), None);
        write(&home.at(&[".agents", "skills", "agy-tone", "SKILL.md"]), "");
        write(&home.at(&[".agents", "skills", "my-tone", "SKILL.md"]), "");
        assert_eq!(find("agy-tone"), Some(home.at(&[".agents", "skills", "agy-tone"])));
        assert_eq!(find("my-tone"), Some(home.at(&[".claude", "skills", "my-tone"])));
    }
}
