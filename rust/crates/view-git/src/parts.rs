use std::cell::RefCell;
use std::collections::HashMap;

use shared_protocol::{GitCommitPerson, GitFileStatus, GitInclusion, GitTextToken};
use ui_base::prelude::*;
use ui_kit::ui::{
    Avatar, AvatarGroup, AvatarGroupOverflow, AvatarSize, AvatarTooltip, CheckboxInput, CheckboxValue, Code, ControlSize, Link, Text, TextColor, TextType,
};
use ui_kit::{Button, ButtonVariant, Size};
use web_sys::{ScrollIntoViewOptions, ScrollLogicalPosition};

pub fn split_path(path: &str) -> (&str, &str) {
    path.split_at(path.rfind('/').map_or(0, |at| at + 1))
}

#[component]
pub fn FileName(path: String, old_path: Option<String>) -> Element {
    let (folder, name) = split_path(&path);
    rsx! {
        span { class: "git-file-path truncate",
            if let Some(old_path) = old_path {
                span { class: "git-file-old", "{old_path}" " → " }
            }
            if !folder.is_empty() {
                span { class: "git-file-folder", "{folder}" }
            }
            "{name}"
        }
    }
}

#[component]
pub fn IncludeBox(state: GitInclusion, #[props(default)] disabled: bool, label: String, on_change: EventHandler<bool>) -> Element {
    let value = match state {
        GitInclusion::All => CheckboxValue::On,
        GitInclusion::None => CheckboxValue::Off,
        GitInclusion::Partial => CheckboxValue::Indeterminate,
    };
    rsx! {
        span { class: "git-check", onclick: move |event| event.halt(),
            CheckboxInput {
                size: ControlSize::Sm,
                label,
                is_label_hidden: true,
                is_disabled: disabled,
                value,
                on_change: move |_| on_change.call(state != GitInclusion::All),
            }
        }
    }
}

fn status_letter(status: GitFileStatus) -> &'static str {
    match status {
        GitFileStatus::Added => "A",
        GitFileStatus::Untracked => "U",
        GitFileStatus::Modified => "M",
        GitFileStatus::Deleted => "D",
        GitFileStatus::Renamed => "R",
        GitFileStatus::Copied => "C",
        GitFileStatus::Conflicted => "!",
    }
}

#[component]
pub fn StatusMark(status: GitFileStatus, label: String) -> Element {
    rsx! {
        span { class: "git-status", "data-status": "{status}", title: "{label}", "aria-label": "{label}", role: "img", {status_letter(status)} }
    }
}

const RETRY_MS: i64 = 5 * 60 * 1000;

thread_local! {
    static FAILING: RefCell<HashMap<String, i64>> = RefCell::default();
}

fn is_failing(src: &str, at: i64) -> bool {
    FAILING.with_borrow(|failing| failing.get(src).is_some_and(|failed_at| at - failed_at <= RETRY_MS))
}

fn mark_failing(src: String, at: i64) {
    FAILING.with_borrow_mut(|failing| failing.insert(src, at));
}

#[component]
pub fn PersonAvatar(name: String, src: Option<String>, #[props(default = AvatarSize::S24)] size: AvatarSize, title: Option<String>) -> Element {
    let src = src.filter(|src| !is_failing(src, jskit::time::now_ms()));
    let failed = src.clone();
    let on_error = move |()| {
        if let Some(src) = failed.clone() {
            mark_failing(src, jskit::time::now_ms());
        }
    };
    rsx! {
        Avatar { class: "git-avatar", name, size, tooltip: title.map_or(AvatarTooltip::Off, AvatarTooltip::Text), src, on_error }
    }
}

pub const STACKED: usize = 3;

fn person_title(person: &GitCommitPerson) -> String {
    format!("{} <{}> · {}", person.name, person.email, person.role)
}

fn stacked(people: &[GitCommitPerson]) -> (&[GitCommitPerson], &[GitCommitPerson]) {
    people.split_at(if people.len() > STACKED { STACKED - 1 } else { people.len() })
}

#[component]
pub fn AvatarStack(people: Vec<GitCommitPerson>, #[props(default = AvatarSize::S24)] size: AvatarSize) -> Element {
    let (shown, hidden) = stacked(&people);
    let titles = hidden.iter().map(person_title).collect::<Vec<_>>().join("\n");
    rsx! {
        AvatarGroup { class: "git-avatar-stack", size,
            for (key, person) in with_keys(shown, |person| format!("{}\0{}", person.name, person.email)) {
                PersonAvatar {
                    key: "{key}",
                    name: person.name.clone(),
                    size,
                    title: person_title(person),
                    src: person.avatar.clone(),
                }
            }
            if !hidden.is_empty() {
                AvatarGroupOverflow { count: hidden.len() as i64, title: "{titles}" }
            }
        }
    }
}

#[component]
pub fn RichText(tokens: Vec<GitTextToken>) -> Element {
    rsx! {
        for (index , token) in tokens.into_iter().enumerate() {
            Fragment { key: "{index}",
                if let Some(href) = token.href {
                    Link { href: href.clone(), target: "_blank", rel: "noreferrer", tooltip: href, "{token.text}" }
                } else {
                    "{token.text}"
                }
            }
        }
    }
}

pub const LIST_PAGE: usize = 10;

pub fn list_step(key: &str, modified: bool, current: Option<usize>, count: usize, page: usize) -> Option<usize> {
    if count == 0 || modified {
        return None;
    }
    let last = count - 1;
    let at = current.map(|at| at.min(last));
    match key {
        "ArrowDown" => Some(at.map_or(0, |at| (at + 1).min(last))),
        "ArrowUp" => Some(at.map_or(last, |at| at.saturating_sub(1))),
        "PageDown" => Some(at.map_or(page.saturating_sub(1), |at| at + page).min(last)),
        "PageUp" => Some(at.unwrap_or(count).saturating_sub(page)),
        "Home" => Some(0),
        "End" => Some(last),
        _ => None,
    }
}

pub fn pressed_step(event: &KeyboardEvent, current: Option<usize>, count: usize) -> Option<usize> {
    let keys = event.modifiers();
    list_step(&event.key().to_string(), keys.meta() || keys.ctrl() || keys.alt(), current, count, LIST_PAGE)
}

pub fn is_menu_key(key: &str, shift: bool) -> bool {
    key == "ContextMenu" || (shift && key == "F10")
}

pub fn scroll_near(element: &web_sys::Element) {
    let options = ScrollIntoViewOptions::new();
    options.set_block(ScrollLogicalPosition::Nearest);
    element.scroll_into_view_with_scroll_into_view_options(&options);
}

#[derive(Clone, Copy, PartialEq)]
pub struct ListKeys {
    pub reference: ElementRef,
    pub on_key_down: EventHandler<KeyboardEvent>,
}

pub fn use_list_keys(count: usize, current: Option<usize>, mut on_pick: impl FnMut(usize) + 'static) -> ListKeys {
    let reference = use_element();
    use_layout(current, move || {
        if let Some(row) = reference.element().and_then(|list| list.query_selector("[aria-selected=\"true\"]").ok().flatten()) {
            scroll_near(&row);
        }
    });
    let on_key_down = use_callback(move |event: KeyboardEvent| {
        if let Some(next) = pressed_step(&event, current, count) {
            event.prevent_default();
            on_pick(next);
        }
    });
    ListKeys { reference, on_key_down }
}

#[component]
pub fn PlannedPath(location: String, blocked: bool, on_change: Option<EventHandler<()>>) -> Element {
    rsx! {
        div { class: "git-planned-path", "data-blocked": "{blocked}",
            Text { r#type: TextType::Supporting, color: TextColor::Secondary, {t!("Will be created at")} }
            Code { color: TextColor::Secondary, class: "git-planned-path-value truncate", title: "{location}", "{location}" }
            if let Some(on_change) = on_change {
                Button { size: Size::Sm, variant: ButtonVariant::Ghost, on_click: move |_| on_change.call(()), {t!("Change…")} }
            }
        }
    }
}

pub fn absolute(root: &str, path: &str) -> String {
    format!("{}/{path}", root.strip_suffix('/').unwrap_or(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str) -> GitCommitPerson {
        GitCommitPerson { name: name.to_owned(), email: format!("{name}@example.com"), avatar: None, role: "Author".to_owned() }
    }

    #[test]
    fn 경로를_폴더와_이름으로_가른다() {
        assert_eq!(split_path("soguem-ui/src/views.rs"), ("soguem-ui/src/", "views.rs"));
        assert_eq!(split_path("README.md"), ("", "README.md"));
        assert_eq!(split_path("가/나.txt"), ("가/", "나.txt"));
        assert_eq!(split_path("/뿌리"), ("/", "뿌리"));
    }

    #[test]
    fn 셋까지는_다_보이고_넘치면_둘과_나머지_수를_보인다() {
        let people: Vec<_> = ["a", "b", "c", "d"].map(person).to_vec();
        assert_eq!(stacked(&people[..3]).0.len(), 3);
        assert!(stacked(&people[..3]).1.is_empty());
        let (shown, hidden) = stacked(&people);
        assert_eq!((shown.len(), hidden.len()), (2, 2));
        assert_eq!(person_title(&people[0]), "a <a@example.com> · Author");
    }

    #[test]
    fn 실패한_그림은_다섯_분_동안_다시_부르지_않는다() {
        assert!(!is_failing("x.png", 1_000));
        mark_failing("x.png".to_owned(), 1_000);
        assert!(is_failing("x.png", 1_000 + RETRY_MS));
        assert!(!is_failing("x.png", 1_001 + RETRY_MS));
    }

    #[test]
    fn 열쇠와_경로가_원본과_같다() {
        let golden: serde_json::Value = serde_json::from_str(include_str!("../tests/golden/keys.json")).unwrap();
        let steps: Vec<(String, u8, i64, usize, Option<usize>)> = serde_json::from_value(golden["steps"].clone()).unwrap();
        for (key, bits, at, count, next) in steps {
            assert_eq!(list_step(&key, bits != 0, usize::try_from(at).ok(), count, 10), next, "{key} {bits} {at} {count}");
        }
        let menus: Vec<(String, bool, bool)> = serde_json::from_value(golden["menus"].clone()).unwrap();
        for (key, shift, opens) in menus {
            assert_eq!(is_menu_key(&key, shift), opens, "{key} {shift}");
        }
        let paths: Vec<(String, String, String)> = serde_json::from_value(golden["paths"].clone()).unwrap();
        for (root, path, whole) in paths {
            assert_eq!(absolute(&root, &path), whole, "{root} {path}");
        }
    }

    #[test]
    fn 목록_열쇠가_줄을_옮긴다() {
        let step = |key, current, count| list_step(key, false, current, count, LIST_PAGE);
        assert_eq!(step("ArrowDown", None, 5), Some(0));
        assert_eq!(step("ArrowDown", Some(4), 5), Some(4));
        assert_eq!(step("ArrowUp", None, 5), Some(4));
        assert_eq!(step("ArrowUp", Some(0), 5), Some(0));
        assert_eq!(step("PageDown", None, 30), Some(9));
        assert_eq!(step("PageDown", Some(3), 30), Some(13));
        assert_eq!(step("PageDown", Some(25), 30), Some(29));
        assert_eq!(step("PageUp", None, 30), Some(20));
        assert_eq!(step("PageUp", Some(3), 30), Some(0));
        assert_eq!(step("Home", Some(3), 30), Some(0));
        assert_eq!(step("End", Some(3), 30), Some(29));
        assert_eq!(step("ArrowUp", Some(9), 5), Some(3));
        assert_eq!(step("a", Some(1), 5), None);
        assert_eq!(step("ArrowDown", None, 0), None);
        assert_eq!(list_step("ArrowDown", true, None, 5, LIST_PAGE), None);
    }

    #[test]
    fn 메뉴_열쇠는_메뉴키와_시프트_에프십이다() {
        assert!(is_menu_key("ContextMenu", false));
        assert!(is_menu_key("F10", true));
        assert!(!is_menu_key("F10", false));
    }

    #[test]
    fn 절대_경로에_빗금이_겹치지_않는다() {
        assert_eq!(absolute("/a/b/", "c.txt"), "/a/b/c.txt");
        assert_eq!(absolute("/a/b", "c.txt"), "/a/b/c.txt");
    }
}
