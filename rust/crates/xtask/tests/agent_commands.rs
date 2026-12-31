use std::cell::Cell;
use std::process::Command;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::rt::{boxed, run, sleep};
use jskit::{Value, err, value};
use shared_session::AgentKind;
use xtask::agent_arguments::{ParityPart, delegate_arguments, gate_arguments, mcp_wait_arguments, parity_arguments, replay_arguments, smoke_arguments};
use xtask::agent_commands::usage_problem;
use xtask::prompt_eval::report::{Job, RunRecord, options, pool, summarize};

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn 스모크는_나머지_낱말을_프롬프트로_잇는다() {
    let given = smoke_arguments(&words("agy /tmp/w 안녕 하세요")).unwrap();
    assert_eq!((given.agent, given.cwd.as_str(), given.prompt.as_str()), (AgentKind::Agy, "/tmp/w", "안녕 하세요"));
    assert_eq!(smoke_arguments(&words("local /tmp/w")).unwrap().prompt, "Reply with exactly: SMOKE-OK");
    assert_eq!(smoke_arguments(&words("codex /tmp/w")), None);
    assert_eq!(smoke_arguments(&words("claude")), None);
}

#[test]
fn 재생_확인은_limit_값을_세션_id_로_읽지_않는다() {
    let given = replay_arguments(&words("claude /tmp/w a --limit 3 b")).unwrap();
    assert_eq!((given.limit, given.sessions), (3, words("a b")));
    assert_eq!(replay_arguments(&words("claude /tmp/w")).unwrap().limit, 5);
}

#[test]
fn 게이트_확인의_모드는_비면_auto_다() {
    assert_eq!(gate_arguments(&words("claude /tmp/w")).unwrap().mode, "auto");
    assert_eq!(gate_arguments(&words("claude /tmp/w plan")).unwrap().mode, "plan");
}

#[test]
fn 기다림_확인은_0_보다_큰_초만_받는다() {
    assert_eq!(mcp_wait_arguments(&words("agy /tmp/w 1.5")).unwrap().seconds, 1.5);
    for line in ["agy /tmp/w", "agy /tmp/w 0", "agy /tmp/w -1", "agy /tmp/w 초"] {
        assert_eq!(mcp_wait_arguments(&words(line)), None, "{line}");
    }
}

#[test]
fn 맡기기_확인은_serve_를_어디에_두어도_읽는다() {
    let given = delegate_arguments(&words("claude --serve agy /tmp/w")).unwrap();
    assert_eq!((given.parent, given.worker, given.cwd.as_str(), given.serve), (AgentKind::Claude, AgentKind::Agy, "/tmp/w", true));
    assert_eq!(delegate_arguments(&words("claude /tmp/w")), None);
}

#[test]
fn 견줌은_폴더가_없으면_돌지_않는다() {
    let given = parity_arguments(&words("/tmp/w --only agy --part wired")).unwrap();
    assert_eq!((given.folder.as_str(), given.only, given.part), ("/tmp/w", Some(AgentKind::Agy), ParityPart::Wired));
    assert_eq!(parity_arguments(&words("/tmp/w")).unwrap().part, ParityPart::All);
    assert_eq!(parity_arguments(&words("--help")), None);
    assert_eq!(parity_arguments(&[]), None);
}

#[test]
fn 틀린_인자는_쓰는_법을_말한다() {
    assert_eq!(usage_problem("agent-smoke", &[]).as_deref(), Some("사용법: cargo xtask agent-smoke <claude|agy|local> <cwd> [프롬프트]"));
    assert_eq!(usage_problem("agent-smoke", &words("claude /tmp/w")), None);
    assert!(usage_problem("prompt-eval", &words("--help")).unwrap().starts_with("사용법: cargo xtask prompt-eval [--label"));
    assert_eq!(usage_problem("prompt-eval", &[]), None);
    for line in ["--dry-run", "--label a --run 1", "--runs 1 onboard-pm", "onboard-pm", "--runs=1", "-h"] {
        assert!(usage_problem("prompt-eval", &words(line)).is_some(), "{line}");
    }
    for line in ["--label --runs --runs 1", "--runs", "--summary-model m --scenarios summary-sync --concurrency 1"] {
        assert_eq!(usage_problem("prompt-eval", &words(line)), None, "{line}");
    }
}

#[test]
fn 명령은_에이전트를_부르기_전에_인자를_거른다() {
    let xtask = |line: &str| Command::new(env!("CARGO_BIN_EXE_xtask")).args(words(line)).output().unwrap();
    for name in ["agent-smoke", "agent-replay-check", "agent-gate-check", "agent-mcp-wait-check", "agent-delegate-check", "agent-parity-check", "prompt-eval"] {
        let output = xtask(&format!("{name} --help"));
        assert_eq!(output.status.code(), Some(2), "{name}");
        assert!(String::from_utf8_lossy(&output.stderr).starts_with(&format!("사용법: cargo xtask {name} ")), "{name}");
        assert!(output.stdout.is_empty(), "{name}");
    }
    let output = xtask("prompt-eval --onboarding-agent codex");
    assert_eq!((output.status.code(), String::from_utf8_lossy(&output.stderr).trim()), (Some(1), "모르는 에이전트: codex"));
}

#[test]
fn 평가_옵션은_적지_않은_칸을_기본값으로_둔다() {
    let plain = options(Vec::new()).unwrap();
    assert_eq!((plain.label.as_str(), plain.runs, plain.concurrency), ("run", 2, 4));
    assert_eq!(plain.scenarios, words("onboard-dev onboard-pm onboard-default onboard-full onboard-designer summary-sync"));
    assert_eq!((plain.onboarding_agent, plain.summary_model), (None, None));
    let given = options(words("--label 새것 --runs 3 --scenarios onboard-pm,summary-sync --summary-agent agy --onboarding-model opus")).unwrap();
    assert_eq!((given.label.as_str(), given.runs, given.scenarios), ("새것", 3, words("onboard-pm summary-sync")));
    assert_eq!((given.summary_agent, given.onboarding_model.as_deref()), (Some(AgentKind::Agy), Some("opus")));
}

#[test]
fn 일감은_정한_수만큼만_함께_돌고_순서를_지킨다() {
    run(async {
        let (active, most) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let job = |index: u64| -> Job<u64> {
            let (active, most) = (active.clone(), most.clone());
            Box::new(move || {
                boxed(async move {
                    active.set(active.get() + 1);
                    most.set(most.get().max(active.get()));
                    sleep(20 - index * 3).await;
                    active.set(active.get() - 1);
                    Ok(index)
                })
            })
        };
        assert_eq!(pool((0..5).map(job).collect(), 2).await.unwrap(), [0, 1, 2, 3, 4]);
        assert_eq!(most.get(), 2);
        let failing: Vec<Job<u64>> = vec![job(0), Box::new(|| boxed(async { Err(err!("깨짐")) }))];
        assert_eq!(pool(failing, 2).await.unwrap_err().message(), "깨짐");
    });
}

#[test]
fn 요약은_수는_평균으로_참거짓은_비율로_적는다() {
    let record = |scenario: &str, index: usize, metrics: Value| RunRecord {
        scenario: scenario.to_owned(),
        index,
        metrics: metrics.as_object().unwrap().iter().map(|(key, value)| (key.clone(), value.clone())).collect::<IndexMap<_, _>>(),
    };
    let records = [
        record("b", 0, value!({ "초": 1, "됨": true, "모델": "x" })),
        record("a", 0, value!({ "초": 2.5 })),
        record("b", 1, value!({ "초": 2, "됨": false, "모델": "y" })),
    ];
    let text = summarize(&records, &words("a b c"));
    assert_eq!(text, "\n## a (1회)\n- 초: 2.5\n\n## b (2회)\n- 초: 1.5\n- 됨: 1/2\n- 모델: x, y");
}
