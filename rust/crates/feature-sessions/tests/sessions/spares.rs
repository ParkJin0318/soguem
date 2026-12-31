use std::rc::Rc;

use agent_drivers::AgentKind;
use agent_drivers::testing::FakeAgent;
use jskit::rt;
use jskit::value;

use crate::support::*;

async fn make_warm_world() -> World {
    make_world_with(WorldInit { prewarm: true, ..Default::default() }).await
}

async fn spare_booted(world: &World, count: usize) -> Rc<FakeAgent> {
    until(|| world.agent_count() == count && world.agent(count - 1).opens.borrow().len() == 1).await;
    world.agent(count - 1)
}

async fn open_in(world: &World, name: &str) -> String {
    let id = world.open(value!({ "directory": world.folder(name) })).await;
    booted(world, &id).await;
    id
}

fn agent_session(world: &World, id: &str) -> Option<String> {
    world.session(id).controller.session_id()
}

#[test]
fn 새_세션을_열면_같은_폴더의_예비를_띄워_두고_다음_새_세션이_그것을_탭으로_올린다_예비인_동안은_목록에_서지_않는다() {
    run(async {
        let world = make_warm_world().await;
        let first = open_tab(&world).await;
        let spare = spare_booted(&world, 2).await;
        let spec = world.spec(1);
        assert_eq!((spec.agent, &spec.cwd), (AgentKind::Claude, &world.folder("alpha")));
        assert_eq!(pick(&live(&world)["sessions"], &["id"]), value!([first.id]));
        let own = head_topic(&first.id);
        assert!(!world.server.published().iter().any(|entry| entry.topic.starts_with("session:") && entry.topic != own));

        let id = open_in(&world, "alpha").await;
        assert_eq!(agent_session(&world, &id), Some(spare.session_id()));
        assert_eq!(pick(&live(&world)["sessions"], &["id"]), value!([first.id, id]));
        assert_eq!(live(&world)["focusedSessionID"], id);
        assert!(!head(&world, &id).is_null());
        world.submit(&id, "예비에서 시작").await;
        turns_done(&world, &id, &spare, 1).await;
        assert_eq!(texts(&spare), ["예비에서 시작"]);
        spare_booted(&world, 3).await;
    });
}

#[test]
fn 다른_폴더의_새_세션은_예비를_쓰지_않는다_설정을_끄면_예비를_띄우지_않고_있던_예비도_쓰지_않는다() {
    run(async {
        let world = make_warm_world().await;
        open_tab(&world).await;
        let spare = spare_booted(&world, 2).await;
        let other = open_in(&world, "soguem").await;
        assert_ne!(agent_session(&world, &other), Some(spare.session_id()));
        let next = spare_booted(&world, 4).await;
        until(|| !running(&spare)).await;
        assert_eq!(*spare.discards.borrow(), [true]);

        change_settings(&world, |settings| settings.session_prewarm = false).await;
        let off = open_in(&world, "soguem").await;
        assert_ne!(agent_session(&world, &off), Some(next.session_id()));
        rt::sleep(60).await;
        assert_eq!(world.agent_count(), 5);
    });
}

#[test]
fn 꺼질_때_쓰지_않은_예비도_버린다고_알린_뒤_내린다() {
    run(async {
        let world = make_warm_world().await;
        open_tab(&world).await;
        let spare = spare_booted(&world, 2).await;
        world.host.shutdown().await;
        assert_eq!(*spare.discards.borrow(), [true]);
        assert!(!running(&spare));
    });
}
