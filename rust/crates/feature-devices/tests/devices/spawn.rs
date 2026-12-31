use feature_devices::{SpawnOptions, read_lines, spawn_helper};
use std::cell::{Cell, RefCell};
use std::process::Command;
use std::rc::Rc;

use futures::future::join_all;
use jskit::rt;

use crate::support::{failure, run, until};

fn words(command: &[&str]) -> Vec<String> {
    command.iter().map(|word| (*word).to_owned()).collect()
}

#[test]
fn 띄우지_못하면_원본과_같은_글로_던진다() {
    run(async {
        let spawn = spawn_helper();
        for (command, message) in [
            ("xcrun-none", "Executable not found in $PATH: \"xcrun-none\""),
            ("/nonexistent/x", "ENOENT: no such file or directory, posix_spawn '/nonexistent/x'"),
            ("/etc/hosts", "EACCES: permission denied, posix_spawn '/etc/hosts'"),
        ] {
            assert_eq!(failure(spawn(&words(&[command]), SpawnOptions::default())), message);
        }
    });
}

#[test]
fn 신호로_끝난_것은_128_을_더한_값으로_끝난다() {
    run(async {
        for (signal, code) in [(Some("SIGINT"), 130), (None, 143), (Some("SIGKILL"), 137)] {
            let child = spawn_helper()(&words(&["/bin/sleep", "5"]), SpawnOptions::default()).unwrap();
            child.kill(signal);
            assert_eq!(child.exited().wait().await, code);
        }
    });
}

#[test]
fn 신호를_무시하는_곳에서_떠도_띄운_것은_신호로_끝난다() {
    let own = std::env::current_exe().unwrap();
    let ran = Command::new("/bin/sh")
        .args(["-c", "trap '' INT TERM HUP; exec \"$0\" --exact spawn::신호로_끝난_것은_128_을_더한_값으로_끝난다"])
        .arg(own)
        .output()
        .unwrap();
    let told = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && told.contains("1 passed"), "{told}");
}

#[test]
fn 쓴_것을_읽고_나온_줄을_차례로_넘기며_끝난_코드를_알린다() {
    run(async {
        let script = "read line; echo \"$line!\"; printf 끝; echo 탈 >&2; exit 3";
        let child = spawn_helper()(&words(&["/bin/sh", "-c", script]), SpawnOptions::default()).unwrap();
        let lines = Rc::new(RefCell::new(Vec::<String>::new()));
        let (out, err) = (lines.clone(), lines.clone());
        let reading = read_lines(child.stdout(), move |line| out.borrow_mut().push(line.to_owned()));
        child.write("안녕\n");
        reading.await;
        read_lines(child.stderr(), move |line| err.borrow_mut().push(line.to_owned())).await;
        assert_eq!(*lines.borrow(), ["안녕!", "끝", "탈"]);
        assert_eq!(child.exited().wait().await, 3);
    });
}

#[test]
fn 끝나기_전에_남긴_마지막_줄은_끝을_알리기_전에_넘긴다() {
    run(async {
        let seen = Rc::new(Cell::new(0));
        for _ in 0..5 {
            join_all((0..20).map(|_| {
                let seen = seen.clone();
                async move {
                    let child = spawn_helper()(&words(&["/bin/sh", "-c", "echo 말; echo 탈 >&2; exit 3"]), SpawnOptions::default()).unwrap();
                    let last = Rc::new(RefCell::new(String::new()));
                    let line = last.clone();
                    rt::spawn(read_lines(child.stderr(), move |text| {
                        line.replace(text.to_owned());
                    }));
                    child.exited().wait().await;
                    seen.set(seen.get() + i32::from(*last.borrow() == "탈"));
                }
            }))
            .await;
        }
        assert_eq!(seen.get(), 100);
    });
}

#[test]
fn 띄운_것이_남긴_자식이_관을_쥐고_있어도_끝을_알린다() {
    run(async {
        let child = spawn_helper()(&words(&["/bin/sh", "-c", "/bin/sleep 20 & echo $!; exit 3"]), SpawnOptions::default()).unwrap();
        let left = Rc::new(RefCell::new(String::new()));
        let line = left.clone();
        let reading = rt::start(read_lines(child.stdout(), move |text| {
            line.replace(text.to_owned());
        }));
        assert_eq!(child.exited().wait().await, 3);
        assert!(!reading.settled());
        until(|| !left.borrow().is_empty()).await.unwrap();
        assert!(Command::new("/bin/kill").arg(left.borrow().as_str()).status().unwrap().success());
        reading.wait().await;
    });
}
