use std::cell::RefCell;
use std::rc::Rc;

use dioxus::core::ScopeId;
use dioxus::prelude::*;
use indexmap::IndexMap;
use soguem_ui::session_links::{session_links, session_links_from};
use ui_session::{InAppLink, InAppLinkOpener};

fn in_app<T>(run: impl FnOnce() -> T) -> T {
    let mut dom = VirtualDom::new(VNode::empty);
    dom.rebuild_in_place();
    dom.in_scope(ScopeId::APP, run)
}

fn link(url: &str, beside: bool) -> InAppLink {
    InAppLink { url: url.to_owned(), beside }
}

#[test]
fn 켠_모듈에_명세_순서로_묻고_처음_받은_모듈이_연다() {
    in_app(|| {
        let opened: Rc<RefCell<Vec<String>>> = Rc::default();
        let taking = |id: &'static str, prefix: &'static str| -> InAppLinkOpener {
            let opened = opened.clone();
            Callback::new(move |InAppLink { url, beside }| {
                if !url.starts_with(prefix) {
                    return false;
                }
                opened.borrow_mut().push(format!("{id}:{url}:{beside}"));
                true
            })
        };
        let table = IndexMap::from([("meetings".to_owned(), taking("meetings", "https://meet.example/")), ("wiki".to_owned(), taking("wiki", "https://"))]);
        let open = session_links_from(&[("wiki".to_owned(), false), ("meetings".to_owned(), true)], &table).expect("여는 모듈이 있다");
        assert!(open.call(link("https://meet.example/x", true)));
        assert!(!open.call(link("https://github.com/a/b", false)));
        assert_eq!(*opened.borrow(), ["meetings:https://meet.example/x:true"]);
    });
}

#[test]
fn 받을_모듈이_없으면_자리를_비운다() {
    assert!(session_links(&[("meetings".to_owned(), false)]).is_none());
    assert!(session_links(&[]).is_none());
}
