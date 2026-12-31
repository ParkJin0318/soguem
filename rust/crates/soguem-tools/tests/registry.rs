mod support;

use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use jskit::regex::RegexExt;
use jskit::{re, text};
use soguem_tools::app::mcp::{tool_commands, tool_definitions};
use soguem_tools::core::command::{CommandDef, FlagType, NamespaceDef, bind_args, flags_of, render_command_help};
use soguem_tools::core::globals::global_flags;
use soguem_tools::core::io::MemoryIOInput;
use soguem_tools::registry::{all_namespaces, find_command, namespaces, top_level};
use support::{Outcome, run_cli, soguem_argv};

struct Entry {
    ns: NamespaceDef,
    cmd: CommandDef,
    path: String,
}

fn entries() -> Vec<Entry> {
    all_namespaces()
        .into_iter()
        .flat_map(|ns| {
            let commands = ns.commands.clone();
            commands.into_iter().map(move |cmd| {
                let path = if ns.name.is_empty() { cmd.name.clone() } else { format!("{} {}", ns.name, cmd.name) };
                Entry { ns: ns.clone(), cmd, path }
            })
        })
        .collect()
}

fn distinct<T: Eq + Hash>(items: impl IntoIterator<Item = T>) -> usize {
    items.into_iter().collect::<HashSet<T>>().len()
}

fn cli(argv: &[&str]) -> Outcome {
    jskit::rt::run(run_cli(argv, MemoryIOInput::default()))
}

#[test]
fn 네임스페이스_커맨드_이름이_겹치지_않는다() {
    let names: Vec<String> = namespaces().into_iter().map(|ns| ns.name).chain(top_level().into_iter().map(|cmd| cmd.name)).collect();
    assert_eq!(distinct(&names), names.len());
    for ns in all_namespaces() {
        assert_eq!(distinct(ns.commands.iter().map(|cmd| &cmd.name)), ns.commands.len(), "{}", ns.name);
    }
}

#[test]
fn usage_는_그_커맨드의_전체_이름으로_시작한다() {
    for Entry { cmd, path, .. } in entries() {
        assert!(cmd.usage.starts_with(&format!("soguem {path}")), "{path}");
    }
}

#[test]
fn 플래그는_이름_별칭이_겹치지_않고_설명이_있으며_no_플래그는_불린이다() {
    let global_aliases: HashMap<String, String> = global_flags().into_iter().filter_map(|flag| Some((flag.alias?, flag.name))).collect();
    for Entry { cmd, path, .. } in entries() {
        let flags = &cmd.flags;
        assert_eq!(distinct(flags.iter().map(|flag| &flag.name)), flags.len(), "{path} 플래그 이름");
        let aliases: Vec<&String> = flags.iter().filter_map(|flag| flag.alias.as_ref()).collect();
        assert_eq!(distinct(&aliases), aliases.len(), "{path} 별칭");
        for flag in flags {
            assert_ne!(text::trim(&flag.description), "", "{path} --{} 설명", flag.name);
            if flag.name.starts_with("no-") {
                assert_eq!(flag.r#type, FlagType::Boolean, "{path} --{}", flag.name);
            }
            if let Some(global) = flag.alias.as_ref().and_then(|alias| global_aliases.get(alias)) {
                assert_eq!(global, &flag.name, "{path} -{}", flag.alias.as_ref().unwrap());
            }
        }
    }
}

#[test]
fn 예시는_선언으로_갈라진다_없는_플래그_값_없는_플래그_선택지_밖의_값이_없다() {
    let mut failures: Vec<String> = Vec::new();
    for Entry { cmd, path, .. } in entries() {
        for example in &cmd.examples {
            let Some(argv) = soguem_argv(example) else {
                failures.push(format!("{path}: soguem 호출이 아닌 예시 — {example}"));
                continue;
            };
            let count = path.split(' ').count();
            if argv.iter().take(count).cloned().collect::<Vec<_>>().join(" ") != path {
                failures.push(format!("{path}: 다른 커맨드의 예시 — {example}"));
                continue;
            }
            if cmd.passthrough {
                continue;
            }
            if let Err(error) = bind_args(&cmd, &argv, &global_flags(), &path) {
                failures.push(format!("{path}: {example}\n    → {}", error.message()));
            }
        }
    }
    assert_eq!(failures, Vec::<String>::new());
}

#[test]
fn 모든_커맨드에_도움말이_있고_help_는_0_으로_끝난다() {
    for Entry { ns, cmd, path } in entries() {
        assert!(render_command_help(&ns, &cmd).contains(&cmd.summary), "{path}");
        let argv: Vec<&str> = path.split(' ').chain(["--help"]).collect();
        let outcome = cli(&argv);
        assert_eq!((path.as_str(), outcome.code), (path.as_str(), 0));
        assert!(outcome.stdout.contains(&cmd.usage), "{path}");
    }
}

#[test]
fn mcp_도구로도_내는_커맨드는_읽기_전용이고_도구_인자는_선언한_플래그를_가리킨다() {
    for ns in all_namespaces() {
        let tools: Vec<_> = tool_commands(&ns).collect();
        assert_eq!(distinct(tools.iter().map(|(_, tool)| &tool.name)), tools.len(), "{} 도구 이름", ns.name);
        for (cmd, tool) in tools {
            let path = format!("{} {}", ns.name, cmd.name);
            assert!(!(cmd.mutating || cmd.writes_app || cmd.passthrough), "{path} 는 읽기 전용이어야 한다");
            assert_ne!(text::trim(&tool.description), "", "{path} 도구 설명");
            assert_eq!(distinct(tool.args.iter().map(|arg| &arg.name)), tool.args.len(), "{path} 도구 인자");
            let declared: HashSet<String> = flags_of(cmd, &global_flags()).into_iter().map(|flag| flag.name).collect();
            for arg in &tool.args {
                match &arg.flag {
                    None => assert!(arg.description.is_some(), "{path} 위치 인자 {} 설명", arg.name),
                    Some(flag) => assert!(declared.contains(flag), "{path} 의 {} → --{flag}", arg.name),
                }
            }
        }
        assert!(tool_definitions(&ns).is_ok());
    }
}

#[test]
fn find_command_는_최상위와_네임스페이스_커맨드를_같은_길로_찾는다() {
    assert_eq!(find_command("", "doctor").unwrap().name, "doctor");
    assert_eq!(find_command("meeting", "show").unwrap().name, "show");
    assert!(find_command("meeting", "nope").is_none());
}

#[test]
fn 인자가_없으면_전역_도움말에_모든_네임스페이스와_전역_플래그가_있다() {
    let outcome = cli(&[]);
    assert_eq!(outcome.code, 0);
    for ns in namespaces() {
        assert!(outcome.stdout.contains(&format!("  {}", ns.name)));
    }
    for flag in global_flags() {
        assert!(outcome.stdout.contains(&format!("--{}", flag.name)));
    }
}

#[test]
fn 모르는_네임스페이스_커맨드는_종료_코드_2_와_고를_것을_알린다() {
    let unknown_namespace = cli(&["meetingg", "show"]);
    assert_eq!(unknown_namespace.code, 2);
    assert!(unknown_namespace.stderr.contains("알 수 없는 커맨드: meetingg"));
    let unknown_command = cli(&["meeting", "shoe"]);
    assert_eq!(unknown_command.code, 2);
    assert!(unknown_command.stderr.contains("meeting에 없는 커맨드: shoe"));
}

#[test]
fn 모르는_플래그는_커맨드가_돌기_전에_끊는다_네트워크에_닿지_않는다() {
    let outcome = cli(&["knowledge", "search", "배포", "--sources", "wiki"]);
    assert_eq!(outcome.code, 2);
    assert!(outcome.stderr.contains("knowledge search에 없는 플래그: --sources"));
    assert!(outcome.stderr.contains("--source 를 뜻했나요?"));
}

#[test]
fn version_은_package_json_의_버전이다() {
    let outcome = cli(&["--version"]);
    assert_eq!(outcome.code, 0);
    assert!(re!(r"^\d+\.\d+\.\d+$").test(text::trim(&outcome.stdout)));
}
