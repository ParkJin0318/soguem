mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use jskit::rt::{Deferred, LocalFuture, boxed, ready};
use jskit::{Result, err};
use server_data::ProcessError;
use shared_protocol::SettingsSetupID::{Diarization, Knowledge, Transcription, WikiTools};
use shared_protocol::SettingsSetupJobState::{Done, Failed, Running};
use shared_protocol::{SettingsSetupID, SettingsSetupJob, SettingsSetupJobState};
use soguem_server::settings_setup::{SettingsSetup, SettingsSetupHooks, SettingsSetupSeams, SetupCommand, SetupTask, SetupWork};
use support::{FakeRunner, exited, run, settle};

struct Made {
    runner: Rc<FakeRunner>,
    states: Rc<RefCell<Vec<Vec<SettingsSetupJob>>>>,
    done: Rc<RefCell<Vec<SettingsSetupID>>>,
    setup: Rc<SettingsSetup>,
}

fn make_with(finished: impl Fn() -> LocalFuture<Result<()>> + 'static, work: Option<(SettingsSetupID, SetupWork)>) -> Made {
    let runner = Rc::new(FakeRunner::default());
    let states: Rc<RefCell<Vec<Vec<SettingsSetupJob>>>> = Rc::default();
    let done: Rc<RefCell<Vec<SettingsSetupID>>> = Rc::default();
    let (seen, finishing) = (states.clone(), done.clone());
    let hooks = SettingsSetupHooks {
        changed: Rc::new(move |value| seen.borrow_mut().push(value)),
        finished: Rc::new(move |id| {
            finishing.borrow_mut().push(id);
            finished()
        }),
    };
    let seams = SettingsSetupSeams {
        command: Rc::new(move |id| {
            Ok(match &work {
                Some((own, work)) if *own == id => SetupTask::Work(work.clone()),
                _ => SetupTask::Command(SetupCommand {
                    executable: "/bin/bash".into(),
                    args: vec![format!("/res/setup-{id}.sh"), "/data".into()],
                    environment: None,
                }),
            })
        }),
        runner: runner.clone(),
    };
    Made { runner, states, done, setup: SettingsSetup::new(hooks, seams) }
}

fn make() -> Made {
    make_with(|| ready(Ok(())), None)
}

fn job(id: SettingsSetupID, state: SettingsSetupJobState, detail: &str) -> SettingsSetupJob {
    SettingsSetupJob { id, state, detail: detail.into() }
}

#[test]
fn 스크립트를_돌리고_단계_줄을_지금_하는_일로_알린_뒤_재조립을_부른다() {
    run(async {
        let Made { runner, states, done, setup } = make();
        setup.start(Transcription);
        assert_eq!(runner.runs.borrow().iter().map(|run| run.command.clone()).collect::<Vec<_>>(), [["/bin/bash", "/res/setup-transcription.sh", "/data"]]);
        assert_eq!(setup.value(), [job(Transcription, Running, "설치를 시작합니다.")]);

        (runner.at(0).line)("==> Pouring ffmpeg");
        (runner.at(0).line)("▸ 전사 모델 받기(ko)");
        assert_eq!(setup.value()[0], job(Transcription, Running, "전사 모델 받기(ko)"));
        assert!(done.borrow().is_empty());

        runner.at(0).exit(exited(0, "", ""));
        settle().await;
        assert_eq!(setup.value()[0], job(Transcription, Done, "설치했습니다."));
        assert_eq!(*done.borrow(), [Transcription]);
        assert_eq!(states.borrow().iter().map(|jobs| jobs[0].state).collect::<Vec<_>>(), [Running, Running, Done]);
    });
}

#[test]
fn 도는_설치는_다시_띄우지_않고_서로_다른_설치는_따로_돈다() {
    run(async {
        let Made { runner, setup, .. } = make();
        setup.start(Transcription);
        setup.start(Transcription);
        setup.start(Diarization);
        assert_eq!(runner.first_args(), ["/res/setup-transcription.sh", "/res/setup-diarization.sh"]);
        assert_eq!(setup.value().iter().map(|job| job.id).collect::<Vec<_>>(), [Transcription, Diarization]);
    });
}

#[test]
fn 실패는_stderr_마지막_줄을_까닭으로_남기고_재조립하지_않는다_다시_누르면_다시_돈다() {
    run(async {
        let Made { runner, done, setup, .. } = make();
        setup.start(Transcription);
        runner.at(0).exit(exited(1, "▸ ffmpeg 설치(Homebrew)\n", "Warning: 무시할 줄\nffmpeg 이(가) 없고 Homebrew 도 없습니다.\n\n"));
        settle().await;
        assert_eq!(setup.value()[0], job(Transcription, Failed, "설치하지 못했습니다. ffmpeg 이(가) 없고 Homebrew 도 없습니다."));
        assert!(done.borrow().is_empty());

        setup.start(Transcription);
        assert_eq!(runner.count(), 2);
        assert_eq!(setup.value()[0].state, Running);
    });
}

#[test]
fn 까닭을_남기지_않은_실패는_종료_코드를_띄우지_못한_실패는_그_오류를_알린다() {
    run(async {
        let Made { runner, setup, .. } = make();
        setup.start(Diarization);
        runner.at(0).exit(exited(22, "", ""));
        settle().await;
        assert_eq!(setup.value()[0].detail, "설치하지 못했습니다. 종료 코드 22");

        setup.start(Diarization);
        runner.at(1).fail(ProcessError::timed_out("/bin/bash"));
        settle().await;
        assert_eq!(setup.value()[0].state, Failed);
        assert!(setup.value()[0].detail.starts_with("설치하지 못했습니다. "));
    });
}

#[test]
fn 재조립이_실패해도_설치는_끝난_것이다() {
    run(async {
        let Made { runner, setup, .. } = make_with(|| ready(Err(err!("조립 실패"))), None);
        setup.start(Diarization);
        runner.at(0).exit(exited(0, "", ""));
        settle().await;
        assert_eq!(setup.value()[0].state, Done);
    });
}

#[test]
fn 자동_설치는_하나씩_차례로_돈다_기다리는_것도_설치_중으로_보여_다시_누를_수_없다() {
    run(async {
        let Made { runner, done, setup, .. } = make();
        let all = setup.provision(&[Knowledge, Transcription, Knowledge]);
        assert_eq!(runner.count(), 0);
        settle().await;
        assert_eq!(runner.first_args(), ["/res/setup-knowledge.sh"]);
        assert_eq!(setup.value(), [job(Knowledge, Running, "설치를 시작합니다."), job(Transcription, Running, "앞의 설치가 끝나길 기다립니다.")]);
        setup.start(Transcription);
        assert_eq!(runner.count(), 1);

        runner.at(0).exit(exited(1, "", "임베딩 모델을 받지 못했습니다\n"));
        settle().await;
        assert_eq!(runner.first_args(), ["/res/setup-knowledge.sh", "/res/setup-transcription.sh"]);
        assert_eq!((setup.value()[0].id, setup.value()[0].state), (Knowledge, Failed));
        runner.at(1).exit(exited(0, "", ""));
        all.wait().await;
        assert_eq!(*done.borrow(), [Transcription]);
        assert_eq!(setup.value().iter().map(|job| job.state).collect::<Vec<_>>(), [Failed, Done]);
    });
}

#[test]
fn 이미_도는_설치는_자동_설치가_다시_줄_세우지_않는다() {
    run(async {
        let Made { runner, setup, .. } = make();
        setup.start(Knowledge);
        let queued = setup.provision(&[Knowledge, Diarization]);
        settle().await;
        assert_eq!(runner.first_args(), ["/res/setup-knowledge.sh", "/res/setup-diarization.sh"]);
        runner.at(1).exit(exited(0, "", ""));
        queued.wait().await;
        runner.at(0).exit(exited(0, "", ""));
        settle().await;
        assert_eq!(setup.value().iter().map(|job| (job.id, job.state)).collect::<Vec<_>>(), [(Knowledge, Done), (Diarization, Done)]);
    });
}

#[test]
fn 명령_대신_일을_넘기는_설치는_그_일이_알린_단계를_지금_하는_일로_보인다() {
    run(async {
        let steps: Rc<Cell<usize>> = Rc::default();
        let finish: Deferred<()> = Deferred::new();
        let (ran, waiting) = (steps.clone(), finish.clone());
        let work: SetupWork = Rc::new(move |step, _| {
            step("문서 추출(OCR) 환경과 모델");
            ran.set(ran.get() + 1);
            let waiting = waiting.clone();
            boxed(async move {
                waiting.wait().await;
                Ok(())
            })
        });
        let Made { runner, done, setup, .. } = make_with(|| ready(Ok(())), Some((WikiTools, work)));
        setup.start(WikiTools);
        assert_eq!(runner.count(), 0);
        assert_eq!(setup.value()[0], job(WikiTools, Running, "문서 추출(OCR) 환경과 모델"));
        finish.resolve(());
        settle().await;
        assert_eq!(steps.get(), 1);
        assert_eq!(setup.value()[0], job(WikiTools, Done, "설치했습니다."));
        assert_eq!(*done.borrow(), [WikiTools]);
    });
}

#[test]
fn 서버가_내려가면_도는_설치를_끊고_줄_선_설치는_띄우지_않는다() {
    run(async {
        let aborted: Rc<Cell<bool>> = Rc::default();
        let seen = aborted.clone();
        let work: SetupWork = Rc::new(move |_, signal| {
            let ended: Deferred<Result<()>> = Deferred::new();
            let (seen, ending) = (seen.clone(), ended.clone());
            signal.on_abort(move || {
                seen.set(true);
                ending.resolve(Err(err!("끊김")));
            });
            boxed(async move { ended.wait().await })
        });
        let Made { runner, states, done, setup } = make_with(|| ready(Ok(())), Some((WikiTools, work)));
        setup.start(WikiTools);
        let queued = setup.provision(&[Knowledge, Diarization]);
        settle().await;
        assert_eq!(runner.count(), 1);
        let published = states.borrow().len();
        setup.shutdown();
        queued.wait().await;
        settle().await;
        assert!(aborted.get());
        assert_eq!(runner.first_args(), ["/res/setup-knowledge.sh"]);
        assert!(runner.at(0).killed.get());
        assert_eq!(states.borrow().len(), published);
        assert!(done.borrow().is_empty());
        setup.start(Transcription);
        assert_eq!(runner.count(), 1);
    });
}

#[test]
fn 설치나_재조립이_패닉해도_뒤의_설치는_돈다() {
    run(async {
        let work: SetupWork = Rc::new(|_, _| boxed(async { panic!("설치가 깨졌습니다") }));
        let Made { runner, setup, done, .. } = make_with(|| panic!("재조립이 깨졌습니다"), Some((Knowledge, work)));
        let queued = setup.provision(&[Knowledge, Diarization, Transcription]);
        settle().await;
        assert_eq!(setup.value()[0], job(Knowledge, Failed, "설치하지 못했습니다. 설치가 깨졌습니다"));
        runner.at(0).exit(exited(0, "", ""));
        settle().await;
        assert_eq!(*done.borrow(), [Diarization]);
        runner.at(1).exit(exited(0, "", ""));
        queued.wait().await;
        assert_eq!(setup.value().iter().map(|job| job.state).collect::<Vec<_>>(), [Failed, Done, Done]);
    });
}
