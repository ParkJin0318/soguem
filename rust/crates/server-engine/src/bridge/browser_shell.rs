use std::sync::LazyLock;

use super::cli_shell::{CliActionCheck, CliShellSpec, cli_action_check};

static CHECK: LazyLock<CliActionCheck> = LazyLock::new(|| {
    cli_action_check(CliShellSpec {
        program: "agent-browser",
        reads: &["snapshot", "screenshot", "get", "is", "console", "errors", "diff", "wait", "read", "skills", "help", "session", "profiles"],
        value_flags: &[
            "--session",
            "--namespace",
            "--profile",
            "--state",
            "--headers",
            "--executable-path",
            "--extension",
            "--init-script",
            "--enable",
            "--args",
            "--user-agent",
            "--proxy",
            "--proxy-bypass",
            "--ca-cert",
            "--hide-scrollbars",
            "-p",
            "--provider",
            "--device",
            "--screenshot-dir",
            "--screenshot-quality",
            "--screenshot-format",
            "--input-mode",
            "--cdp",
            "--cdp-headers",
            "--color-scheme",
            "--download-path",
            "--max-output",
            "--allowed-domains",
            "--capture",
            "--action-policy",
            "--confirm-actions",
            "--idle-timeout",
            "--engine",
            "--model",
            "--config",
            "--session-name",
            "--restore-save",
            "--restore-check-url",
            "--restore-check-text",
            "--restore-check-fn",
        ],
    })
});

pub fn has_browser_action(command: &str) -> bool {
    CHECK(command)
}
