#[path = "support/control.rs"]
mod link;
mod support;

use std::rc::Rc;

use feature_meetings::{HelperRecorder, HelperRecorderOptions, MeetingRecording, client_helper};
use jskit::{json, rt};
use link::{App, serve};
use serde_json::json;
use server_host::{ClientRegistry, NoClientError};
use shared_protocol::ControlRequest;
use support::run;

fn recorder(clients: Rc<ClientRegistry>) -> HelperRecorder {
    HelperRecorder::new(HelperRecorderOptions { spawn: client_helper(clients), recordings_directory: "/rec".to_owned(), boosts_input_volume: None })
}

mod 제어_소켓 {
    use super::*;

    #[test]
    fn 녹음_헬퍼는_붙은_앱이_띄우고_stdout_종료를_돌려준다() {
        run(async {
            let serving = serve();
            let shell = App::open(&serving.path).await;
            shell.send(ControlRequest::Hello).await;
            shell.next("welcome").await;
            let recorder = Rc::new(recorder(serving.clients.clone()));
            let started = recorder.clone();
            let starting = rt::start(async move { started.start("m1").await });
            let spawned = json::to_value(&shell.next("helper.spawn").await);
            assert_eq!(spawned["args"], json!(["record", "/rec", "m1"]));
            let id = spawned["id"].clone();
            shell.send_line(&format!("{}\n", json!({ "op": "helper.stdout", "id": id, "data": "{\"event\":\"star" }))).await;
            shell.send_line(&format!("{}\n", json!({ "op": "helper.stdout", "id": id, "data": "ted\"}\n" }))).await;
            starting.wait().await.unwrap();
            let stopping = recorder.stop();
            let stopping = rt::start(stopping);
            assert_eq!(json::to_value(&shell.next("helper.stdin").await), json!({ "event": "helper.stdin", "id": id, "data": "stop\n" }));
            let stopped = "{\"event\":\"stopped\",\"system\":\"/rec/s.m4a\",\"micStartOffset\":0.5}\n";
            shell.send_line(&format!("{}\n", json!({ "op": "helper.stdout", "id": id, "data": stopped }))).await;
            shell.send_line(&format!("{}\n", json!({ "op": "helper.exit", "id": id, "code": 0 }))).await;
            let audio = stopping.wait().await.unwrap();
            assert_eq!(audio.system_audio_path.as_deref(), Some("/rec/s.m4a"));
            assert_eq!(audio.mic_start_offset, 0.5);
        });
    }

    #[test]
    fn 앱이_없으면_녹음을_시작하지_못한다_까닭은_앱을_열라는_말이다() {
        run(async {
            let refused = recorder(ClientRegistry::new()).start("m1").await.unwrap_err();
            assert!(refused.is::<NoClientError>(), "{}", refused.message());
        });
    }
}
