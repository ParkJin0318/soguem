use std::cell::RefCell;
use std::rc::Rc;

use jskit::rt::{self, AbortController, AbortSignal, Deferred};
use jskit::{Result, err};
use server_data::integrations::core::call::with_call;
use server_data::integrations::core::lane::{Lane, LaneLoad};
use shared_protocol::CliCall;

type Lines = Rc<RefCell<Vec<String>>>;

fn call(signal: AbortSignal) -> (CliCall, Lines) {
    let lines = Lines::default();
    let kept = lines.clone();
    let log = Rc::new(move |text: &str| kept.borrow_mut().push(text.to_owned()));
    (CliCall { log, signal, cwd: None }, lines)
}

fn load(running: usize, waiting: usize) -> LaneLoad {
    LaneLoad { running, waiting }
}

fn note(lines: &Lines, text: &str) {
    lines.borrow_mut().push(text.to_owned());
}

fn thrown<T: std::fmt::Debug>(answer: Result<T>) -> String {
    answer.unwrap_err().to_string()
}

#[test]
fn 자리가_차면_차례대로_기다리고_기다린다는_것을_그_호출의_진행_줄로_알린다() {
    rt::run(async {
        let lane = Lane::new("추출", Some(1));
        let order = Lines::default();
        let first = Deferred::<()>::new();
        let (a, a_lines) = call(AbortSignal::never());
        let (b, b_lines) = call(AbortSignal::never());
        let (gate, seen) = (first.clone(), order.clone());
        let run_a = rt::start(with_call(a, || {
            lane.run(
                || async move {
                    note(&seen, "a 시작");
                    gate.wait().await;
                    note(&seen, "a 끝");
                    Ok(())
                },
                None,
            )
        }));
        let seen = order.clone();
        let run_b = rt::start(with_call(b, || {
            lane.run(
                || async move {
                    note(&seen, "b 시작");
                    Ok(())
                },
                None,
            )
        }));
        rt::tick().await;
        assert_eq!(lane.load(), load(1, 1));
        assert!(a_lines.borrow().is_empty());
        assert_eq!(*b_lines.borrow(), ["추출: 앞선 1건이 끝나기를 기다립니다"]);
        first.resolve(());
        run_a.wait().await.unwrap();
        run_b.wait().await.unwrap();
        assert_eq!(*order.borrow(), ["a 시작", "a 끝", "b 시작"]);
        assert_eq!(lane.load(), load(0, 0));
    });
}

#[test]
fn 기다리다_끊긴_호출은_줄에서_빠지고_뒤의_호출이_그_자리를_받는다() {
    rt::run(async {
        let lane = Lane::new("wiki extract", Some(1));
        let first = Deferred::<()>::new();
        let quit = AbortController::new();
        let ran = Lines::default();
        let work = |name: &'static str, gate: Option<Deferred<()>>| {
            let ran = ran.clone();
            move || async move {
                if let Some(gate) = gate {
                    gate.wait().await;
                }
                note(&ran, name);
                Ok(())
            }
        };
        let run_a = rt::start(lane.run(work("a", Some(first.clone())), None));
        let (b, _) = call(quit.signal.clone());
        let run_b = rt::start(with_call(b, || lane.run(work("b", None), Some(quit.signal.clone()))));
        let run_c = rt::start(lane.run(work("c", None), None));
        quit.abort();
        assert!(thrown(run_b.wait().await).contains("차례를 기다리다 끊겼습니다"));
        assert_eq!(lane.load(), load(1, 1));
        first.resolve(());
        run_a.wait().await.unwrap();
        run_c.wait().await.unwrap();
        assert_eq!(*ran.borrow(), ["a", "c"]);
    });
}

#[test]
fn 일이_던져도_자리를_돌려준다() {
    rt::run(async {
        let lane = Lane::new("전사", Some(1));
        assert!(thrown(lane.run(|| async { Err::<(), _>(err!("모델 없음")) }, None).await).contains("모델 없음"));
        lane.run(|| async { Ok(()) }, None).await.unwrap();
        assert_eq!(lane.load(), load(0, 0));
    });
}

#[test]
fn 상한까지는_기다리지_않고_같이_돈다() {
    rt::run(async {
        let lane = Lane::new("둘", Some(2));
        let first = Deferred::<()>::new();
        let waiting = || {
            let gate = first.clone();
            lane.run(
                || async move {
                    gate.wait().await;
                    Ok(())
                },
                None,
            )
        };
        let (a, b) = (waiting(), waiting());
        assert_eq!(lane.load(), load(2, 0));
        first.resolve(());
        a.await.unwrap();
        b.await.unwrap();
    });
}

#[test]
fn 이미_끊긴_호출은_줄을_서지_않는다() {
    rt::run(async {
        let quit = AbortController::new();
        quit.abort();
        let answer = Lane::new("추출", None).run(|| async { Ok("돌았다") }, Some(quit.signal.clone())).await;
        assert!(thrown(answer).contains("차례를 기다리기 전에 끊겼습니다"));
    });
}
