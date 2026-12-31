mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use jskit::rt::{self, Deferred, LocalFuture, boxed, ready};
use jskit::{Result, bail, err};
use serde::Deserialize;
use serde_json::json;
use server_data::{EntityKind, LocalStore, NotificationSink};
use server_host::{AppModule, BaseServices, NamedModule, Parts};
use shared_protocol::{INTEGRATION_SETTINGS_ID, IntegrationSettings, integration_settings_schema};
use support::*;
use zodlite::{number, object, shape, unknown};

#[derive(Deserialize)]
struct Add {
    n: i64,
}

type Log = Rc<RefCell<Vec<String>>>;

fn log() -> Log {
    Log::default()
}

fn note(log: &Log, text: &str) -> impl Fn() + 'static {
    let (log, text) = (log.clone(), text.to_owned());
    move || log.borrow_mut().push(text.clone())
}

fn saved(store: &LocalStore) -> Option<IntegrationSettings> {
    store.fetch(EntityKind::Setting, INTEGRATION_SETTINGS_ID, &integration_settings_schema()).unwrap()
}

fn counter() -> (Rc<Cell<usize>>, impl Fn() + 'static) {
    let count = Rc::new(Cell::new(0));
    let own = count.clone();
    (count, move || own.set(own.get() + 1))
}

mod publish_값이_같으면_발행하지_않는다 {
    use super::*;

    #[test]
    fn 직전_값과_직렬화가_같으면_보내지_않고_달라지면_보낸다() {
        run(async {
            let Made { host, server, .. } = make();
            host.publish("x", &json!({ "a": 1, "list": [1, 2] }));
            host.publish("x", &json!({ "a": 1, "list": [1, 2] }));
            assert_eq!(server.count("x"), 1);
            host.publish("x", &json!({ "a": 2, "list": [1, 2] }));
            assert_eq!(server.count("x"), 2);
            host.publish("x", &json!({ "a": 1, "list": [1, 2] }));
            assert_eq!(server.count("x"), 3);
        });
    }

    #[test]
    fn 주제마다_따로_비교한다() {
        run(async {
            let Made { host, server, .. } = make();
            host.publish("x", &1);
            host.publish("y", &1);
            assert_eq!(server.published().into_iter().map(|entry| entry.topic).collect::<Vec<_>>(), ["x", "y"]);
        });
    }

    #[test]
    fn emit_은_비교_없이_매번_보낸다() {
        run(async {
            let Made { host, server, .. } = make();
            host.emit("tick", &1);
            host.emit("tick", &1);
            assert_eq!(server.emitted().len(), 2);
        });
    }
}

mod intent_인자_검증 {
    use super::*;

    #[test]
    fn 스키마를_통과한_인자만_핸들러에_닿는다() {
        run(async {
            let Made { host, server, .. } = make();
            let seen = Rc::new(RefCell::new(Vec::new()));
            let own = seen.clone();
            host.intent("t.add", object(shape! { "n": number() }), async move |Add { n }| {
                own.borrow_mut().push(n);
                Ok(n + 1)
            })
            .unwrap();
            assert_eq!(server.call("t.add", Some(json!({ "n": 2 }))).await.unwrap(), json!(3));
            assert_eq!(*seen.borrow(), [2]);
        });
    }

    #[test]
    fn 검증_실패는_핸들러를_부르지_않고_던진다_서버가_오류_답으로_바꾼다() {
        run(async {
            let Made { host, server, .. } = make();
            let (called, call) = counter();
            host.intent("t.add", object(shape! { "n": number() }), async move |_: Add| {
                call();
                Ok(())
            })
            .unwrap();
            let wrong = server.call("t.add", Some(json!({ "n": "둘" }))).await.unwrap_err().message();
            assert!(wrong.contains("잘못된 인자입니다 (t.add): n"), "{wrong}");
            let absent = server.call("t.add", None).await.unwrap_err().message();
            assert!(absent.contains("잘못된 인자입니다 (t.add)"), "{absent}");
            assert_eq!(called.get(), 0);
        });
    }

    #[test]
    fn 같은_이름을_두_번_등록하면_던진다() {
        run(async {
            let Made { host, .. } = make();
            host.intent("t.dup", unknown(), async |_: jskit::Value| Ok(())).unwrap();
            let error = host.intent("t.dup", unknown(), async |_: jskit::Value| Ok(())).unwrap_err().message();
            assert!(error.contains("t.dup"), "{error}");
        });
    }
}

mod 모듈 {
    use super::*;

    trait Greeter {
        fn greet(&self) -> String;
    }

    struct Work;

    impl Greeter for Work {
        fn greet(&self) -> String {
            "안녕".to_owned()
        }
    }

    impl AppModule for Work {
        fn name(&self) -> &str {
            "work"
        }

        fn offers(self: Rc<Self>) -> Parts {
            Parts::new().with::<dyn Greeter>(self.clone()).with::<Work>(self)
        }
    }

    #[test]
    fn 이름으로_찾고_같은_이름은_두_번_꽂지_못한다() {
        run(async {
            let Made { host, .. } = make();
            let module: Rc<dyn AppModule> = Rc::new(Work);
            host.r#use(module.clone()).unwrap();
            assert!(std::ptr::addr_eq(Rc::as_ptr(&host.find_module("work").unwrap()), Rc::as_ptr(&module)));
            assert!(host.find_module("없음").is_none());
            let error = host.r#use(NamedModule::new("work")).unwrap_err().message();
            assert!(error.contains("work"), "{error}");
        });
    }

    #[test]
    fn 모듈이_내놓은_것을_형으로_꺼낸다() {
        run(async {
            let Made { host, .. } = make();
            assert!(host.module::<dyn Greeter>("work").is_none());
            host.r#use(Rc::new(Work)).unwrap();
            assert_eq!(host.module::<dyn Greeter>("work").unwrap().greet(), "안녕");
            assert_eq!(host.module::<Work>("work").unwrap().name(), "work");
        });
    }
}

mod bootstrap_순서 {
    use super::*;

    #[test]
    fn 조립_뒤_전_모듈_assembled_전_모듈_bootstrapped_reload_순이다() {
        run(async {
            let Made { host, server, assembled, .. } = make();
            let log = log();
            for name in ["a", "b"] {
                let (own, seen) = (Rc::downgrade(&host), log.clone());
                let told = log.clone();
                Probe::new(name)
                    .assembled(move |services| told.borrow_mut().push(format!("{name}.assembled:{}", if services.packs_root == "/packs" { "ok" } else { "x" })))
                    .bootstrapped(move || {
                        let services = own.upgrade().unwrap().services();
                        seen.borrow_mut().push(format!("{name}.bootstrapped:{}", if services.is_none() { "no-services" } else { "services" }));
                    })
                    .reload(note(&log, &format!("{name}.reload")))
                    .on(&host);
            }
            assert!(host.services().is_none());

            host.bootstrap().wait().await;

            assert_eq!(*log.borrow(), ["a.assembled:ok", "b.assembled:ok", "a.bootstrapped:services", "b.bootstrapped:services", "a.reload", "b.reload"]);
            assert_eq!(assembled.get(), 1);
            matches(server.last("app"), json!({ "bootstrapped": true, "meetingNotices": [] }));
            host.shutdown().await;
        });
    }

    #[test]
    fn 저장된_설정이_없으면_기본값으로_조립하되_저장하지는_않는다() {
        run(async {
            let Made { host, server, store, .. } = make();
            host.bootstrap().wait().await;
            assert_eq!(host.settings().soguem_repo_path, "/default");
            matches(server.last("settings"), json!({ "soguemRepoPath": "/default" }));
            assert_eq!(saved(&store), None);
            host.shutdown().await;
        });
    }

    #[test]
    fn 저장된_설정이_있으면_그것으로_조립한다() {
        run(async {
            let store = LocalStore::temporary().unwrap();
            store.upsert(EntityKind::Setting, &soguem_repo("/saved")).unwrap();
            let Made { host, .. } = make_with(store, || Ok(services()));
            host.bootstrap().wait().await;
            assert_eq!(host.settings().soguem_repo_path, "/saved");
            host.shutdown().await;
        });
    }

    #[test]
    fn 두_번_불러도_한_번만_조립한다() {
        run(async {
            let Made { host, assembled, .. } = make();
            let (first, second) = (host.bootstrap(), host.bootstrap());
            first.wait().await;
            second.wait().await;
            host.bootstrap().wait().await;
            assert_eq!(assembled.get(), 1);
            host.shutdown().await;
        });
    }

    #[test]
    fn 조립이_던지면_error_를_발행하고_다시_시도할_수_있다() {
        run(async {
            let fail = Rc::new(Cell::new(true));
            let failing = fail.clone();
            let Made { host, server, .. } = make_with(LocalStore::temporary().unwrap(), move || {
                if failing.get() {
                    bail!("깨졌습니다");
                }
                Ok(services())
            });
            host.bootstrap().wait().await;
            matches(server.last("app"), json!({ "bootstrapped": false, "meetingNotices": [], "error": "초기화 실패: 깨졌습니다" }));
            fail.set(false);
            host.bootstrap().wait().await;
            matches(server.last("app"), json!({ "bootstrapped": true, "meetingNotices": [] }));
            host.shutdown().await;
        });
    }

    #[test]
    fn 조립이_패닉해도_error_를_발행하고_다시_시도할_수_있다() {
        run(async {
            let fail = Rc::new(Cell::new(true));
            let failing = fail.clone();
            let Made { host, server, .. } = make_with(LocalStore::temporary().unwrap(), move || {
                assert!(!failing.get(), "깨졌습니다");
                Ok(services())
            });
            host.bootstrap().wait().await;
            matches(server.last("app"), json!({ "bootstrapped": false, "meetingNotices": [], "error": "초기화 실패: 깨졌습니다" }));
            fail.set(false);
            host.bootstrap().wait().await;
            matches(server.last("app"), json!({ "bootstrapped": true, "meetingNotices": [] }));
            host.shutdown().await;
        });
    }

    #[test]
    fn 안내_문구는_조립_결과에서_그대로_올린다() {
        run(async {
            let Made { host, server, .. } = make_with(LocalStore::temporary().unwrap(), || {
                Ok(BaseServices { vault_notice: Some("vault 안내".to_owned()), meeting_notices: vec!["전사 미설치".to_owned()], ..services() })
            });
            host.bootstrap().wait().await;
            matches(server.last("app"), json!({ "bootstrapped": true, "vaultNotice": "vault 안내", "meetingNotices": ["전사 미설치"] }));
            host.shutdown().await;
        });
    }

    #[test]
    fn 재조립은_조립을_다시_부르고_모듈의_assembled_를_다시_돈다() {
        run(async {
            let Made { host, assembled, .. } = make();
            let (calls, call) = counter();
            Probe::new("a").assembled(move |_| call()).on(&host);
            host.bootstrap().wait().await;
            host.save_settings(soguem_repo("/next")).await.unwrap();
            assert_eq!(assembled.get(), 2);
            assert_eq!(calls.get(), 2);
            host.shutdown().await;
        });
    }
}

mod reload_합치기 {
    use super::*;

    #[test]
    fn 순서대로_돌고_도는_중에_겹친_호출들은_끝난_뒤_한_번으로_합쳐지며_그_완료까지_기다린다() {
        run(async {
            let Made { host, .. } = make();
            let log = log();
            let release: Rc<RefCell<Deferred<()>>> = Rc::new(RefCell::new(Deferred::new()));
            let blocking = Rc::new(Cell::new(false));
            let (own, gate, blocked) = (log.clone(), release.clone(), blocking.clone());
            Probe::new("a")
                .reloading(move || -> LocalFuture<Result<()>> {
                    let (own, gate, blocked) = (own.clone(), gate.clone(), blocked.get());
                    own.borrow_mut().push("a:start".to_owned());
                    boxed(async move {
                        if blocked {
                            let held = Deferred::new();
                            gate.replace(held.clone());
                            held.wait().await;
                        }
                        own.borrow_mut().push("a:end".to_owned());
                        Ok(())
                    })
                })
                .on(&host);
            Probe::new("b").reload(note(&log, "b")).on(&host);
            host.bootstrap().wait().await;
            assert_eq!(*log.borrow(), ["a:start", "a:end", "b"]);
            log.borrow_mut().clear();

            blocking.set(true);
            let first = host.reload();
            rt::sleep(0).await;
            let ((second_done, second_mark), (third_done, third_mark)) = (counter(), counter());
            let second = then(host.reload(), second_mark);
            let third = then(host.reload(), third_mark);
            assert_eq!(*log.borrow(), ["a:start"]);

            release.borrow().resolve(());
            first.wait().await;
            assert_eq!(second_done.get(), 0);
            rt::sleep(0).await;
            assert_eq!(*log.borrow(), ["a:start", "a:end", "b", "a:start"]);
            blocking.set(false);
            release.borrow().resolve(());
            second.wait().await;
            third.wait().await;
            assert_eq!(third_done.get(), 1);
            assert_eq!(*log.borrow(), ["a:start", "a:end", "b", "a:start", "a:end", "b"]);

            host.reload().wait().await;
            assert_eq!(log.borrow().iter().filter(|entry| *entry == "b").count(), 3);
            host.shutdown().await;
        });
    }

    #[test]
    fn 한_모듈이_던져도_나머지_모듈은_돈다() {
        run(async {
            let Made { host, .. } = make();
            let log = log();
            Probe::new("a").reloading(|| ready(Err(err!("a 실패")))).on(&host);
            Probe::new("b").reload(note(&log, "b")).on(&host);
            host.bootstrap().wait().await;
            assert_eq!(*log.borrow(), ["b"]);
            host.shutdown().await;
        });
    }

    #[test]
    fn 한_모듈이_패닉해도_나머지_모듈은_돈다() {
        run(async {
            let Made { host, .. } = make();
            let log = log();
            Probe::new("a").reload(|| panic!("a 패닉")).on(&host);
            Probe::new("b").reload(note(&log, "b")).on(&host);
            host.bootstrap().wait().await;
            assert_eq!(*log.borrow(), ["b"]);
            host.shutdown().await;
        });
    }

    #[test]
    fn 조립_전에는_모듈을_돌리지_않는다() {
        run(async {
            let Made { host, server, .. } = make();
            let (runs, count) = counter();
            Probe::new("a").reload(count).on(&host);
            host.reload().wait().await;
            assert_eq!(runs.get(), 0);
            matches(server.last("app"), json!({ "bootstrapped": false, "meetingNotices": [] }));
        });
    }
}

mod save_settings {
    use super::*;

    #[test]
    fn 저장_재조립_전_모듈_assembled_reload() {
        run(async {
            let Made { host, server, store, assembled } = make();
            let log = log();
            let told = note(&log, "assembled");
            Probe::new("a").assembled(move |_| told()).reload(note(&log, "reload")).on(&host);
            host.bootstrap().wait().await;
            log.borrow_mut().clear();

            host.save_settings(soguem_repo("/next")).await.unwrap();

            assert_eq!(saved(&store).unwrap().soguem_repo_path, "/next");
            assert_eq!(host.settings().soguem_repo_path, "/next");
            assert_eq!(*log.borrow(), ["assembled", "reload"]);
            assert_eq!(assembled.get(), 2);
            matches(server.last("settings"), json!({ "soguemRepoPath": "/next" }));
            host.shutdown().await;
        });
    }

    #[test]
    fn 재조립을_막는_조건이_참이면_저장과_reload_만_한다_녹음_중() {
        run(async {
            let Made { host, store, assembled, .. } = make();
            let log = log();
            let recording = Rc::new(Cell::new(true));
            let told = note(&log, "assembled");
            Probe::new("a").assembled(move |_| told()).reload(note(&log, "reload")).on(&host);
            host.block_reassembly(|| false);
            let own = recording.clone();
            host.block_reassembly(move || own.get());
            host.bootstrap().wait().await;
            log.borrow_mut().clear();

            host.save_settings(soguem_repo("/while-recording")).await.unwrap();
            assert_eq!(assembled.get(), 1);
            assert_eq!(*log.borrow(), ["reload"]);
            assert_eq!(saved(&store).unwrap().soguem_repo_path, "/while-recording");
            assert_eq!(host.settings().soguem_repo_path, "/while-recording");

            recording.set(false);
            host.save_settings(soguem_repo("/after")).await.unwrap();
            assert_eq!(assembled.get(), 2);
            assert_eq!(*log.borrow(), ["reload", "assembled", "reload"]);
            host.shutdown().await;
        });
    }

    #[test]
    fn settings_save_의도는_검증된_설정을_저장하고_스냅샷을_다시_뜬다() {
        run(async {
            let Made { host, server, store, .. } = make();
            let (reloads, count) = counter();
            Probe::new("a").reload(count).on(&host);
            host.bootstrap().wait().await;
            assert_eq!(reloads.get(), 1);

            server.call("settings.save", Some(json!({ "settings": soguem_repo("/via-intent") }))).await.unwrap();
            assert_eq!(saved(&store).unwrap().soguem_repo_path, "/via-intent");
            assert_eq!(reloads.get(), 2);

            for wrong in [json!({ "settings": { "soguemRepoPath": 1 } }), json!({})] {
                let error = server.call("settings.save", Some(wrong)).await.unwrap_err().message();
                assert!(error.contains("잘못된 인자입니다 (settings.save)"), "{error}");
            }
            host.shutdown().await;
        });
    }
}

mod 수명 {
    use super::*;

    #[test]
    fn 앱_수명_소유물은_재조립에도_같은_인스턴스다() {
        run(async {
            let Made { host, .. } = make();
            let (clients, notifier) = (host.clients.clone(), host.notifier.clone());
            host.bootstrap().wait().await;
            host.save_settings(IntegrationSettings::default()).await.unwrap();
            assert!(Rc::ptr_eq(&host.clients, &clients));
            assert!(Rc::ptr_eq(&host.notifier, &notifier));
            host.shutdown().await;
        });
    }

    #[test]
    fn shutdown_은_모듈을_역순으로_내리고_한_번만_돈다() {
        run(async {
            let Made { host, .. } = make();
            let log = log();
            Probe::new("a").shutdown(note(&log, "a")).on(&host);
            Probe::new("b").shutdown(note(&log, "b")).on(&host);
            host.bootstrap().wait().await;
            host.shutdown().await;
            host.shutdown().await;
            assert_eq!(*log.borrow(), ["b", "a"]);
        });
    }

    #[test]
    fn 알림은_notification_사건으로_나가고_스냅샷을_다시_뜬다() {
        run(async {
            let Made { host, server, .. } = make();
            let (reloads, count) = counter();
            Probe::new("a").reload(count).on(&host);
            host.bootstrap().wait().await;
            host.notifier.notice("알림입니다.").await;
            host.reload().wait().await;
            let emitted: Vec<_> = server.emitted().into_iter().map(|entry| (entry.topic, entry.value)).collect();
            assert_eq!(emitted, [("notification".to_owned(), json!({ "kind": "notice", "title": "실행 알림", "body": "알림입니다." }))]);
            assert!(reloads.get() >= 2);
            host.shutdown().await;
        });
    }
}
