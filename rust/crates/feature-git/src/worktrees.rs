use jskit::regex::RegexExt;
use jskit::text;
use serde::Serialize;
use server_data::sys;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WorktreeEntry {
    pub path: String,
    pub head: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    pub main: bool,
    pub locked: bool,
    pub prunable: bool,
    pub bare: bool,
}

pub fn parse_worktrees(output: &str) -> Vec<WorktreeEntry> {
    if text::trim(output).is_empty() {
        return Vec::new();
    }
    output
        .trim_end_matches('\0')
        .split("\0\0")
        .enumerate()
        .map(|(index, block)| {
            let mut entry = WorktreeEntry { main: index == 0, ..Default::default() };
            for field in block.split('\0') {
                if let Some(path) = field.strip_prefix("worktree ") {
                    entry.path = sys::normalize(path);
                } else if let Some(head) = field.strip_prefix("HEAD ") {
                    entry.head = head.to_owned();
                } else if let Some(branch) = field.strip_prefix("branch ") {
                    entry.branch = Some(branch.strip_prefix("refs/heads/").unwrap_or(branch).to_owned());
                } else if field == "locked" || field.starts_with("locked ") {
                    entry.locked = true;
                } else if field == "prunable" || field.starts_with("prunable ") {
                    entry.prunable = true;
                } else if field == "bare" {
                    entry.bare = true;
                }
            }
            entry
        })
        .filter(|entry| !entry.path.is_empty())
        .collect()
}

pub fn sanitized_ref_name(name: &str) -> String {
    let invalid = js!(r#"[\x00-\x20\x7F~^:?*[\\|"<>]+|@\{|\.\.+|^\.|\.$|\.lock$|\/$"#, "g");
    invalid.replace_with(name, |_| "-".to_owned()).trim_start_matches(['-', '+']).to_owned()
}

pub fn valid_folder_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains('/') && !name.contains('\0')
}
