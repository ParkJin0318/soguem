use jskit::text;

use crate::addons::addon_namespaces;
use crate::commands::calendar::calendar_namespace;
use crate::commands::knowledge::knowledge_namespace;
use crate::commands::meeting::meeting_namespace;
use crate::commands::packs::packs_namespace;
use crate::commands::remote::remote_namespace;
use crate::commands::server::server_namespace;
use crate::commands::session::session_namespace;
use crate::commands::system::{doctor_command, make_commands_command, make_permissions_command, voice_command};
use crate::commands::wiki::wiki_namespace;
use crate::core::command::{CommandDef, NamespaceDef, render_flag};
use crate::core::globals::global_flags;

pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

pub fn namespaces() -> Vec<NamespaceDef> {
    let mut all = vec![
        calendar_namespace(),
        meeting_namespace(),
        knowledge_namespace(),
        wiki_namespace(),
        server_namespace(),
        remote_namespace(),
        packs_namespace(),
        session_namespace(),
    ];
    all.extend(addon_namespaces());
    all
}

pub fn top_level() -> Vec<CommandDef> {
    vec![doctor_command(), voice_command(), make_commands_command(all_namespaces), make_permissions_command(all_namespaces)]
}

pub fn all_namespaces() -> Vec<NamespaceDef> {
    let top = NamespaceDef { name: String::new(), summary: "최상위 커맨드".to_owned(), commands: top_level() };
    std::iter::once(top).chain(namespaces()).collect()
}

pub fn find_command(ns: &str, name: &str) -> Option<CommandDef> {
    all_namespaces().into_iter().find(|candidate| candidate.name == ns)?.commands.into_iter().find(|cmd| cmd.name == name)
}

pub fn global_help() -> String {
    let rows = |rows: Vec<(String, String)>, width: usize| {
        rows.iter().map(|(name, summary)| format!("  {} {summary}", text::pad_end(name, width, ' '))).collect::<Vec<_>>().join("\n")
    };
    let spaces = rows(namespaces().into_iter().map(|ns| (ns.name, ns.summary)).collect(), 11);
    let top = rows(top_level().into_iter().map(|cmd| (cmd.name, cmd.summary)).collect(), 10);
    let flags = global_flags().iter().map(render_flag).collect::<Vec<_>>().join("\n");
    format!(
        "soguem — soguem 앱 데이터와 vault 작업용 CLI (v{})

사용법:
  soguem <namespace> <command> [args] [flags]
  soguem <command> [args] [flags]

네임스페이스:
{spaces}

최상위 커맨드:
{top}

공통 플래그:
{flags}

기능 목록 전체: soguem commands            (기계 판독: soguem commands --format json)
문제 진단:      soguem doctor",
        version()
    )
}
