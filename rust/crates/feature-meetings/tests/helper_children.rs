#[path = "../../server-data/tests/support/parent.rs"]
mod parent;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use feature_meetings::native::audio_helper::{HelperCallSignals, HelperRecorder, HelperRecorderOptions, local_helper};
use feature_meetings::ports::{CallSignaling, MeetingRecording};
use jskit::rt;
use parent::{End, Parent};

const HELPER: &str = r#"#!/bin/bash
echo $$ >> "$(dirname "$0")/pids"
echo '{"event":"started"}'
while read -t 60 -r line; do
  [ "$line" = stop ] && break
done
echo '{"event":"stopped","micStartOffset":0}'
"#;

#[test]
fn 부모_노릇을_맡으면_자식을_띄운다() {
    let Some((role, folder)) = parent::role() else { return };
    rt::run(async {
        let helper = folder.join("meeting-audio").to_str().unwrap().to_owned();
        let options = HelperRecorderOptions { spawn: local_helper(&helper), recordings_directory: "/rec".to_owned(), boosts_input_volume: None };
        let recorder = HelperRecorder::new(options);
        let signals = HelperCallSignals::new(&helper, "", None, None);
        let unobserve = signals.observe(Rc::new(|| {})).unwrap();
        recorder.start("m1").await.unwrap();
        while parent::pids(&folder).len() < 2 {
            rt::sleep(10).await;
        }
        if role == "stop" {
            unobserve();
            recorder.stop().await.unwrap();
        }
        parent::until_told(&folder).await;
        std::process::exit(0);
    });
}

fn parent(role: &str, ignores_signals: bool) -> Parent {
    let folder = tempfile::Builder::new().prefix("kid-").tempdir().unwrap();
    let helper = folder.path().join("meeting-audio");
    fs::write(&helper, HELPER).unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
    Parent::start("부모_노릇을_맡으면_자식을_띄운다", role, folder, ignores_signals)
}

#[test]
fn 멈추면_녹음과_지켜보기_헬퍼가_모두_끝난다() {
    for ignores_signals in [false, true] {
        parent("stop", ignores_signals).leaves_nobody(2);
    }
}

#[test]
fn 부모가_어떻게_끝나도_헬퍼는_남지_않는다() {
    for end in [End::Leave, End::Terminate, End::Kill] {
        let mut parent = parent("hold", false);
        parent.end(end);
        parent.leaves_nobody(2);
    }
}
