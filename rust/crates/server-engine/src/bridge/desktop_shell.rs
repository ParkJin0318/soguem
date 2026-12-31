use std::sync::LazyLock;

use super::cli_shell::{CliActionCheck, CliShellSpec, cli_action_check};

static CHECK: LazyLock<CliActionCheck> = LazyLock::new(|| {
    cli_action_check(CliShellSpec {
        program: "agent-desktop",
        reads: &[
            "snapshot",
            "find",
            "get",
            "is",
            "screenshot",
            "list-surfaces",
            "list-apps",
            "list-windows",
            "list-displays",
            "list-notifications",
            "wait",
            "clipboard-get",
            "status",
            "permissions",
            "version",
            "skills",
            "session",
            "trace",
            "cursor-overlay",
            "help",
        ],
        value_flags: &["--session", "--agent-id", "--trace", "--wait-for", "-w", "--wait-for-gone", "--wait-timeout", "--screenshot"],
    })
});

pub fn has_desktop_action(command: &str) -> bool {
    CHECK(command)
}
