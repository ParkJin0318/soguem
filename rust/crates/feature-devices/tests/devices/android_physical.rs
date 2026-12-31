use std::cell::{Cell, RefCell};
use std::rc::Rc;

use feature_devices::{
    AdbScreenOptions, AdbScreenTiming, AdbShell, AndroidPhysical, AndroidPhysicalSeams, DeviceBackend, Point, ScreenSink, ScreenStream, ShellOutput, Size,
    open_adb_screen,
};
use httpkit::Bytes;
use indexmap::IndexSet;
use jskit::regex::{RegexExt, js};
use jskit::rt;
use serde_json::json;
use server_data::ProcessResult;
use shared_protocol::devices::screen::{DecodedScreenFrame, SCREEN_TAG, ScreenInput, ScreenModifier, ScreenNotice, ScreenTouchPhase, decode_screen_frame};
use shared_protocol::protocol::devices::{DeviceButton, DevicePlatform, DevicePower, DeviceView};

use crate::support::{Commands, FakeProcess, FakeRunner, Reply, Spawned, contains, failure, fake_spawn, matches, run, shell_responder, succeeded, until, wait};

const ADB: &str = "/sdk/platform-tools/adb";
const PHONE: &str = "R5CT1234ABC";
const DISPLAY: &str = r#"mOverrideDisplayInfo=DisplayInfo{"Built-in Screen", displayId 0, real 1080 x 2400, rotation 0}"#;

fn devices() -> String {
    [
        "List of devices attached",
        "R5CT1234ABC            device usb:1-1 product:b0q model:SM_S908N device:b0q transport_id:3",
        "emulator-5554          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 transport_id:1",
        "0123456789ABCDEF       unauthorized usb:1-2 transport_id:5",
    ]
    .join("\n")
}

struct Phone {
    backend: Rc<AndroidPhysical>,
    runner: Rc<FakeRunner>,
    spawned: Spawned,
    commands: Rc<RefCell<Vec<Commands>>>,
}

impl Phone {
    fn shell_commands(&self) -> Vec<String> {
        self.commands.borrow().iter().flat_map(|commands| commands.borrow().clone()).collect()
    }

    async fn touch(&self, phase: ScreenTouchPhase, x: f64, y: f64) {
        self.backend.clone().input(PHONE, ScreenInput::Touch { phase, x: x.into(), y: y.into() }).await.unwrap();
    }
}

fn phone(motion: bool) -> Phone {
    let runner = FakeRunner::new(|words, _| {
        if words[1..] == ["devices", "-l"] {
            return succeeded(&devices());
        }
        if words.last() == Some(&"getprop") {
            return succeeded("[ro.product.model]: [SM-S908N]\n[ro.build.version.release]: [15]\n");
        }
        succeeded("")
    });
    let commands: Rc<RefCell<Vec<Commands>>> = Rc::default();
    let seen = commands.clone();
    let (spawn, spawned) = fake_spawn(move |process| {
        if process.command.last().unwrap() != "shell" {
            return;
        }
        seen.borrow_mut().push(shell_responder(process, move |command| {
            if command == "input" {
                let output = if motion { "      motionevent <DOWN|UP|MOVE|CANCEL> <x> <y>" } else { "      tap <x> <y>" };
                return Some(Reply { output: output.into(), code: 1 });
            }
            if command.starts_with("dumpsys display") { Reply::text(DISPLAY) } else { Reply::done() }
        }));
    });
    let backend = AndroidPhysical::new(AndroidPhysicalSeams {
        spawn,
        resize: Rc::new(|_, width, height| rt::ready(Ok(vec![width as u8, height as u8]))),
        ..AndroidPhysicalSeams::new(runner.clone(), Rc::new(|| Some(ADB.into())))
    });
    Phone { backend, runner, spawned, commands }
}

fn shell_command(words: &'static [&str]) -> Rc<dyn Fn() -> jskit::Result<Vec<String>>> {
    Rc::new(|| Ok(words.iter().map(|word| (*word).into()).collect()))
}

fn first(spawned: &Spawned, index: usize) -> Rc<FakeProcess> {
    spawned.borrow()[index].clone()
}

#[test]
fn 명령마다_끝_표식으로_출력과_종료_코드를_순서대로_돌려준다() {
    run(async {
        let (spawn, spawned) = fake_spawn(|process| {
            shell_responder(process, |command| Some(Reply { output: format!("ran {command}"), code: i64::from(command == "false") }));
        });
        let shell = AdbShell::new(spawn, shell_command(&[ADB, "-s", "S", "shell"]));
        let (first, second) = tokio::join!(shell.run("echo a", None), shell.run("false", None));
        assert_eq!(first.unwrap(), ShellOutput { code: 0, output: "ran echo a".into() });
        assert_eq!(second.unwrap(), ShellOutput { code: 1, output: "ran false".into() });
        assert_eq!(spawned.borrow().len(), 1);
        contains(&failure(shell.check("false", None).await), "ran false");
    });
}

#[test]
fn 셸이_끝나면_기다리던_명령이_그_까닭으로_실패하고_다음_명령은_새_셸에서_돈다() {
    run(async {
        let (spawn, spawned) = fake_spawn(|_| {});
        let shell = AdbShell::new(spawn, shell_command(&[ADB, "shell"]));
        let pending = shell.run("input tap 1 2", None);
        first(&spawned, 0).error("error: device 'R5CT' not found\n");
        wait(0).await;
        first(&spawned, 0).end(1);
        contains(&failure(pending.await), "device 'R5CT' not found");
        drop(shell.run("echo", None));
        assert_eq!(spawned.borrow().len(), 2);
        shell.close();
    });
}

#[test]
fn 답이_늦으면_셸을_내리고_실패시킨다_표식이_어긋나지_않게() {
    run(async {
        let (spawn, spawned) = fake_spawn(|_| {});
        let shell = AdbShell::new(spawn, shell_command(&[ADB, "shell"]));
        contains(&failure(shell.run("sleep 100", Some(5)).await), "답하지 않았습니다");
        assert!(first(&spawned, 0).ended());
    });
}

#[test]
fn 목록은_에뮬레이터를_빼고_승인_전_기기는_까닭과_함께_붙일_수_없다() {
    run(async {
        let backend = phone(true).backend;
        let listed = backend.clone().list().await.unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(
            listed[0],
            DeviceView {
                id: PHONE.into(),
                platform: DevicePlatform::Android,
                name: "SM-S908N".into(),
                detail: Some("실기기 · Android 15".into()),
                power: DevicePower::Booted,
                reason: None,
                physical: Some(true),
            }
        );
        matches(&listed[1], json!({ "id": "0123456789ABCDEF", "power": "blocked" }));
        contains(listed[1].reason.as_deref().unwrap(), "USB 디버깅");
        contains(&failure(backend.clone().boot("0123456789ABCDEF").await), "USB 디버깅");
        contains(&failure(backend.shutdown(PHONE).await), "끄지 않습니다");
    });
}

#[test]
fn motionevent_가_있으면_손가락을_그대로_옮긴다_0_1_비율을_논리_픽셀로() {
    run(async {
        let phone = phone(true);
        phone.touch(ScreenTouchPhase::Down, 0.5, 0.25).await;
        phone.touch(ScreenTouchPhase::Move, 0.5, 0.5).await;
        phone.touch(ScreenTouchPhase::Up, 0.5, 0.5).await;
        let inputs: Vec<_> = phone.shell_commands().into_iter().filter(|command| command.starts_with("input ")).collect();
        assert_eq!(inputs, ["input motionevent DOWN 540 600", "input motionevent MOVE 540 1200", "input motionevent UP 540 1200"]);
    });
}

#[test]
fn motionevent_가_없으면_손을_뗄_때_누르기_끌기_하나로_넣는다() {
    run(async {
        let phone = phone(false);
        phone.touch(ScreenTouchPhase::Down, 0.5, 0.5).await;
        phone.touch(ScreenTouchPhase::Up, 0.501, 0.5).await;
        phone.touch(ScreenTouchPhase::Down, 0.5, 0.8).await;
        phone.touch(ScreenTouchPhase::Move, 0.5, 0.6).await;
        phone.touch(ScreenTouchPhase::Up, 0.5, 0.2).await;
        let inputs: Vec<_> = phone.shell_commands().into_iter().filter(|command| command.starts_with("input ")).collect();
        assert_eq!(inputs[0], "input tap 540 1200");
        assert!(js(r"^input swipe 540 1920 540 480 \d+$", "").test(&inputs[1]), "{inputs:?}");
    });
}

#[test]
fn 버튼은_키코드_글은_input_text_줄바꿈은_enter_이고_ascii_밖의_글은_안_된다고_알린다() {
    run(async {
        let phone = phone(true);
        let backend = &phone.backend;
        backend.clone().press(PHONE, DeviceButton::AppSwitcher).await.unwrap();
        backend.clone().type_text(PHONE, "hi there\nok").await.unwrap();
        contains(&failure(backend.clone().type_text(PHONE, "안녕").await), "ASCII");
        let key = |key: &str, code: &str, modifiers: &[ScreenModifier]| {
            backend.clone().input(PHONE, ScreenInput::Key { key: key.into(), code: code.into(), modifiers: modifiers.into() })
        };
        key("Enter", "Enter", &[]).await.unwrap();
        key("a", "KeyA", &[ScreenModifier::Command]).await.unwrap();
        assert_eq!(phone.shell_commands(), ["input keyevent 187", "input text 'hi%sthere'", "input keyevent 66", "input text 'ok'", "input keyevent 66"]);
    });
}

#[test]
fn 도구_좌표는_논리_픽셀을_나눈_것이고_스크린샷은_그_크기로_줄인다() {
    run(async {
        let phone = phone(true);
        *phone.runner.answer.borrow_mut() = Box::new(|words, _| {
            let png = vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 4, 0x38, 0, 0, 9, 0x60];
            ProcessResult { stdout_bytes: words.contains(&"screencap").then_some(png), ..succeeded("") }
        });
        let backend = &phone.backend;
        let shot = backend.clone().screenshot(PHONE).await.unwrap();
        assert_eq!((shot.width, shot.height), (540, 1200));
        assert_eq!(shot.png, [540_i64 as u8, 1200_i64 as u8]);
        backend.clone().tap(PHONE, 270.0, 600.0).await.unwrap();
        backend.clone().swipe(PHONE, Point { x: 270.0, y: 1000.0 }, Point { x: 270.0, y: 200.0 }, 300.0).await.unwrap();
        assert_eq!(phone.shell_commands(), ["input tap 540 1200", "input swipe 540 2000 540 400 300"]);
    });
}

#[test]
fn adb_track_devices_가_무엇이든_내면_목록을_다시_읽으라고_알리고_그치면_내린다() {
    run(async {
        let phone = phone(true);
        let changed = Rc::new(Cell::new(0));
        let count = changed.clone();
        let stop = phone.backend.clone().watch(Rc::new(move || count.set(count.get() + 1))).unwrap();
        let track = phone.spawned.borrow().iter().find(|process| process.command.iter().any(|word| word == "track-devices")).cloned().unwrap();
        track.emit("0016R5CT1234ABC\tdevice\n");
        track.emit("0000");
        until(|| changed.get() > 0).await.unwrap();
        wait(50).await;
        assert_eq!(changed.get(), 1);
        stop();
        assert!(track.ended());
    });
}

#[derive(Default)]
struct Sink {
    frames: RefCell<Vec<String>>,
    notices: RefCell<Vec<String>>,
    ended: RefCell<Option<Option<String>>>,
}

impl ScreenSink for Sink {
    fn frame(&self, bytes: Bytes, _: bool) {
        let named = match decode_screen_frame(&bytes) {
            None => "bad".into(),
            Some(DecodedScreenFrame::Key { data }) => format!("key:{}", data.last().unwrap()),
            Some(DecodedScreenFrame::Delta { data }) => format!("delta:{}", data.last().unwrap()),
            Some(DecodedScreenFrame::Config { .. }) => "config".into(),
            Some(DecodedScreenFrame::Jpeg { .. }) => "jpeg".into(),
            Some(DecodedScreenFrame::Png { .. }) => "png".into(),
            Some(DecodedScreenFrame::Rgb { .. }) => "rgb".into(),
        };
        self.frames.borrow_mut().push(named);
    }

    fn notice(&self, notice: ScreenNotice) {
        self.notices.borrow_mut().push(match notice {
            ScreenNotice::Screen { width, height } => format!("{width}x{height}"),
            ScreenNotice::Error { message } => message,
        });
    }

    fn end(&self, error: Option<&str>) {
        self.ended.replace(Some(error.map(str::to_owned)));
    }
}

const SPS: &[u8] = &[0x67, 0x42, 0xc0, 0x29, 0x8d];
const PPS: &[u8] = &[0x68, 0xce, 0x01];

fn h264(nals: &[&[u8]]) -> Vec<u8> {
    nals.iter().flat_map(|nal| [&[0, 0, 0, 1], *nal].concat()).collect()
}

struct Screen {
    stream: Rc<dyn ScreenStream>,
    spawned: Spawned,
    shell: Commands,
    out: Rc<Sink>,
    display: Rc<Cell<Size>>,
}

impl Screen {
    fn process(&self, index: usize) -> Rc<FakeProcess> {
        first(&self.spawned, index)
    }

    fn last_word(&self, index: usize) -> String {
        self.process(index).command.last().unwrap().clone()
    }
}

async fn open(unlimited: bool, alive: bool) -> Screen {
    let (spawn, spawned) = fake_spawn(|_| {});
    let shell = Commands::default();
    let display = Rc::new(Cell::new(Size { width: 1080.0, height: 2400.0 }));
    let out = Rc::new(Sink::default());
    let (ran, current) = (shell.clone(), display.clone());
    let options = AdbScreenOptions {
        spawn,
        adb: ADB.into(),
        serial: "R5CT".into(),
        display: Rc::new(move || rt::ready(Ok(current.get()))),
        shell: Rc::new(move |command| {
            ran.borrow_mut().push(command.into());
            rt::ready(Ok(()))
        }),
        capture: Rc::new(|| rt::ready(Ok(vec![0x89, 0x50]))),
        alive: Rc::new(move || rt::ready(Ok(alive))),
        unlimited,
        timing: AdbScreenTiming { poll_ms: 20, idle_ms: 5, capture_ms: 5, handover_ms: 60_000 },
    };
    let stream = open_adb_screen(options, Size { width: 540.0, height: 1200.0 }, out.clone()).await.unwrap();
    Screen { stream, spawned, shell, out, display }
}

#[test]
fn screenrecord_의_h264_를_프레임으로_흘리고_닫으면_기기의_그_pid_를_끝낸다() {
    run(async {
        let screen = open(false, true).await;
        assert_eq!(*screen.out.notices.borrow(), ["1080x2400"]);
        assert_eq!(screen.last_word(0), "echo $$; exec screenrecord --output-format=h264 --size 544x1200 --bit-rate 8000000 --time-limit 180 -");
        screen.process(0).emit([b"4242\n", &h264(&[SPS, PPS, &[0x65, 0xb8, 1]])[..]].concat());
        until(|| screen.out.frames.borrow().len() > 1).await.unwrap();
        assert_eq!(*screen.out.frames.borrow(), ["config", "key:1"]);
        screen.stream.close();
        assert_eq!(*screen.shell.borrow(), ["kill 4242"]);
        assert!(screen.process(0).ended());
    });
}

#[test]
fn 키프레임을_조르면_새_조각을_띄우고_그_키프레임이_오면_갈아탄다_그_사이_옛_조각이_잇는다() {
    run(async {
        let screen = open(false, true).await;
        screen.process(0).emit([b"100\n", &h264(&[SPS, PPS, &[0x65, 0xb8, 1], &[0x41, 0x9a, 2]])[..]].concat());
        screen.stream.keyframe();
        screen.process(1).emit([b"200\n", &h264(&[SPS, PPS])[..]].concat());
        screen.process(0).emit(h264(&[&[0x41, 0x9a, 3]]));
        until(|| screen.out.frames.borrow().len() > 3).await.unwrap();
        screen.process(1).emit(h264(&[&[0x65, 0xb8, 9]]));
        until(|| screen.out.frames.borrow().len() > 5).await.unwrap();
        assert_eq!(*screen.out.frames.borrow(), ["config", "key:1", "delta:2", "delta:3", "config", "key:9"]);
        assert_eq!(*screen.shell.borrow(), ["kill 100"]);
        assert!(screen.process(0).ended());
        screen.stream.close();
    });
}

#[test]
fn 돌리면_새_크기를_알리고_그_비율로_새_조각을_띄운다() {
    run(async {
        let screen = open(true, true).await;
        screen.display.set(Size { width: 2400.0, height: 1080.0 });
        until(|| screen.spawned.borrow().len() > 1).await.unwrap();
        assert_eq!(*screen.out.notices.borrow(), ["1080x2400", "2400x1080"]);
        contains(&screen.last_word(1), "--size 544x240");
        contains(&screen.last_word(1), "--time-limit 0");
        screen.stream.close();
    });
}

#[test]
fn 그림_없이_곧_끝나면_크기를_빼고_다시_또_안_되면_screencap_으로_물러선다() {
    run(async {
        let screen = open(false, true).await;
        screen.process(0).emit("ERROR: unable to configure video encoder\n");
        screen.process(0).end(0);
        until(|| screen.spawned.borrow().len() > 1).await.unwrap();
        assert!(!screen.last_word(1).contains("--size"));
        screen.process(1).end(0);
        until(|| screen.out.frames.borrow().len() > 1).await.unwrap();
        let kinds: IndexSet<_> = screen.out.frames.borrow().iter().cloned().collect();
        assert_eq!(kinds.into_iter().collect::<Vec<_>>(), ["png"]);
        screen.stream.close();
    });
}

#[test]
fn 기기가_떨어졌으면_까닭과_함께_흐름을_끝낸다() {
    run(async {
        let screen = open(false, false).await;
        screen.process(0).error("error: device 'R5CT' not found\n");
        wait(0).await;
        screen.process(0).end(1);
        until(|| screen.out.ended.borrow().is_some()).await.unwrap();
        let ended = screen.out.ended.borrow().clone().unwrap().unwrap();
        contains(&ended, "기기와 연결이 끊겼습니다");
        contains(&ended, "not found");
    });
}

#[test]
fn png_프레임은_버려도_되는_그림으로_싣는다() {
    assert_eq!(decode_screen_frame(&[SCREEN_TAG.png, 0x89]), Some(DecodedScreenFrame::Png { data: &[0x89] }));
}
