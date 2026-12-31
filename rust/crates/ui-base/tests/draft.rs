use serde::Serialize;
use serde_json::json;
use ui_base::{Draft, adopt_saved, deep_equal, edit, is_dirty};

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Repo {
    path: String,
    channel: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Sample {
    path: String,
    repos: Vec<Repo>,
    live: bool,
}

fn repo(path: &str) -> Repo {
    Repo { path: path.into(), channel: String::new() }
}

fn saved() -> Sample {
    Sample { path: "/a".into(), repos: vec![repo("/r")], live: true }
}

#[derive(Serialize)]
struct Gap {
    a: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    b: Option<i64>,
}

#[test]
fn deep_equal_키_순서는_보지_않고_값_배열_순서는_본다() {
    assert!(deep_equal(&json!({ "a": 1, "b": [1, 2] }), &json!({ "b": [1, 2], "a": 1 })));
    assert!(!deep_equal(&json!({ "a": 1, "b": [1, 2] }), &json!({ "a": 1, "b": [2, 1] })));
    assert!(!deep_equal(&json!({ "a": 1 }), &json!({ "a": 1, "b": 2 })));
    assert!(deep_equal(&json!(Gap { a: 1, b: None }), &json!({ "a": 1 })));
    assert!(!deep_equal(&json!([]), &json!({})));
    assert!(!deep_equal(&json!(null), &json!({})));
}

#[test]
fn 초안_처음_받은_값은_초안이_되고_깨끗하다() {
    let state = adopt_saved(None, saved());
    assert_eq!(state.draft, saved());
    assert!(!is_dirty(&state));
}

#[test]
fn 초안_고치면_더러워지고_되돌리면_다시_깨끗하다() {
    let state = adopt_saved(None, saved());
    let edited = edit(&state, |draft| {
        let mut next = draft.clone();
        next.repos.push(repo(""));
        next
    });
    assert!(is_dirty(&edited));
    let back = edit(&edited, |draft| Sample { repos: draft.repos[..1].to_vec(), ..draft.clone() });
    assert!(!is_dirty(&back));
}

#[test]
fn 초안_손대지_않은_초안은_새로_내려온_값을_따라간다() {
    let next = Sample { path: "/b".into(), ..saved() };
    assert_eq!(adopt_saved(Some(&adopt_saved(None, saved())), next.clone()), Draft { base: next.clone(), draft: next });
}

#[test]
fn 초안_편집_중인_초안은_새_값이_내려와도_남는다() {
    let edited = edit(&adopt_saved(None, saved()), |draft| Sample { live: false, ..draft.clone() });
    let after = adopt_saved(Some(&edited), Sample { path: "/b".into(), ..saved() });
    assert!(!after.draft.live);
    assert_eq!(after.draft.path, "/a");
    assert!(is_dirty(&after));
}

#[test]
fn 초안_저장한_값이_그대로_내려오면_깨끗해진다() {
    let edited = edit(&adopt_saved(None, saved()), |draft| Sample { live: false, ..draft.clone() });
    let after = adopt_saved(Some(&edited), edited.draft.clone());
    assert!(!is_dirty(&after));
}
