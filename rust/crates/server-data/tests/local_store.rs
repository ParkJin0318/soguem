mod support;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use jskit::time;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use server_data::{EntityKind, Field, LocalStore, Where};
use shared_base::to_iso;
use support::alone;
use zodlite::{Schema, number, object, shape, string};

const ADDON: EntityKind = EntityKind::Addon;
const MEETING: EntityKind = EntityKind::Meeting;
const CUTOFF: i64 = 1_770_000_000 * 1000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
}

fn row_schema() -> Schema {
    object(shape! {
        "id": string(), "status": string().optional(), "createdAt": string().optional(), "title": string().optional(),
    })
}

fn with_status(id: &str, status: &str) -> Row {
    Row { id: id.into(), status: Some(status.into()), ..Default::default() }
}

fn dated(id: &str, at: i64) -> Row {
    Row { id: id.into(), created_at: Some(to_iso(at)), ..Default::default() }
}

fn titled(id: &str, title: &str) -> Row {
    Row { id: id.into(), title: Some(title.into()), ..Default::default() }
}

fn rows(store: &LocalStore, filter: Option<&Where>) -> Vec<Row> {
    store.fetch_all(ADDON, &row_schema(), filter).unwrap()
}

fn ids(rows: &[Row]) -> BTreeSet<&str> {
    rows.iter().map(|row| row.id.as_str()).collect()
}

fn fetch(store: &LocalStore, id: &str) -> Option<Row> {
    store.fetch(ADDON, id, &row_schema()).unwrap()
}

fn status(value: &str) -> Where {
    Where::Equals { field: Field::Status, equals: value.into() }
}

fn since(at: i64) -> Where {
    Where::AtOrAfter { field: Field::CreatedAt, at_or_after: at }
}

fn retitle(title: &str, keep: bool) -> impl FnOnce(&mut Row) -> bool {
    move |live| {
        live.title = Some(title.to_owned());
        keep
    }
}

#[test]
fn status_query_matches_in_memory_filter() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    for (index, status) in ["pending", "pending", "approved", "rejected"].into_iter().enumerate() {
        store.upsert(ADDON, &with_status(&format!("r{index}"), status)).unwrap();
    }
    let pending = rows(&store, Some(&status("pending")));
    let mut expected = rows(&store, None);
    expected.retain(|each| each.status.as_deref() == Some("pending"));

    assert_eq!(pending.len(), 2);
    assert_eq!(ids(&pending), ids(&expected));
    assert_eq!(store.count(ADDON, Some(&status("pending"))).unwrap(), 2);
}

#[test]
fn delete_all_removes_rows_outside_allowed_values() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    for (id, kind) in [("keep", "current"), ("draft", "commDraft"), ("stage", "development")] {
        store.upsert(ADDON, &json!({ "id": id, "kind": kind })).unwrap();
    }
    assert_eq!(store.delete_all(ADDON, "kind", &["current".to_owned()]).unwrap(), 2);
    assert_eq!(store.count(ADDON, None).unwrap(), 1);
}

#[test]
fn range_query_includes_boundary_and_skips_older_rows() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    for (id, offset) in [("before", -1), ("at", 0), ("after", 1)] {
        store.upsert(ADDON, &dated(id, CUTOFF + offset * 1000)).unwrap();
    }
    assert_eq!(ids(&rows(&store, Some(&since(CUTOFF)))), BTreeSet::from(["at", "after"]));
}

#[test]
fn range_query_on_optional_field_skips_null_rows() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    store.upsert(ADDON, &dated("dated", CUTOFF)).unwrap();
    store.upsert(ADDON, &Row { id: "undated".into(), ..Default::default() }).unwrap();
    let found = rows(&store, Some(&since(CUTOFF)));
    assert_eq!(found.iter().map(|each| each.id.as_str()).collect::<Vec<_>>(), ["dated"]);
}

#[test]
fn range_query_partitions_by_day_boundary() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    let current = time::now_ms();
    let day = shared_base::time_text::local_day_stamp(current);
    let parts: Vec<i64> = day.split('-').map(|part| part.parse().unwrap()).collect();
    let day_start = time::from_local(parts[0], parts[1], parts[2], 0, 0, 0).unwrap();
    store.upsert(ADDON, &dated("yesterday", day_start - 3_600_000)).unwrap();
    store.upsert(ADDON, &dated("today", current)).unwrap();
    let found = rows(&store, Some(&since(day_start)));
    assert_eq!(found.iter().map(|each| each.id.as_str()).collect::<Vec<_>>(), ["today"]);
}

#[test]
fn unmatched_value_returns_empty() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    store.upsert(ADDON, &with_status("x", "pending")).unwrap();
    assert_eq!(rows(&store, Some(&status("없는상태"))), []);
}

fn stamped(store: &LocalStore) -> Vec<String> {
    let mut keys: Vec<String> = store.stamps(MEETING).unwrap().into_keys().collect();
    keys.sort();
    keys
}

#[test]
fn same_length_edit_in_same_millisecond_still_changes_stamp() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    store.upsert(MEETING, &titled("m1", "옛 제목")).unwrap();
    let before = store.stamps(MEETING).unwrap();
    store.upsert(MEETING, &titled("m1", "새 제목")).unwrap();
    let after = store.stamps(MEETING).unwrap();
    assert_ne!(before["m1"], after["m1"]);
}

#[test]
fn stamps_track_insert_and_delete() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    assert!(store.stamps(MEETING).unwrap().is_empty());

    store.upsert(MEETING, &titled("m1", "하나")).unwrap();
    assert_eq!(stamped(&store), ["m1"]);

    store.upsert(MEETING, &titled("m2", "둘")).unwrap();
    assert_eq!(stamped(&store), ["m1", "m2"]);

    store.delete(MEETING, "m1").unwrap();
    assert_eq!(stamped(&store), ["m2"]);
}

#[test]
fn untouched_row_keeps_its_stamp() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    store.upsert(MEETING, &titled("m1", "그대로")).unwrap();
    store.upsert(MEETING, &titled("m2", "바뀔 것")).unwrap();
    let before = store.stamps(MEETING).unwrap();
    store.upsert(MEETING, &titled("m2", "바뀜")).unwrap();
    let after = store.stamps(MEETING).unwrap();
    assert_eq!(before["m1"], after["m1"]);
    assert_ne!(before["m2"], after["m2"]);
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Counted {
    id: String,
    n: i64,
}

fn counted() -> Schema {
    object(shape! { "id": string(), "n": number() })
}

#[test]
fn mutate_는_없는_행에_쓰지_않는다() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    let changed = store.mutate(ADDON, "없음", &counted(), |value: &mut Counted| {
        value.n = 1;
        true
    });
    assert_eq!(changed.unwrap(), None);
    assert_eq!(store.count(ADDON, None).unwrap(), 0);
}

#[test]
fn mutate_의_apply_가_false_면_쓰지_않는다_test_and_set() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    store.upsert(ADDON, &json!({ "id": "a", "n": 0 })).unwrap();
    let claim = || {
        let changed = store.mutate(ADDON, "a", &counted(), |value: &mut Counted| {
            if value.n != 0 {
                return false;
            }
            value.n = 1;
            true
        });
        changed.unwrap()
    };
    assert!(claim().is_some());
    assert!(claim().is_none());
    assert_eq!(store.fetch::<Counted>(ADDON, "a", &counted()).unwrap().unwrap().n, 1);
}

#[test]
fn 스키마를_통과하지_못한_행은_결과에서_빠지고_알림이_간다() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    store.upsert(ADDON, &json!({ "id": "good", "n": 1 })).unwrap();
    store.upsert(ADDON, &json!({ "id": "bad", "n": "문자열" })).unwrap();
    let failures = Rc::new(RefCell::new(Vec::new()));
    let told = failures.clone();
    store.set_on_decode_failure(move |_, id, _| told.borrow_mut().push(id.to_owned()));
    let found: Vec<Value> = store.fetch_all(ADDON, &counted(), None).unwrap();
    assert_eq!(found, [json!({ "id": "good", "n": 1 })]);
    assert_eq!(*failures.borrow(), ["bad"]);
}

#[test]
fn crud_round_trip() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    store.upsert(ADDON, &titled("r1", "테스트 행")).unwrap();
    assert_eq!(fetch(&store, "r1").unwrap().title.as_deref(), Some("테스트 행"));

    store.upsert(ADDON, &titled("r1", "수정됨")).unwrap();
    let all = rows(&store, None);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].title.as_deref(), Some("수정됨"));

    store.delete(ADDON, "r1").unwrap();
    assert_eq!(store.count(ADDON, None).unwrap(), 0);
}

#[test]
fn mutate_applies_to_stored_row() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    store.upsert(ADDON, &titled("r1", "원본")).unwrap();
    let saved = store.mutate(ADDON, "r1", &row_schema(), retitle("수정됨", true)).unwrap();
    assert_eq!(saved.unwrap().title.as_deref(), Some("수정됨"));
    assert_eq!(fetch(&store, "r1").unwrap().title.as_deref(), Some("수정됨"));
}

#[test]
fn mutate_on_deleted_row_writes_nothing() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    assert_eq!(store.mutate(ADDON, "사라진-행", &row_schema(), retitle("되살아남", true)).unwrap(), None);
    assert_eq!(store.count(ADDON, None).unwrap(), 0);

    store.upsert(ADDON, &titled("r1", "도중에 지워짐")).unwrap();
    store.delete(ADDON, "r1").unwrap();
    assert_eq!(store.mutate(ADDON, "r1", &row_schema(), retitle("결과", true)).unwrap(), None);
    assert_eq!(store.count(ADDON, None).unwrap(), 0);
}

#[test]
fn mutate_veto_leaves_row_untouched() {
    let _alone = alone();
    let store = LocalStore::temporary().unwrap();
    store.upsert(ADDON, &titled("r1", "원본")).unwrap();
    assert_eq!(store.mutate(ADDON, "r1", &row_schema(), retitle("덮어씀", false)).unwrap(), None);
    assert_eq!(fetch(&store, "r1").unwrap().title.as_deref(), Some("원본"));
}
