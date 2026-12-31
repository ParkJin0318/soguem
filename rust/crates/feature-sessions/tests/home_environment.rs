mod support;

use std::fs;

use agent_drivers::AgentKind;
use server_data::server_cli_path;

use crate::support::*;

#[test]
fn 세션이_부르는_soguem_는_이_서버가_깐_cli_다_깐_것이_없으면_팩의_shim_이_다음_자리를_찾게_비운다() {
    run(async {
        let (_held, home) = temp("inv-cli-home-");
        unsafe { std::env::set_var("SOGUEM_HOME", &home) };
        let world = make_world().await;
        open_tab(&world).await;
        let last = || world.specs.borrow().last().unwrap().clone();
        assert_eq!(last().env.get("SOGUEM_CLI_BIN"), None);
        let bin = at(&[&home, "server", "bin"]);
        make_folder(&bin);
        fs::write(server_cli_path(None), "#!/bin/sh\n").unwrap();
        open_tab(&world).await;
        let installed = at(&[&bin, "soguem"]);
        assert_eq!(last().env["SOGUEM_CLI_BIN"], installed);
        let gate = last().gate_command.unwrap();
        assert_eq!(gate(AgentKind::Agy), format!("'{installed}' session hook pre-tool-use --agent agy"));
    });
}
