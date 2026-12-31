use std::process::ExitCode;

use jskit::rt::{LocalFuture, boxed, run};
use jskit::{Error, Result};
use xtask::{agent_arguments, agent_commands, design_tokens, dev, merge_permissions, notices, page, prompt_eval, server_commands};

struct Command {
    name: &'static str,
    usage: &'static str,
    about: &'static str,
    run: fn(Vec<String>) -> LocalFuture<Result<i32>>,
}

const COMMANDS: &[Command] = &[
    Command {
        name: "ui", usage: "[--dev] [--out DIR]", about: "맥 창 화면을 rust/dist/ui 에 빌드한다", run: |args| boxed(page::command(&page::UI, args))
    },
    Command {
        name: "pwa", usage: "[--dev] [--out DIR]", about: "휴대폰 화면을 rust/dist/pwa 에 빌드한다", run: |args| boxed(page::command(&page::PWA, args))
    },
    Command {
        name: "dev",
        usage: "[ui|pwa] [--port N] [--api 호스트:포트]",
        about: "화면을 띄우고 파일이 바뀌면 다시 빌드한다(ui 5173, pwa 5174)",
        run: |args| boxed(dev::command(args)),
    },
    Command {
        name: "notices",
        usage: "<내보낼 폴더> <PostgreSQL 실행본 폴더>",
        about: "앱에 함께 싣는 라이선스와 고지를 모은다",
        run: |args| boxed(notices::command(args)),
    },
    Command {
        name: "design-tokens",
        usage: "[--check]",
        about: "디자인 스킬의 토큰 표와 이식용 CSS 를 테마에서 짓는다",
        run: |args| boxed(design_tokens::command(args)),
    },
    Command {
        name: "merge-permissions",
        usage: merge_permissions::USAGE,
        about: "`soguem permissions --format json` 의 규칙을 Claude Code 설정의 허용 목록에 더한다",
        run: |args| boxed(async { merge_permissions::command(args) }),
    },
    Command {
        name: "seed-dev-data",
        usage: "[--force]",
        about: "설치한 앱의 데이터를 개발 데이터 폴더로 떠 온다",
        run: |args| boxed(server_commands::command("seed-dev-data", args)),
    },
    Command {
        name: "check-dev-data",
        usage: "",
        about: "개발 데이터의 저장 문서가 지금 스키마로 읽히는지 본다",
        run: |args| boxed(server_commands::command("check-dev-data", args)),
    },
    Command {
        name: "retrieval-eval",
        usage: "run|sessions|session-greps|meetings [옵션]",
        about: "지식 검색의 질·속도와 세션이 그것을 쓰는 정도를 잰다",
        run: |args| boxed(server_commands::command("retrieval-eval", args)),
    },
    Command {
        name: "agent-smoke",
        usage: agent_arguments::SMOKE_USAGE,
        about: "진짜 에이전트로 한 턴을 돌려 보고 받은 것을 적는다",
        run: |args| boxed(agent_commands::command("agent-smoke", args)),
    },
    Command {
        name: "agent-replay-check",
        usage: agent_arguments::REPLAY_USAGE,
        about: "저장소에서 읽은 지난 세션과 다시 흘려 받은 세션을 견준다",
        run: |args| boxed(agent_commands::command("agent-replay-check", args)),
    },
    Command {
        name: "agent-gate-check",
        usage: agent_arguments::GATE_USAGE,
        about: "보내기 게이트와 턴 도구가 진짜 에이전트에서 듣는지 본다",
        run: |args| boxed(agent_commands::command("agent-gate-check", args)),
    },
    Command {
        name: "agent-mcp-wait-check",
        usage: agent_arguments::MCP_WAIT_USAGE,
        about: "오래 걸리는 MCP 도구를 에이전트가 얼마나 기다리는지 잰다",
        run: |args| boxed(agent_commands::command("agent-mcp-wait-check", args)),
    },
    Command {
        name: "agent-delegate-check",
        usage: agent_arguments::DELEGATE_USAGE,
        about: "세션이 다른 에이전트에 일을 맡기고 돌려받는 흐름을 본다",
        run: |args| boxed(agent_commands::command("agent-delegate-check", args)),
    },
    Command {
        name: "agent-parity-check",
        usage: agent_arguments::PARITY_USAGE,
        about: "에이전트마다 같은 기능이 듣는지 표로 견준다",
        run: |args| boxed(agent_commands::command("agent-parity-check", args)),
    },
    Command {
        name: "prompt-eval",
        usage: prompt_eval::USAGE,
        about: "온보딩 대화와 회의 요약 프롬프트를 진짜 모델로 잰다",
        run: |args| boxed(agent_commands::command("prompt-eval", args)),
    },
];

fn usage() -> String {
    let lines = COMMANDS.iter().map(|command| format!("  {} {}\n      {}", command.name, command.usage, command.about));
    format!("쓰는 법: cargo xtask <명령>\n\n{}", lines.collect::<Vec<_>>().join("\n"))
}

fn report(result: Result<i32>) -> ExitCode {
    match result {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(error) => {
            eprintln!("{}", error.message());
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_default();
    if matches!(name.as_str(), "" | "-h" | "--help") {
        println!("{}", usage());
        return ExitCode::SUCCESS;
    }
    let Some(command) = COMMANDS.iter().find(|command| command.name == name) else {
        return report(Err(Error::msg(format!("모르는 명령입니다: {name}\n\n{}", usage()))));
    };
    report(run(boxed((command.run)(args.collect()))))
}
