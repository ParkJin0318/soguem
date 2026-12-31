#[path = "support/control.rs"]
mod link;
mod support;

use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use jskit::rt::{self, boxed};
use jskit::{Result, err};
use link::{App, serve, serve_with};
use server_host::{AttachedClient, ClientRegistry, HelperProcess};
use shared_protocol::{ControlMessage, ControlRequest};
use support::run;

mod 제어_소켓 {
    use super::*;

    #[test]
    fn 확인된_앱만_붙고_화면_접속_정보를_받는다_붙은_동안_앱이_있다고_친다() {
        run(async {
            let serving = serve();
            assert_eq!(std::fs::metadata(&serving.path).unwrap().permissions().mode() & 0o777, 0o600);
            let shell = App::open(&serving.path).await;
            shell.send(ControlRequest::Hello).await;
            let expected =
                ControlMessage::Welcome { port: 4321, token: "secret".to_owned(), pid: i64::from(std::process::id()), build: Some("abc".to_owned()) };
            assert_eq!(shell.next("welcome").await, expected);
            assert_eq!(serving.clients.attended(), 1);
            assert_eq!(serving.clients.current().unwrap().pid(), 777);
            drop(shell);
            for _ in 0..50 {
                if serving.clients.attended() == 0 {
                    break;
                }
                rt::sleep(10).await;
            }
            assert_eq!(serving.clients.attended(), 0);
        });
    }

    #[test]
    fn 확인에_실패하면_까닭만_주고_끊는다() {
        run(async {
            let serving = serve_with(Some("soguem 앱이 아닌 프로세스입니다"), Rc::new(|| rt::ready(Ok(()))));
            let shell = App::open(&serving.path).await;
            shell.send(ControlRequest::Hello).await;
            assert_eq!(shell.next("refused").await, ControlMessage::Refused { reason: "soguem 앱이 아닌 프로세스입니다".to_owned() });
            assert_eq!(serving.clients.attended(), 0);
        });
    }

    #[test]
    fn 이미_붙은_앱이_다시_인사하면_뒤이은_물음보다_먼저_답한다() {
        run(async {
            let serving = serve();
            let shell = App::open(&serving.path).await;
            shell.send(ControlRequest::Hello).await;
            shell.next("welcome").await;
            shell.send_line("{\"op\":\"hello\"}\n{\"op\":\"ping\"}\n").await;
            assert_eq!(shell.events(2).await, ["welcome", "pong"]);
            assert_eq!(serving.clients.attended(), 1);
        });
    }

    #[test]
    fn 앱이_끝난다고_알리면_서버가_매듭지은_뒤_답한다() {
        run(async {
            let quit = Rc::new(Cell::new(false));
            let own = quit.clone();
            let quitting = move || {
                let quit = own.clone();
                boxed(async move {
                    rt::sleep(30).await;
                    quit.set(true);
                    Ok(())
                })
            };
            let serving = serve_with(None, Rc::new(quitting));
            let shell = App::open(&serving.path).await;
            shell.send(ControlRequest::Quitting { relaunch: None }).await;
            shell.send(ControlRequest::Hello).await;
            shell.next("welcome").await;
            shell.send(ControlRequest::Quitting { relaunch: None }).await;
            shell.next("quit-ready").await;
            assert!(quit.get());
        });
    }
}

mod 패닉 {
    use super::*;

    async fn answered(quitting: impl Fn() -> rt::LocalFuture<Result<()>> + 'static) {
        let serving = serve_with(None, Rc::new(quitting));
        let shell = App::open(&serving.path).await;
        shell.send(ControlRequest::Hello).await;
        shell.next("welcome").await;
        shell.send(ControlRequest::Quitting { relaunch: None }).await;
        shell.next("quit-ready").await;
    }

    #[test]
    fn 매듭짓다_패닉해도_앱은_답을_받는다() {
        run(async {
            answered(|| panic!("부르자마자 깨진다")).await;
            answered(|| boxed(async { panic!("돌다 깨진다") })).await;
        });
    }
}

mod 붙은_앱 {
    use super::*;

    struct Idle;

    impl AttachedClient for Idle {
        fn pid(&self) -> i64 {
            1
        }

        fn spawn_helper(&self, _args: &[String]) -> Result<Rc<dyn HelperProcess>> {
            Err(err!(""))
        }
    }

    #[test]
    fn 앱이_없을_때_미룬_일은_붙을_때_한_번_돈다() {
        let clients = ClientRegistry::new();
        let ran = Rc::new(RefCell::new(Vec::new()));
        let noting = |name: &'static str| {
            let ran = ran.clone();
            move || ran.borrow_mut().push(name)
        };
        clients.when_attended(noting("a"));
        assert!(ran.borrow().is_empty());
        let client: Rc<dyn AttachedClient> = Rc::new(Idle);
        clients.attach(client.clone());
        assert_eq!(*ran.borrow(), ["a"]);
        clients.when_attended(noting("b"));
        assert_eq!(*ran.borrow(), ["a", "b"]);
        clients.detach(&client);
        clients.attach(client);
        assert_eq!(*ran.borrow(), ["a", "b"]);
    }
}
