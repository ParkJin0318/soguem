use std::cell::Cell;
use std::fs;
use std::rc::Rc;

use feature_devices::{AdbRecordSeams, DeviceBackend, DeviceRecording, IosDevices, IosSeams, RecordingResult, SpawnHelper, capture_stem, start_adb_recording};
use jskit::Result;
use jskit::regex::{RegexExt, js};
use jskit::time;
use server_data::ProcessResult;
use tempfile::TempDir;

use crate::support::{FakeProcess, FakeRunner, Spawned, contains, failure, fake_spawn, path_of, run, soon, succeeded, temporary, until, wait};

const ADB: &str = "/sdk/platform-tools/adb";

struct Phone {
    spawn: SpawnHelper,
    spawned: Spawned,
    runner: Rc<FakeRunner>,
    output: String,
    _folder: TempDir,
}

struct Traits {
    online: Rc<dyn Fn() -> bool>,
    pull_fails: fn(&str) -> bool,
}

impl Default for Traits {
    fn default() -> Self {
        Traits { online: Rc::new(|| true), pull_fails: |_| false }
    }
}

fn failed(exit_code: i64, stderr: &str) -> ProcessResult {
    ProcessResult { exit_code, stderr: stderr.into(), ..succeeded("") }
}

fn phone(traits: Traits) -> Phone {
    let count = Rc::new(Cell::new(100));
    let (spawn, spawned) = fake_spawn(move |process| {
        count.set(count.get() + 1);
        let (process, pid) = (process.clone(), count.get());
        soon(move || process.emit(format!("{pid}\n")));
    });
    let parts = spawned.clone();
    let runner = FakeRunner::new(move |words, _| {
        if words[0].ends_with("ffmpeg") {
            fs::write(words[words.len() - 1], "joined").unwrap();
            return succeeded("");
        }
        match words[3] {
            "get-state" => return succeeded(if (traits.online)() { "device\n" } else { "" }),
            "pull" => {
                if (traits.pull_fails)(words[4]) {
                    return failed(1, "adb: error: device offline");
                }
                fs::write(words[5], format!("video of {}", words[4])).unwrap();
            }
            _ => {}
        }
        if let Some(pid) = words[4].strip_prefix("kill -2 ") {
            let part = parts.borrow().get(pid.parse::<usize>().unwrap() - 101).cloned();
            if let Some(part) = part {
                part.end(0);
            }
        }
        succeeded("")
    });
    let folder = temporary("soguem-downloads-");
    let output = format!("{}/Pixel 9a-20261123-143905.mp4", path_of(&folder));
    Phone { spawn, spawned, runner, output, _folder: folder }
}

async fn start(phone: &Phone, unlimited: bool, ffmpeg: Option<&str>) -> Result<Rc<dyn DeviceRecording>> {
    let ffmpeg = ffmpeg.map(str::to_owned);
    start_adb_recording(AdbRecordSeams {
        runner: phone.runner.clone(),
        spawn: phone.spawn.clone(),
        adb: ADB.into(),
        serial: "R5CT".into(),
        unlimited,
        ffmpeg: Rc::new(move || ffmpeg.clone()),
    })
    .await
}

fn part(phone: &Phone, index: usize) -> Rc<FakeProcess> {
    phone.spawned.borrow()[index].clone()
}

#[track_caller]
fn like(text: &str, pattern: &str) {
    assert!(js(pattern, "").test(text), "{text:?} 가 {pattern} 에 맞지 않는다");
}

#[test]
fn 기기에서_screenrecord_를_띄우고_멈추면_그_pid_에_sigint_를_보낸_뒤_받아서_기기의_임시_파일을_지운다() {
    run(async {
        let phone = phone(Traits::default());
        let recording = start(&phone, true, None).await.unwrap();
        let command = part(&phone, 0).command.clone();
        assert_eq!(command[..4], [ADB, "-s", "R5CT", "shell"]);
        assert_eq!(command.len(), 5);
        like(&command[4], r"^echo \$\$; exec screenrecord --bit-rate 8000000 --time-limit 0 \/data\/local\/tmp\/soguem-record-\w+-1\.mp4$");
        let result = recording.stop(&phone.output).await.unwrap();
        assert_eq!(result, RecordingResult { files: vec![phone.output.clone()], note: None });
        like(&fs::read_to_string(&phone.output).unwrap(), r"^video of \/data\/local\/tmp\/soguem-record-\w+-1\.mp4$");
        until(|| phone.runner.calls.borrow().len() > 2).await.unwrap();
        let tidy = |call: &String| {
            let call = call.strip_prefix(&format!("{ADB} -s R5CT ")).unwrap();
            let call = js(r"soguem-record-\w+", "g").replace_all(call, "R").into_owned();
            js(r"\/\S+part-1\.mp4", "").replace(&call, "<local>").into_owned()
        };
        assert_eq!(
            phone.runner.commands().iter().map(tidy).collect::<Vec<_>>(),
            ["shell kill -2 101", "pull /data/local/tmp/R-1.mp4 <local>", "shell rm -f /data/local/tmp/R-1.mp4"]
        );
    });
}

#[test]
fn 시간_한도로_끝나면_다음_조각을_바로_띄우고_멈추면_조각마다_파일로_둔다_ffmpeg_가_있으면_하나로_잇는다() {
    run(async {
        for ffmpeg in [None, Some("/opt/homebrew/bin/ffmpeg")] {
            let phone = phone(Traits::default());
            let recording = start(&phone, false, ffmpeg).await.unwrap();
            contains(part(&phone, 0).command.last().unwrap(), "--time-limit 180");
            part(&phone, 0).end(0);
            until(|| phone.spawned.borrow().len() > 1).await.unwrap();
            assert_eq!(phone.spawned.borrow().len(), 2);
            let result = recording.stop(&phone.output).await.unwrap();
            if ffmpeg.is_none() {
                assert_eq!(result.files, [phone.output.clone(), phone.output.replace(".mp4", "-2.mp4")]);
                contains(&result.note.unwrap(), "2개 파일로 나눠 저장했습니다");
                assert!(result.files.iter().all(|file| fs::exists(file).unwrap()));
            } else {
                let note = Some("시간 한도(3분)로 나뉜 2개 조각을 하나로 이었습니다".into());
                assert_eq!(result, RecordingResult { files: vec![phone.output.clone()], note });
                assert_eq!(fs::read_to_string(&phone.output).unwrap(), "joined");
            }
        }
    });
}

#[test]
fn 기기가_떨어지면_그_까닭을_알리고_멈추면_받아_둔_조각만_저장한다_하나도_없으면_기기에_남은_자리를_알린다() {
    run(async {
        let online = Rc::new(Cell::new(true));
        let seen = online.clone();
        let phone_ = phone(Traits { online: Rc::new(move || seen.get()), pull_fails: |remote| remote.ends_with("-2.mp4") });
        let recording = start(&phone_, false, None).await.unwrap();
        part(&phone_, 0).end(0);
        until(|| phone_.spawned.borrow().len() > 1).await.unwrap();
        online.set(false);
        part(&phone_, 1).end(1);
        contains(&recording.ended().wait().await, "기기와 연결이 끊겼습니다");
        let result = recording.stop(&phone_.output).await.unwrap();
        assert_eq!(result.files, std::slice::from_ref(&phone_.output));
        contains(&result.note.unwrap(), "1개 조각을 받지 못했습니다");

        let lost = phone(Traits { online: Rc::new(|| false), pull_fails: |_| true });
        let nothing = start(&lost, true, None).await.unwrap();
        part(&lost, 0).end(1);
        nothing.ended().wait().await;
        like(
            &failure(nothing.stop(&lost.output).await),
            r"녹화 파일을 받지 못했습니다\. 기기를 다시 붙이면 \/data\/local\/tmp\/soguem-record-\w+-1\.mp4 에 남아",
        );
    });
}

#[test]
fn screenrecord_가_pid_를_찍기_전에_끝나면_시작하지_못했다고_알린다() {
    run(async {
        let (spawn, spawned) = fake_spawn(|process| {
            let process = process.clone();
            jskit::rt::spawn(async move {
                process.error("/system/bin/sh: screenrecord: inaccessible or not found\n");
                wait(5).await;
                process.end(127);
            });
        });
        let phone = Phone { spawn, spawned, runner: FakeRunner::new(|_, _| succeeded("")), ..phone(Traits::default()) };
        contains(&failure(start(&phone, true, None).await), "screenrecord: inaccessible");
    });
}

fn ios(spawn: SpawnHelper) -> Rc<IosDevices> {
    let seams = IosSeams::new(FakeRunner::new(|_, _| succeeded("")));
    IosDevices::new(IosSeams { spawn, baguette: Rc::new(|| Some("/bin/baguette".into())), ..seams })
}

fn announce(process: &Rc<FakeProcess>) {
    let process = process.clone();
    soon(move || process.error("Recording started\n"));
}

#[test]
fn simctl_recordvideo_가_시작을_알리면_돌고_sigint_로_멈추면_마무리한_파일을_옮긴다() {
    run(async {
        let (spawn, spawned) = fake_spawn(|process| {
            announce(process);
            let file = process.command.last().unwrap().clone();
            process.on_kill.replace(Some(Rc::new(move |signal| {
                if signal == Some("SIGINT") {
                    fs::write(&file, "mov").unwrap();
                }
            })));
        });
        let recording = ios(spawn).record("UDID").await.unwrap();
        let process = spawned.borrow()[0].clone();
        assert_eq!(process.command[..7], ["xcrun", "simctl", "io", "UDID", "recordVideo", "--codec=h264", "--force"]);
        let folder = temporary("soguem-downloads-");
        let output = format!("{}/iPhone 16.mp4", path_of(&folder));
        assert_eq!(recording.stop(&output).await.unwrap(), RecordingResult { files: vec![output.clone()], note: None });
        assert_eq!(fs::read_to_string(&output).unwrap(), "mov");
        assert_eq!(*process.signals.borrow(), [Some("SIGINT".to_owned())]);
    });
}

#[test]
fn 시뮬레이터가_꺼져_simctl_이_스스로_끝나면_그_까닭을_알린다() {
    run(async {
        let (spawn, spawned) = fake_spawn(announce);
        let recording = ios(spawn).record("UDID").await.unwrap();
        let process = spawned.borrow()[0].clone();
        process.error("Error: device was shut down\n");
        wait(0).await;
        process.end(1);
        assert_eq!(recording.ended().wait().await, "시뮬레이터 녹화가 끝났습니다(1). Error: device was shut down");
    });
}

#[test]
fn 파일_이름은_기기_이름과_지역_시각이고_파일_이름에_못_쓰는_글자는_뺀다() {
    assert_eq!(capture_stem("iPhone 17 Pro", time::from_local(2026, 11, 23, 9, 5, 7).unwrap()), "iPhone 17 Pro-20261123-090507");
    assert_eq!(capture_stem("a/b:c", time::from_local(2026, 1, 2, 3, 4, 5).unwrap()), "a-b-c-20260102-030405");
}
