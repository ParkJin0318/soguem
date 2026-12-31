#[path = "support/home.rs"]
mod home;
#[path = "support/hosts.rs"]
mod hosts;
mod support;

use std::collections::BTreeSet;

use hosts::with_hosts;
use sha2::{Digest, Sha256};
use shared_protocol::CLI_PROTOCOL;
use soguem_tools::app::gateway::system::{SYSTEM_OPERATIONS, SystemOperations};
use soguem_tools::app::gateway::wiki::{WIKI_OPERATIONS, WikiOperations};
use soguem_tools::app::protocol::{APP_OPERATIONS, AppOperations};

const FINGERPRINTS: [(i64, &str); 20] = [
    (1, "5a61e9d1fc300b21"),
    (2, "62c11b58ca6c0857"),
    (3, "bd89ec30c138987a"),
    (4, "38ad314a247bd7a0"),
    (5, "38ad314a247bd7a0"),
    (6, "24f43dbc919278ff"),
    (7, "24f43dbc919278ff"),
    (8, "b0f6885d3c9ba363"),
    (9, "f81f4ec5ad5454b2"),
    (10, "f81f4ec5ad5454b2"),
    (11, "7d0a8beaf9723ad2"),
    (12, "775be1928dcda855"),
    (13, "775be1928dcda855"),
    (14, "775be1928dcda855"),
    (15, "f2ee690536918d38"),
    (16, "d8da678f18652948"),
    (17, "0bd14f7bdce681fe"),
    (18, "1f456de04fb07f1b"),
    (19, "6921c3c8362235c4"),
    (20, "c748fdac2db19965"),
];

macro_rules! names {
    ($table:expr, $kind:ident { $($field:ident),+ $(,)? }) => {{
        let $kind { $($field),+ } = $table;
        vec![$($field),+]
    }};
}

fn operations() -> BTreeSet<&'static str> {
    let app = names!(
        APP_OPERATIONS,
        AppOperations {
            calendar_events,
            meeting_list,
            meeting_show,
            meeting_export,
            meeting_rename,
            meeting_rename_speaker,
            meeting_delete,
            knowledge_search,
            knowledge_get,
            knowledge_status,
            knowledge_links,
            knowledge_pairs,
            knowledge_sync,
            knowledge_library_add,
            knowledge_library_remove,
            knowledge_library_list,
            server_setup,
            packs_status,
            packs_link,
            session_gate,
            remote_status,
            remote_serve,
            remote_pair,
            remote_pair_reset,
        }
    );
    let system = names!(SYSTEM_OPERATIONS, SystemOperations { doctor, server_status, server_stop, server_restart, voice });
    let wiki = names!(WIKI_OPERATIONS, WikiOperations { check, index, verify, lint, add, extract, transcribe, setup, hook_page, hook_git, hook_agent });
    app.into_iter().chain(system).chain(wiki).collect()
}

#[test]
fn 연산_이름이_바뀌면_cli_protocol_을_올리고_그_판의_지문을_더한다() {
    let names = operations().into_iter().collect::<Vec<_>>().join("\n");
    let digest: String = Sha256::digest(names).iter().map(|byte| format!("{byte:02x}")).collect();
    let listed = FINGERPRINTS.iter().find(|(protocol, _)| *protocol == CLI_PROTOCOL).map(|(_, fingerprint)| *fingerprint);
    assert_eq!((CLI_PROTOCOL, listed), (CLI_PROTOCOL, Some(&digest[..16])));
}

#[test]
fn 게이트웨이가_꽂는_연산은_전부_계약_파일에_이름이_있다_지문이_빠뜨리는_연산이_없다() {
    with_hosts(async |hosts| {
        let made = hosts.make(None);
        let before = made.server.intent_names();
        server_host::gateway::module::install(&made.host, "/packs").unwrap();
        let registered: Vec<String> = made
            .server
            .intent_names()
            .into_iter()
            .filter(|name| !before.contains(name))
            .filter_map(|name| name.strip_prefix("cli:").map(str::to_owned))
            .collect();
        let names = operations();
        assert!(registered.len() > 5, "{registered:?}");
        assert_eq!(registered.iter().filter(|name| !names.contains(name.as_str())).collect::<Vec<_>>(), Vec::<&String>::new());
        assert!(names.contains("wiki.check"));
    });
}
