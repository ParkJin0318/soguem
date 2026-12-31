use serde::{Deserialize, Serialize};

jskit::string_enum! {
    pub enum TerminalLaunchTargetKind { Home = "home", Repo = "repo", Worktree = "worktree" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalLaunchTarget {
    pub kind: TerminalLaunchTargetKind,
    pub label: String,
    pub directory: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_of: Option<String>,
}
