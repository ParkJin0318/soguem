use std::rc::Rc;

use server_session::diff_items;
use shared_session::{ConversationItem, new_conversation_item};

use crate::support::assert_same_items;

fn item(id: &str) -> Rc<ConversationItem> {
    worded(id, id)
}

fn worded(id: &str, text: &str) -> Rc<ConversationItem> {
    Rc::new(new_conversation_item(id, crate::support::user_content(text)))
}

#[test]
fn 뒤에_붙기만_하면_ids_없이_새_항목만_싣는다() {
    let (a, b) = (item("a"), item("b"));
    let patch = diff_items(std::slice::from_ref(&a), &[a.clone(), b.clone()]).unwrap();
    assert_eq!(patch.ids, None);
    assert_same_items(&patch.upsert, &[b]);
}

#[test]
fn 같은_자리의_항목이_새_객체로_바뀌면_그것만_싣는다() {
    let (a, b, b2) = (item("a"), item("b"), worded("b", "고친 글"));
    let patch = diff_items(&[a.clone(), b], &[a, b2.clone()]).unwrap();
    assert_eq!(patch.ids, None);
    assert_same_items(&patch.upsert, &[b2]);
}

#[test]
fn 바뀐_것이_없으면_없음을_준다_순번을_올리지_않는다() {
    let a = item("a");
    assert!(diff_items(std::slice::from_ref(&a), std::slice::from_ref(&a)).is_none());
}

#[test]
fn 가운데_끼거나_빠지면_전체_순서와_새_항목을_싣는다() {
    let (a, b, c) = (item("a"), item("b"), item("c"));
    let ids = |names: &[&str]| Some(names.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>());
    let added = diff_items(&[a.clone(), c.clone()], &[a.clone(), b.clone(), c.clone()]).unwrap();
    assert_eq!(added.ids, ids(&["a", "b", "c"]));
    assert_same_items(&added.upsert, std::slice::from_ref(&b));
    let removed = diff_items(&[a.clone(), b, c.clone()], &[a, c]).unwrap();
    assert_eq!(removed.ids, ids(&["a", "c"]));
    assert_same_items(&removed.upsert, &[]);
}

#[test]
fn 내용이_같아도_새_객체면_싣는다_내용은_견주지_않는다() {
    assert_eq!(diff_items(&[item("a")], &[item("a")]).unwrap().upsert.len(), 1);
}
