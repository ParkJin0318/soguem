use shared_protocol::{GitRemoteActionKind, GitRepositoryValue, GitStateValue};
use ui_base::icons::{CloudOff, FolderOpen, RefreshCw};
use ui_base::prelude::*;
use ui_kit::Spinner;
use ui_kit::ui::{Button, ButtonSize, ButtonVariant, LayoutFooter, Text, TextColor, TextType, Toolbar, ToolbarSide, ToolbarSize};

fn repository_location(state: &GitStateValue, repository: &GitRepositoryValue) -> String {
    let worktree = repository.worktrees.iter().find(|item| item.current).map(|item| &item.location);
    let listed = || state.repositories.iter().find(|item| Some(&item.id) == state.selected_id.as_ref()).map(|item| &item.location);
    worktree.or_else(listed).unwrap_or(&repository.id).clone()
}

#[component]
pub fn StatusBar(state: GitStateValue, repository: Option<GitRepositoryValue>) -> Element {
    let Some(repository) = repository.filter(|repository| repository.error.is_none()) else { return rsx! {} };
    let location = repository_location(&state, &repository);
    let is_local = repository.remote.kind == GitRemoteActionKind::None;
    let id = repository.id.clone();
    let start_content = rsx! {
        span { class: "git-status-item", role: "status", "aria-live": "polite",
            if repository.busy.is_some() {
                Spinner { size: 12 }
            } else if is_local {
                CloudOff { size: 12 }
            } else {
                RefreshCw { size: 12 }
            }
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1,
                {repository.busy.clone().unwrap_or_else(|| repository.remote.detail.clone())}
            }
        }
    };
    let end_content = match shell::bridge() {
        Some(shell) => rsx! {
            Button {
                class: "git-status-path",
                variant: ButtonVariant::Ghost,
                size: ButtonSize::Xs,
                label: location,
                tooltip: t!("Show in Finder"),
                icon: rsx! { FolderOpen { size: 12 } },
                on_click: move |_| {
                    let _ = shell.reveal_path(&id);
                },
            }
        },
        None => rsx! {
            span { class: "git-status-item", title: "{id}",
                FolderOpen { size: 12 }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, "{location}" }
            }
        },
    };
    rsx! {
        LayoutFooter { padding: 0, has_divider: false, label: t!("Repository status"),
            Toolbar {
                class: "git-status-bar",
                label: t!("Repository status"),
                size: ToolbarSize::Sm,
                gap: 2,
                dividers: vec![ToolbarSide::Top],
                start_content,
                end_content,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use shared_protocol::{GitRepositoryItem, GitWorktreeItem};

    use super::*;
    use crate::samples::repository;

    #[test]
    fn 지금_worktree_의_자리를_먼저_보인다() {
        let mut repository = repository();
        let mut state = GitStateValue { selected_id: Some("/b".to_owned()), ..GitStateValue::default() };
        assert_eq!(repository_location(&state, &repository), "/a");
        state.repositories = vec![GitRepositoryItem { id: "/b".to_owned(), location: "~/b".to_owned(), ..GitRepositoryItem::default() }];
        assert_eq!(repository_location(&state, &repository), "~/b");
        repository.worktrees = vec![GitWorktreeItem { current: true, location: "~/c".to_owned(), ..GitWorktreeItem::default() }];
        assert_eq!(repository_location(&state, &repository), "~/c");
    }
}
