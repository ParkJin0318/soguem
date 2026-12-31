mod workspace;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexSet;
use server_session::{AttentionNotice, AttentionRequest, FOCUS_LEASE_MS, SessionAttention, SessionAttentionInit};
use shared_protocol::{SessionNotificationKind, SessionNotificationLevel, SessionNotificationLevels};
use workspace::run;

fn banners() -> SessionNotificationLevels {
    let level = SessionNotificationLevel::Banner;
    SessionNotificationLevels { permission: level, idle: level, question: level }
}

fn request(kind: SessionNotificationKind, session_id: &str, session_title: &str, detail: &'static str) -> AttentionRequest {
    AttentionRequest {
        kind,
        session_id: session_id.into(),
        session_title: session_title.into(),
        title: None,
        detail: Rc::new(move || detail.to_owned()),
        summary: None,
        still_waiting: None,
    }
}

#[test]
fn 보고_있는_세션은_알리지_않다가_보고가_끊긴_채_45초가_지나면_알린다() {
    run(async {
        let now = Rc::new(Cell::new(1_000_000));
        let notices: Rc<RefCell<Vec<AttentionNotice>>> = Rc::default();
        let (kept, clock) = (notices.clone(), now.clone());
        let mut init = SessionAttentionInit::new(banners, |_| {}, move |notice| kept.borrow_mut().push(notice));
        init.now = Some(Rc::new(move || clock.get()));
        let attention = SessionAttention::new(init);
        let idle = || request(SessionNotificationKind::Idle, "s1", "정리", "끝났습니다");
        attention.view("screen", Some("s1"));
        attention.focus(true);
        attention.raise(idle());
        assert!(notices.borrow().is_empty());
        now.set(now.get() + FOCUS_LEASE_MS - 1_000);
        attention.focus(true);
        now.set(now.get() + FOCUS_LEASE_MS - 1_000);
        attention.raise(idle());
        assert!(notices.borrow().is_empty());
        now.set(now.get() + 2_000);
        attention.raise(idle());
        assert_eq!(notices.borrow().iter().map(|notice| notice.body.clone()).collect::<Vec<_>>(), ["정리 — 끝났습니다"]);
    });
}

#[test]
fn 알린_세션을_사람이_보거나_세션이_없어지면_그_세션의_알림을_거둔다() {
    run(async {
        let retracted: Rc<RefCell<Vec<String>>> = Rc::default();
        let kept = retracted.clone();
        let mut init = SessionAttentionInit::new(banners, |_| {}, |_| {});
        init.retract = Some(Rc::new(move |session_id| kept.borrow_mut().push(session_id.to_owned())));
        let attention = SessionAttention::new(init);
        attention.raise(request(SessionNotificationKind::Idle, "s1", "정리", "끝났습니다"));
        attention.raise(request(SessionNotificationKind::Permission, "s2", "배포", "Bash"));
        attention.view("screen", Some("s3"));
        attention.focus(true);
        assert!(retracted.borrow().is_empty());
        attention.view("screen", Some("s1"));
        assert_eq!(*retracted.borrow(), ["s1"]);
        attention.retain(&IndexSet::from(["s1".to_owned(), "s3".to_owned()]));
        assert_eq!(*retracted.borrow(), ["s1", "s2"]);
    });
}
