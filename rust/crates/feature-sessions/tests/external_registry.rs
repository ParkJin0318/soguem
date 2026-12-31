use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};
use std::sync::Once;

use agent_drivers::AgyExternalSession;
use feature_sessions::{ExternalRegistryContext, ExternalRegistrySeams, ExternalSessionRegistry};
use jskit::rt::{self, Deferred, boxed, run};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_protocol::{RegistryState, RegistryViewer};
use shared_session::{ClaudeSessionRecord, ClaudeSessionStatus};

fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

fn record(pid: i64, session_id: &str, cwd: &str, name: Option<&str>, status: ClaudeSessionStatus) -> ClaudeSessionRecord {
    ClaudeSessionRecord {
        pid,
        session_id: session_id.to_owned(),
        cwd: cwd.to_owned(),
        name: name.map(str::to_owned),
        status: Some(status),
        ..ClaudeSessionRecord::default()
    }
}

struct World {
    registry: Rc<ExternalSessionRegistry>,
    terminated: Rc<RefCell<Vec<(i64, bool)>>>,
    terminate_succeeds: Rc<Cell<bool>>,
    reads: Rc<Cell<usize>>,
    states: Rc<RefCell<Vec<RegistryState>>>,
}

fn world(poll_interval_ms: u64) -> World {
    korean();
    let terminated: Rc<RefCell<Vec<(i64, bool)>>> = Rc::default();
    let terminate_succeeds = Rc::new(Cell::new(true));
    let reads: Rc<Cell<usize>> = Rc::default();
    let states: Rc<RefCell<Vec<RegistryState>>> = Rc::default();
    let (ended, succeeds, read) = (terminated.clone(), terminate_succeeds.clone(), reads.clone());
    let seams = ExternalRegistrySeams {
        home: "/Users/test".to_owned(),
        app_pid: 100,
        poll_interval_ms,
        claude_records: Rc::new(move |_| {
            read.set(read.get() + 1);
            vec![
                record(200, "c-tab", "/Users/test/a", None, ClaudeSessionStatus::Idle),
                record(300, "c-ext", "/Users/test/b", Some("터미널 작업"), ClaudeSessionStatus::Busy),
            ]
        }),
        agy_sessions: Rc::new(|_, _| {
            vec![AgyExternalSession {
                session_id: "a-ext".to_owned(),
                title: "agy 터미널".to_owned(),
                cwd: "/Users/test/c".to_owned(),
                busy: true,
                modified_at: 1000,
            }]
        }),
        parent_pid: Rc::new(|_| Some(50)),
        terminate_pid: Rc::new(move |pid, busy| {
            ended.borrow_mut().push((pid, busy));
            rt::ready(succeeds.get())
        }),
    };
    let context = || ExternalRegistryContext { live_pids: [200].into_iter().collect(), live_session_ids: HashSet::from(["c-tab".to_owned()]) };
    let slot: Rc<RefCell<Weak<ExternalSessionRegistry>>> = Rc::default();
    let (watched, published) = (slot.clone(), states.clone());
    let registry = ExternalSessionRegistry::new(seams, context, move || {
        if let Some(registry) = watched.borrow().upgrade() {
            published.borrow_mut().push(registry.state());
        }
    });
    slot.replace(Rc::downgrade(&registry));
    World { registry, terminated, terminate_succeeds, reads, states }
}

impl World {
    fn actions(&self) -> Vec<(Option<String>, Option<String>)> {
        self.states.take().into_iter().map(|state| (state.pending_key, state.error_message)).collect()
    }
}

fn keys(world: &World) -> Vec<String> {
    world.registry.external_rows().into_iter().map(|row| row.key).collect()
}

#[test]
fn claude_와_agy_외부_세션을_합치고_claude_인계는_프로세스_종료_확인_뒤에만_연다() {
    run(async {
        let world = world(10_000);
        world.registry.refresh();
        assert_eq!(keys(&world), ["claude:300", "agy:a-ext"]);

        let opened: Rc<RefCell<String>> = Rc::default();
        let seen = opened.clone();
        let id = world.registry.handoff("claude:300", async move |row| {
            seen.replace(row.session_id);
            Ok("live-new".to_owned())
        });
        assert_eq!(id.await.unwrap(), "live-new");
        assert_eq!(*opened.borrow(), "c-ext");
        assert_eq!(*world.terminated.borrow(), [(300, true)]);

        world.terminate_succeeds.set(false);
        let refused = world.registry.handoff("claude:300", async |_| Ok("should-not-open".to_owned())).await.unwrap_err();
        assert!(refused.message().contains("종료되지 않아"), "{}", refused.message());
    });
}

#[test]
fn agy_인계는_프로세스를_내리지_않고_열고_닫기는_거절한다() {
    run(async {
        let world = world(10_000);
        world.registry.refresh();
        world.terminate_succeeds.set(false);
        let id = world.registry.handoff("agy:a-ext", async |row| Ok(row.session_id)).await.unwrap();
        assert_eq!(id, "a-ext");
        assert!(world.registry.close("agy:a-ext").await.is_err());
        assert!(world.terminated.borrow().is_empty());
        assert!(world.registry.state().error_message.is_none());
    });
}

#[test]
fn 행동하는_동안_열쇠를_내고_실패의_까닭은_치울_때까지_남는다() {
    run(async {
        let world = world(10_000);
        world.registry.refresh();
        world.states.take();
        let key = || Some("claude:300".to_owned());

        world.registry.close("claude:300").await.unwrap();
        assert_eq!(world.actions(), [(key(), None), (key(), None), (None, None)]);

        world.terminate_succeeds.set(false);
        let failure = Some(world.registry.close("claude:300").await.unwrap_err().message().to_owned());
        assert_eq!(world.actions(), [(key(), None), (key(), failure.clone()), (None, failure)]);

        world.registry.dismiss_error();
        world.registry.dismiss_error();
        assert_eq!(world.actions(), [(None, None)]);
        world.registry.close("claude:999").await.unwrap();
        assert!(world.actions().is_empty());
        assert!(world.registry.handoff("claude:999", async |row| Ok(row.key)).await.is_err());
    });
}

#[test]
fn 다른_행동이_도는_동안에는_새_행동을_거절한다() {
    run(async {
        let world = world(10_000);
        world.registry.refresh();
        let held: Deferred<()> = Deferred::new();
        let (registry, waiting) = (world.registry.clone(), held.clone());
        let handing = rt::start(boxed(async move {
            registry
                .handoff("agy:a-ext", async move |row| {
                    waiting.wait().await;
                    Ok(row.session_id)
                })
                .await
        }));
        rt::sleep(5).await;
        assert_eq!(world.registry.state().pending_key.as_deref(), Some("agy:a-ext"));
        assert!(world.registry.close("claude:300").await.is_err());
        assert!(world.registry.handoff("claude:300", async |row| Ok(row.key)).await.is_err());
        assert!(world.terminated.borrow().is_empty());
        held.resolve(());
        assert_eq!(handing.wait().await.unwrap(), "a-ext");
        assert!(world.registry.state().pending_key.is_none());
    });
}

#[test]
fn 보는_화면이_하나라도_있는_동안만_다시_읽는다() {
    run(async {
        let world = world(20);
        world.registry.watch(RegistryViewer::Session, true);
        world.registry.watch(RegistryViewer::Phone, true);
        assert_eq!(world.reads.get(), 1);
        world.registry.watch(RegistryViewer::Session, false);
        assert!(world.registry.is_polling());
        rt::sleep(90).await;
        assert!(world.reads.get() >= 3, "{}", world.reads.get());

        world.registry.watch(RegistryViewer::Phone, false);
        assert!(!world.registry.is_polling());
        let read = world.reads.get();
        rt::sleep(60).await;
        assert_eq!(world.reads.get(), read);
    });
}
