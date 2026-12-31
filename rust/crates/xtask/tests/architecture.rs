#[path = "support/layers.rs"]
mod layers;

use jskit::regex::{Regex, RegexExt};
use layers::{Crate, Dependency, Origin, describe_violations, layer_violations, place, workspace_crates};
use layers::{Runtime, Side};
use shared_base::BUILTIN_MODULE_IDS;
use shared_session::AgentKind;
use xtask::workspace::{crate_folder, files_under, read_text};

const NONE: &[&str] = &[];
const LINES_BEFORE: usize = 3;

struct Source {
    path: String,
    code: String,
}

fn code_of(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut lines = text.lines().peekable();
    let mut in_tests = false;
    while let Some(line) = lines.next() {
        if line == "#[cfg(test)]" && lines.peek().is_some_and(|next| next.starts_with("mod ") && next.ends_with('{')) {
            in_tests = true;
        }
        if !in_tests && !line.trim_start().starts_with("//") {
            out.extend(line.chars().map(|char| if char.is_ascii() { char } else { ' ' }));
        }
        in_tests = in_tests && line != "}";
        out.push('\n');
    }
    out
}

fn sources(package: &str) -> Vec<Source> {
    let folder = crate_folder(package);
    let files = files_under(&folder.join("src")).unwrap();
    let paths = files.iter().filter_map(|file| Some((file, file.strip_prefix(&folder).ok()?.to_str()?)));
    paths
        .filter(|(_, path)| path.ends_with(".rs") && !path.ends_with("/testing.rs") && !path.ends_with("/tests.rs") && !path.contains("/tests/"))
        .map(|(file, path)| Source { path: format!("{package}/{path}"), code: code_of(&read_text(file).unwrap()) })
        .collect()
}

fn sources_where(wanted: impl Fn(&str) -> bool) -> Vec<Source> {
    workspace_crates().iter().filter(|member| wanted(&member.name)).flat_map(|member| sources(&member.name)).collect()
}

fn app_sources() -> Vec<Source> {
    sources_where(|name| place(name).is_some())
}

fn screens(name: &str) -> bool {
    place(name).is_some_and(|place| place.runtime == Runtime::Ui)
}

fn line_of(code: &str, at: usize) -> usize {
    code[..at].matches('\n').count() + 1
}

fn rule(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

fn found(sources: &[Source], pattern: &Regex, allowed: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for Source { path, code } in sources.iter().filter(|source| !allowed.contains(&source.path.as_str())) {
        out.extend(pattern.find_iter(code).map(|found| format!("{path}:{}", line_of(code, found.unwrap().start()))));
    }
    out
}

fn assert_marks(pattern: &Regex, caught: &[&str], passed: &[&str]) {
    for sample in caught {
        assert!(pattern.test(sample), "잡아야 한다: {sample}");
    }
    for sample in passed {
        assert!(!pattern.test(sample), "지나가야 한다: {sample}");
    }
}

fn crate_with(name: &str, origin: Origin, to: &str) -> Crate {
    Crate { name: name.to_owned(), dependencies: vec![Dependency { name: to.to_owned(), origin }] }
}

#[test]
fn 크레이트의_의존이_층과_도는_자리를_거스르지_않는다() {
    assert_eq!(describe_violations(&layer_violations(&workspace_crates())), "");
}

#[test]
fn 층을_거스르는_의존을_잡는다() {
    use Origin::{Drivers, Registry, Workspace};
    let broken = |(from, origin, to): (&str, Origin, &str)| !layer_violations(&[crate_with(from, origin, to)]).is_empty();
    for edge in [
        ("feature-git", Workspace, "feature-wiki"),
        ("view-git", Workspace, "view-wiki"),
        ("feature-git", Workspace, "soguem-server"),
        ("server-session", Workspace, "feature-sessions"),
        ("server-data", Workspace, "server-engine"),
        ("server-engine", Workspace, "server-host"),
        ("feature-git", Workspace, "ui-base"),
        ("view-git", Workspace, "server-data"),
        ("soguem-ui", Workspace, "soguem-server"),
        ("soguem-ui", Workspace, "soguem-pwa"),
        ("soguem-shell", Workspace, "ui-base"),
        ("ui-base", Workspace, "ui-kit"),
        ("ui-kit", Workspace, "ui-session"),
        ("ui-session", Workspace, "view-sessions"),
        ("shared-base", Workspace, "server-data"),
        ("shared-base", Workspace, "soguem-tools"),
        ("soguem-tools", Workspace, "server-data"),
        ("soguem-cli", Workspace, "soguem-server"),
        ("view-git", Workspace, "soguem-tools"),
        ("soguem-server", Workspace, "xtask"),
        ("soguem-extra", Workspace, "shared-base"),
        ("shared-session", Drivers, "agent-drivers"),
        ("shared-session", Drivers, "httpkit"),
        ("server-data", Drivers, "agent-drivers"),
        ("server-host", Drivers, "agent-protocol"),
        ("server-host", Drivers, "agent-core"),
        ("ui-session", Drivers, "agent-protocol"),
        ("ui-session", Drivers, "agent-drivers"),
        ("soguem-tools", Drivers, "agent-drivers"),
        ("shared-base", Registry, "tokio"),
    ] {
        assert!(broken(edge), "잡아야 한다: {edge:?}");
    }
    for edge in [
        ("feature-git", Workspace, "server-host"),
        ("feature-git", Workspace, "soguem-tools"),
        ("soguem-server", Workspace, "feature-git"),
        ("server-knowledge", Workspace, "server-session"),
        ("server-host", Workspace, "server-engine"),
        ("view-git", Workspace, "ui-session"),
        ("soguem-pwa", Workspace, "view-sessions"),
        ("soguem-cli", Workspace, "soguem-tools"),
        ("soguem-shell", Workspace, "shared-protocol"),
        ("server-engine", Drivers, "agent-drivers"),
        ("shared-session", Drivers, "agent-protocol"),
        ("soguem-tools", Drivers, "httpkit"),
        ("server-data", Registry, "tokio"),
        ("xtask", Workspace, "soguem-server"),
    ] {
        assert!(!broken(edge), "지나가야 한다: {edge:?}");
    }
}

#[test]
fn 서버와_클라이언트의_feature_크레이트가_내장_명세의_모듈_id_와_하나씩_맞는다() {
    let crates = workspace_crates();
    let modules = |start: &str| crates.iter().filter_map(|member| member.name.strip_prefix(start)).map(str::to_owned).collect::<Vec<_>>();
    let mut ids: Vec<String> = BUILTIN_MODULE_IDS.iter().map(ToString::to_string).collect();
    ids.sort();
    assert_eq!(modules("feature-"), ids);
    assert_eq!(modules("view-"), ids);
}

#[test]
fn 한_크레이트에_든_두_층도_위를_보지_않는다() {
    let domain = rule(r"\bcrate::(?!domain\b)");
    let within = |package: &str, folder: &str| -> Vec<Source> { sources(package).into_iter().filter(|source| source.path.starts_with(folder)).collect() };
    assert_eq!(found(&within("server-data", "server-data/src/domain/"), &domain, NONE), NONE);
    assert_eq!(found(&within("ui-base", "ui-base/src/data/"), &rule(r"\bcrate::ui\b"), NONE), NONE);

    let upward = rule(
        r"\bcrate::genui\b|\bui_base::(?:data|ui)\b|\b(?:use_(?:topic|intent|keyed_intent|query|query_with|live_search|core|core_event|connection_status|ui_host)|Intents|CoreClient|DaemonClient)\b",
    );
    assert_marks(&upward, &["let usage = use_topic::<UsageValue>(NAME);", "use crate::genui::Surface;"], &["use ui_base::icons::X;", "pub mod genui;"]);
    let designsystem: Vec<Source> = sources("ui-kit").into_iter().filter(|source| !source.path.starts_with("ui-kit/src/genui/")).collect();
    assert_eq!(found(&designsystem, &upward, NONE), NONE);
}

#[test]
fn 애드온은_이음_자리에서만_싣는다() {
    let joints = [
        "shared-base/src/addons.rs",
        "shared-base/src/catalog.rs",
        "server-host/src/host/addons.rs",
        "soguem-server/src/modules.rs",
        "soguem-ui/src/addons.rs",
        "soguem-tools/src/addons.rs",
        "soguem-tools/src/registry.rs",
        "meeting-audio/src/addons.rs",
        "meeting-audio/src/main.rs",
    ];
    let loads = rule(r"\bADDON_MODULES\b|\bserver_addons\b|\baddon_namespaces\b|\baddon_command\b");
    assert_eq!(found(&app_sources(), &loads, &joints), NONE);
}

#[test]
fn cli_는_서버를_부르는_입구_밖에서_바깥에_닿지_않는다() {
    let reach =
        rule(r"\bfetch\(|\bCommand::new\(|\bprocess::Command\b|\bhttpkit\b|\b(?:std|tokio)::net\b|\b(?:Tcp|Unix|Udp)(?:Stream|Listener|Socket|Datagram)\b");
    assert_marks(
        &reach,
        &[
            "let response = fetch(request).await?;",
            "use std::process::Command;",
            "tokio::process::Command::new(program)",
            "use httpkit::serve;",
            "UnixStream::connect(path)",
        ],
        &["pub struct CommandDef {", "use std::process::ExitCode;", "prefetch(value)"],
    );
    let cli = sources_where(|name| place(name).is_some_and(|place| place.side == Side::Tools));
    assert!(!found(&cli, &reach, NONE).is_empty());
    assert_eq!(found(&cli, &reach, &["soguem-tools/src/app/client.rs"]), NONE);
}

#[test]
fn 게이트웨이와_바깥_서비스의_코드는_프로세스_전체를_바꾸지_않는다() {
    let rules = [
        (rule(r"\bset_current_dir\("), "작업 폴더 바꾸기", "std::env::set_current_dir(path)?;"),
        (rule(r"\b(?:set_var|remove_var)\("), "env 쓰기", "unsafe { std::env::set_var(\"A\", \"b\") };"),
        (rule(r"\bprocess::(?:exit|abort)\b"), "process::exit", "std::process::exit(1);"),
        (rule(r"\be?print(?:ln)?!|\bdbg!|\b(?:stdout|stderr)\(\)"), "프로세스 출력", "eprintln!(\"{error}\");"),
        (rule(r"\bcurrent_dir\(\)"), "지금 폴더", "let cwd = std::env::current_dir()?;"),
    ];
    let folders = ["server-host/src/gateway/", "server-data/src/integrations/"];
    let files: Vec<Source> = ["server-host", "server-data"]
        .iter()
        .flat_map(|name| sources(name))
        .filter(|source| folders.iter().any(|folder| source.path.starts_with(folder)))
        .collect();
    assert!(!files.is_empty());
    for (pattern, what, sample) in rules {
        assert!(pattern.test(sample), "{what}");
        assert_eq!(found(&files, &pattern, NONE), NONE, "{what}");
    }
}

#[test]
fn 걷어낸_디자인_시스템과_그_짝을_가져오지_않는다() {
    let retired = rule(r"astryx|stylex|stylist|(?:^|-)motion(?:$|-)");
    assert_marks(&retired, &["dioxus-motion", "stylist", "motion"], &["dioxus", "wasm-bindgen"]);
    let crates = workspace_crates();
    let packages: Vec<String> = crates
        .iter()
        .filter(|member| screens(&member.name))
        .flat_map(|member| {
            member.dependencies.iter().filter(|dependency| retired.test(&dependency.name)).map(|dependency| format!("{} → {}", member.name, dependency.name))
        })
        .collect();
    assert_eq!(packages, NONE);
    assert_eq!(found(&sources_where(screens), &rule(r"@(?:astryxdesign|stylexjs)/"), NONE), NONE);
}

#[test]
fn 네이티브_select_를_쓰지_않는다_고르기는_kit_의_select_다() {
    let native = rule(r"(?m)(?:^|[{},])[ \t]*(?:[A-Za-z]+:[ \t]*)?select[ \t]*\{");
    assert_marks(&native, &["    select {", "div { select { option { \"하나\" } } }"], &["tokio::select! {", "Select { value }", "fn select() {"]);
    assert_eq!(found(&sources_where(screens), &native, NONE), NONE);
}

#[test]
fn 앱의_코드는_agent_sdk_를_가져오지_않고_claude_p_를_띄우지_않는다() {
    let sdk = rule(r"^(?:claude|anthropic)");
    let packages: Vec<String> = workspace_crates()
        .iter()
        .flat_map(|member| {
            member.dependencies.iter().filter(|dependency| sdk.test(&dependency.name)).map(|dependency| format!("{} → {}", member.name, dependency.name))
        })
        .collect();
    assert_eq!(packages, NONE);
    let print_mode = rule(r#"claude[^\n]*"(?:-p|--print)"|"(?:-p|--print)"[^\n]*claude"#);
    assert_marks(&print_mode, &[r#"Command::new("claude").args(["-p", prompt])"#], &[r#"&["-s", serial, "screencap", "-p"]"#]);
    assert_eq!(found(&app_sources(), &print_mode, NONE), NONE);
}

struct AgentNames {
    mention: Regex,
    compared: Regex,
    arm: Regex,
}

fn agent_names() -> AgentNames {
    let names = AgentKind::ALL.iter().map(|kind| format!("{kind:?}")).collect::<Vec<_>>().join("|");
    let words = AgentKind::ALL.iter().map(|kind| kind.as_str()).collect::<Vec<_>>().join("|");
    let variant = format!(r"\b[A-Za-z]*(?:Agent|Kind)[A-Za-z]*::(?:{names})\b");
    let literal = format!(r#""(?:{words})""#);
    let operand = r"[\w.?!]*(?:[aA]gent|[kK]ind)\w*(?:\(\))?(?:\.as_str\(\)|\.as_deref\(\)|\.to_string\(\))?";
    let compared = [
        format!(r"[!=]=\s*[&*]*(?:Some\([&*]*)?{variant}"),
        format!(r"{variant}(?:\.as_str\(\))?\)?\s*[!=]="),
        format!(r"{operand}\s*[!=]=\s*(?:Some\()?{literal}"),
        format!(r"{literal}\)?\s*[!=]=\s*[&*]*{operand}"),
        format!(r"\bmatches!\([^;]*?{variant}"),
        format!(r"(?:\bif|\bwhile|&&)\s+let\s+[^=;]*{variant}"),
        format!(r"\blet\s+(?:Some\()?{variant}"),
        format!(r"{literal}\)*\s*(?:\|[^=;{{}}]*)?(?:if\s[^=;{{}}]*)?=>"),
    ];
    AgentNames { mention: rule(&format!("{variant}|{literal}")), compared: rule(&compared.join("|")), arm: rule(&format!(r"^\s*[^=]*{variant}[^=]*=>")) }
}

fn comparisons(source: &Source, names: &AgentNames) -> Vec<String> {
    let lines: Vec<&str> = source.code.lines().collect();
    let compared = |index: usize| {
        let before = lines[index.saturating_sub(LINES_BEFORE)..index].iter().map(|line| format!("{line}\n")).collect::<String>();
        let seen = format!("{before}{}", lines[index]);
        names.compared.find_iter(&seen).any(|found| found.unwrap().end() > before.len())
    };
    let named = lines.iter().enumerate().filter(|(_, line)| names.mention.test(line));
    named.filter(|(index, _)| compared(*index)).map(|(index, _)| format!("{}:{}", source.path, index + 1)).collect()
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn open_matches(source: &Source, arm: &Regex) -> Vec<String> {
    let rest = rule(r"^(?:_|[a-z]\w*)(?:\s+if\b.*)?\s*=>");
    let lines: Vec<&str> = source.code.lines().collect();
    let sibling = |line: &&&str, depth: usize| line.trim().is_empty() || indent(line) >= depth;
    let mut out = Vec::new();
    for (index, line) in lines.iter().enumerate().filter(|(_, line)| arm.test(line)) {
        let depth = indent(line);
        let before = lines[..index].iter().rev().take_while(|line| sibling(line, depth));
        let after = lines[index + 1..].iter().take_while(|line| sibling(line, depth));
        if before.chain(after).any(|line| indent(line) == depth && rest.test(line.trim())) {
            out.push(format!("{}:{}", source.path, index + 1));
        }
    }
    out
}

#[test]
fn 드라이버_밖의_코드는_에이전트를_이름으로_가르지_않는다() {
    let names = agent_names();
    assert_marks(
        &names.compared,
        &[
            "if kind == AgentKind::Claude {",
            "if session.agent() != Some(AgentKind::Agy) {",
            "AgentKind::Local == kind",
            "if agent.kind.as_str() == \"claude\" {",
            "\"agy\" == agent",
            "matches!(kind, AgentKind::Claude | AgentKind::Agy)",
            "if let Some(AgentKind::Claude) = agent {",
            "if ready && let Some(AgentKind::Agy) = agent {",
            "    \"claude\" => run(),",
            "    Some(\"agy\") | None => run(),",
        ],
        &[
            "AgentKind::Claude => \"claudeExecutable\",",
            "agent: AgentKind::Claude,",
            "Claude = \"claude\",",
            "installed(\"claude\")",
            "scope == \"local\"",
            "kind == other",
        ],
    );
    let source = |code: &str| Source { path: "x.rs".to_owned(), code: code.to_owned() };
    let table = "match agent {\n    AgentKind::Claude | AgentKind::Agy => true,\n    AgentKind::Local => false,\n}\n";
    let branch = "match agent {\n    AgentKind::Claude => {\n        run()\n    }\n    _ => skip(),\n}\n";
    assert_eq!(open_matches(&source(table), &names.arm), NONE);
    assert_eq!(open_matches(&source(branch), &names.arm), ["x.rs:2"]);
    assert_eq!(comparisons(&source("let fast = matches!(\n    kind,\n    AgentKind::Claude\n);\n"), &names), ["x.rs:3"]);
    assert_eq!(comparisons(&source(table), &names), NONE);

    let sources = app_sources();
    let mut offenders: Vec<String> = sources.iter().flat_map(|source| [comparisons(source, &names), open_matches(source, &names.arm)].concat()).collect();
    offenders.sort();
    offenders.dedup();
    assert_eq!(offenders, NONE);
}

#[test]
fn 세션_컨트롤러_밖의_코드는_연결의_능력으로_가르지_않는다() {
    let reads = rule(r"\.abilities\b|\bNO_SESSION_ABILITIES\b|\bSessionAbilities\b");
    let owners = ["server-session/src/live_session_controller.rs", "server-session/src/features.rs"];
    assert_eq!(found(&app_sources(), &reads, &owners), NONE);
}

#[test]
fn 앱의_코드는_정의의_connect_를_부르지_않는다() {
    let connects = rule(r"\.connect\(\s*[\w.&]*[sS]pec\b|\.connect\([^)]*\b(?:SessionOpen::|AgentSessionSpec\b)");
    assert_marks(
        &connects,
        &["definition.connect(spec, open, None)?", "agent.connect(\n    self.spec.clone(),", "definition.connect(input, SessionOpen::New { id }, None)"],
        &["client.connect(endpoint.clone());", "self.connect(candidate, &launch, &key)"],
    );
    assert_eq!(found(&app_sources(), &connects, NONE), NONE);
}

#[test]
fn 드라이버_밖의_코드는_런의_결과_봉투를_짓지도_풀지도_않는다() {
    let envelope = rule(r#""is_error"|\bstructured_output\b"#);
    assert_marks(&envelope, &[r#"jget(&value, &["is_error"])"#, "result.structured_output"], &["reply.is_error", r#""isError": reply.is_error"#]);
    assert_eq!(found(&app_sources(), &envelope, NONE), NONE);
}

#[test]
fn 드라이버_밖의_코드는_한_에이전트의_도구_이름과_입력의_칸_이름을_모른다() {
    let words = rule(
        r"\b(?:invoke_subagent|run_command|send_command_input|browser_subagent|subagent_type|CommandLine|AbsolutePath|TargetFile|SearchPath|toolSummary)\b",
    );
    assert_eq!(found(&app_sources(), &words, NONE), NONE);
}

#[test]
fn 화면이_쓰는_정규식은_브라우저_빌드에_든_유니코드_표만_부른다() {
    let tables = rule(r"\\[pP](?:\{(?!(?:C|L[lmotu]?|M[cen]?|N[dlo]?|P[cdefios]?|S[ckmo]?|Z[lps]?)\})[^}]*\}|[A-Z])");
    assert_marks(&tables, &[r"\p{White_Space}", r"[^\P{Han}]", r"\p{Script=Hangul}", r"\p{Emoji}"], &[r"[\p{P}\p{S}]", r"\P{L}", r"\p{Zs}"]);
    let shown = sources_where(|name| place(name).is_some_and(|place| matches!(place.runtime, Runtime::Pure | Runtime::Ui)));
    assert_eq!(found(&shown, &tables, NONE), NONE);
}

#[test]
fn vendor_에_담아_둔_바깥_크레이트는_레지스트리에서_온_것과_같이_본다() {
    let crates = workspace_crates();
    let vendored = crates.iter().flat_map(|member| &member.dependencies).find(|link| link.name == "tinyasr").unwrap();
    assert_eq!(vendored.origin, Origin::Registry);
}
