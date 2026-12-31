mod support;

use soguem_server::peer::{CodeSignaturePeer, PeerVerifying, unsealed_reason};
use support::{Answering, exited, run};

const REQUIREMENT: &str = "cdhash H\"ab\"";

#[test]
fn 요건으로_pid_를_검증하고_맞으면_통과한다() {
    run(async {
        let runner = Answering::new(exited(0, "", ""));
        assert_eq!(CodeSignaturePeer::with_runner(Some(REQUIREMENT.to_owned()), runner.clone()).verify(42).await.unwrap(), None);
        assert_eq!(*runner.calls.borrow(), [["/usr/bin/codesign", "--verify", "-R=cdhash H\"ab\"", "42"]]);
    });
}

#[test]
fn 요건이_다르면_다른_앱이라고_알린다() {
    run(async {
        let runner = Answering::new(exited(3, "", "test-requirement: code failed to satisfy specified code requirement(s)\n"));
        let refused = CodeSignaturePeer::with_runner(Some(REQUIREMENT.to_owned()), runner).verify(42).await.unwrap();
        assert_eq!(refused.as_deref(), Some("soguem 앱이 아닌 프로세스입니다"));
    });
}

#[test]
fn 리소스_봉인이_없는_번들은_그_까닭을_알린다_판정은_낮추지_않는다() {
    run(async {
        let runner = Answering::new(exited(3, "", "test-requirement: code has no resources but signature indicates they must be present\n"));
        let refused = CodeSignaturePeer::with_runner(Some(REQUIREMENT.to_owned()), runner.clone()).verify(42).await.unwrap();
        assert_eq!(refused, Some(unsealed_reason()));
        assert!(!runner.calls.borrow()[0].contains(&"--ignore-resources".to_owned()));
    });
}

#[test]
fn 요건이_없으면_codesign_을_부르지_않고_거절한다() {
    run(async {
        let runner = Answering::new(exited(0, "", ""));
        let refused = CodeSignaturePeer::with_runner(None, runner.clone()).verify(42).await.unwrap();
        assert!(refused.unwrap().contains("클라이언트 요건이 없습니다"));
        assert!(runner.calls.borrow().is_empty());
    });
}
