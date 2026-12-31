use shared_base::*;

fn group(id: &str, title: &str, sections: &[&str]) -> SidebarGroup {
    SidebarGroup { id: id.to_owned(), title: title.to_owned(), sections: owned(sections) }
}

fn owned(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

fn grouped() -> Vec<SidebarGroup> {
    vec![group("tools", "도구", &["calendar", "meetings", "wiki"]), group("dev", "개발", &["session", "git"]), group("misc", "기타", &["plugins", "usage"])]
}

fn ids(groups: &[SidebarGroup]) -> Vec<String> {
    groups.iter().map(|group| format!("{}:{}", group.id, group.sections.join(","))).collect()
}

fn group_ids(groups: &[SidebarGroup]) -> Vec<&str> {
    groups.iter().map(|group| group.id.as_str()).collect()
}

fn sorted<T: Ord>(values: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut values: Vec<T> = values.into_iter().collect();
    values.sort();
    values
}

fn sections(groups: &[SidebarGroup]) -> Vec<String> {
    sorted(groups.iter().flat_map(|group| group.sections.clone()))
}

#[test]
fn 기본_구조는_이름_없는_묶음_하나에_모든_탭을_한_번씩_담는다() {
    let all = sorted(MODULE_CATALOG.iter().flat_map(|spec| spec.sections.iter().map(|section| section.id.clone())));
    let default = default_sidebar();
    assert_eq!(default.iter().map(|group| group.title.as_str()).collect::<Vec<_>>(), [""]);
    assert_eq!(sections(&default), all);
    assert_eq!(normalize_sidebar(Some(&grouped())), grouped());
}

#[test]
fn 모르는_탭_겹친_탭은_버리고_빠진_탭은_기본_묶음에_붙인다() {
    let saved = [group("tools", "도구", &["wiki", "github", "없는-탭", "build", "wiki"]), group("mine", "내 것", &["session"])];
    let groups = normalize_sidebar(Some(&saved));
    assert_eq!(groups[0], group("tools", "도구", &["wiki", "meetings", "calendar"]));
    assert_eq!(groups[1], group("mine", "내 것", &["session", "plugins", "git", "usage"]));
    assert_eq!(sections(&groups), sections(&default_sidebar()));
}

#[test]
fn 묶음이_없는_저장_값은_기본_구조로_읽는다() {
    assert_eq!(normalize_sidebar(Some(&[])), default_sidebar());
    assert_eq!(normalize_sidebar(None), default_sidebar());
}

#[test]
fn 켠_모듈의_탭만_보이고_빈_묶음은_빠진다() {
    let on = owned(&["sessions", "wiki"]);
    assert_eq!(ids(&visible_sidebar(&grouped(), &on)), ["tools:wiki", "dev:session"]);
    assert_eq!(ids(&visible_sidebar(&default_sidebar(), &on)), ["main:wiki,session"]);
    assert!(visible_sidebar(&grouped(), &[]).is_empty());
    assert_eq!(ids(&visible_sidebar(&grouped(), &MODULE_IDS)), ids(&grouped()));
    assert_eq!(ids(&visible_sidebar(&[group("old", "", &["github", "wiki"])], &owned(&["wiki"]))), ["old:wiki"]);
}

#[test]
fn 탭을_다른_묶음의_탭_앞이나_끝으로_옮긴다() {
    let moved = move_section(&grouped(), "session", "tools", Some("wiki"));
    assert_eq!(ids(&moved)[..2], ["tools:calendar,meetings,session,wiki", "dev:git"]);
    assert_eq!(ids(&move_section(&moved, "session", "misc", None))[2], "misc:plugins,usage,session");
    assert_eq!(move_section(&grouped(), "session", "없는-묶음", None), grouped());
}

#[test]
fn 묶음을_옮기고_지우면_탭이_이웃_묶음으로_간다() {
    assert_eq!(group_ids(&move_group(&grouped(), "misc", Some("tools"))), ["misc", "tools", "dev"]);
    assert_eq!(group_ids(&move_group(&grouped(), "tools", None)), ["dev", "misc", "tools"]);
    assert_eq!(ids(&remove_group(&grouped(), "dev")), ["tools:calendar,meetings,wiki,session,git", "misc:plugins,usage"]);
    assert_eq!(ids(&remove_group(&grouped(), "tools"))[0], "dev:session,git,calendar,meetings,wiki");
    let one = remove_group(&remove_group(&grouped(), "dev"), "misc");
    assert_eq!(remove_group(&one, "tools"), one);
}

fn modules(groups: &[FeatureGroup]) -> Vec<ModuleID> {
    let features = groups.iter().flat_map(|group| &group.features);
    features.flat_map(|feature| std::iter::once(&feature.module).chain(&feature.children)).cloned().collect()
}

#[test]
fn 사이드바_탭의_차례를_따르고_탭_없는_모듈은_부모_탭_아래에_선다() {
    let tree = feature_tree(&grouped());
    assert_eq!(tree.iter().map(|group| group.title.as_str()).collect::<Vec<_>>(), ["도구", "개발", "기타"]);
    assert_eq!(tree[1].features.iter().map(|feature| feature.section.as_deref()).collect::<Vec<_>>(), [Some("session"), Some("git")]);
    let first = &tree[1].features[0];
    assert_eq!((first.module.as_str(), first.section.as_deref()), ("sessions", Some("session")));
    assert_eq!(first.children, ["genui", "devices", "desktop", "browser", "remote"]);
    assert_eq!(sorted(modules(&tree)), sorted(MODULE_IDS.iter().cloned()));
}

#[test]
fn 모든_모듈이_꼭_한_번_나오고_탭이_없는_묶음은_빠진다() {
    let mut groups = grouped();
    groups.push(group("empty", "빈 묶음", &[]));
    let tree = feature_tree(&groups);
    assert_eq!(tree.iter().map(|group| group.id.as_str()).collect::<Vec<_>>(), ["tools", "dev", "misc"]);
    assert_eq!(modules(&feature_tree(&default_sidebar())).len(), MODULE_IDS.len());
}

#[test]
fn 온보딩의_갈래_구조는_갈래마다_기본_구조의_차례로_모든_탭을_담는다() {
    assert_eq!(ids(&category_sidebar()), ["dev:session,git,plugins,usage", "tools:calendar,meetings,wiki"]);
    assert_eq!(normalize_sidebar(Some(&category_sidebar())), category_sidebar());
}
