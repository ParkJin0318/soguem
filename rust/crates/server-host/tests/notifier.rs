mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use jskit::err;
use jskit::rt::{self, ready};
use serde_json::{Value, json};
use server_data::NotificationSink;
use server_host::{AppNotifier, AppNotifierInit, SessionAttentionNotice};
use support::run;

struct Recorder {
    notifier: Rc<AppNotifier>,
    emitted: Rc<RefCell<Vec<(String, Value)>>>,
    reloads: Rc<Cell<usize>>,
}

fn recorder() -> Recorder {
    let (emitted, reloads) = (Rc::new(RefCell::new(Vec::new())), Rc::new(Cell::new(0)));
    let (own, count) = (emitted.clone(), reloads.clone());
    let notifier = AppNotifier::new(AppNotifierInit {
        emit: Rc::new(move |topic, value| own.borrow_mut().push((topic.to_owned(), value))),
        reload: Some(Rc::new(move || {
            count.set(count.get() + 1);
            ready(Ok(()))
        })),
    });
    Recorder { notifier, emitted, reloads }
}

fn attention(title: &str, body: &str, session_id: &str) -> SessionAttentionNotice {
    SessionAttentionNotice { title: title.to_owned(), body: body.to_owned(), session_id: session_id.to_owned() }
}

#[test]
fn 실행_알림은_본문이_완결된_문장이라_제목은_종류_표시뿐이다() {
    run(async {
        let Recorder { notifier, emitted, reloads } = recorder();
        notifier.notice("미팅 정리가 끝났습니다.").await;
        rt::sleep(0).await;
        assert_eq!(*emitted.borrow(), [("notification".to_owned(), json!({ "kind": "notice", "title": "실행 알림", "body": "미팅 정리가 끝났습니다." }))]);
        assert_eq!(reloads.get(), 1);
    });
}

#[test]
fn 세션_알림은_세션_탭의_그_세션을_가리킨다() {
    run(async {
        let Recorder { notifier, emitted, reloads } = recorder();
        notifier.session_attention(attention("응답 완료", "로그 정리 — 정리했습니다", "s1"));
        notifier.session_attention(attention("권한 요청", "배포 준비 — Bash 사용을 허락해 주십시오", "s2"));
        assert_eq!(
            emitted.borrow().iter().map(|(_, value)| value.clone()).collect::<Vec<_>>(),
            [
                json!({ "kind": "session", "title": "응답 완료", "body": "로그 정리 — 정리했습니다", "sessionID": "s1", "section": "session", "group": "session:s1" }),
                json!({ "kind": "session", "title": "권한 요청", "body": "배포 준비 — Bash 사용을 허락해 주십시오", "sessionID": "s2", "section": "session", "group": "session:s2" }),
            ]
        );
        assert_eq!(reloads.get(), 0);
    });
}

#[test]
fn 세션_알림을_거두면_그_세션의_묶음을_닫는_사건을_낸다() {
    run(async {
        let Recorder { notifier, emitted, .. } = recorder();
        notifier.retract_session("s1");
        assert_eq!(*emitted.borrow(), [("notification.retract".to_owned(), json!({ "group": "session:s1" }))]);
    });
}

#[test]
fn 스냅샷_갱신이_실패해도_알림을_보낸_쪽으로_던지지_않는다() {
    run(async {
        let notifier = AppNotifier::new(AppNotifierInit { emit: Rc::new(|_, _| {}), reload: Some(Rc::new(|| ready(Err(err!("reload"))))) });
        notifier.notice("알림").await;
        rt::sleep(0).await;
    });
}
