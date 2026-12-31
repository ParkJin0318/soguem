mod support_native;

use std::rc::Rc;

use feature_meetings::meeting_host_profile::{MeetingHostProfile, MeetingPaths};
use feature_meetings::meeting_settings::MeetingSettings;
use feature_meetings::native::native_assembly::{NativeMeetingAssembly, NativeMeetingsInit, assemble_native_meetings};
use feature_meetings::ports::SilentMeetingNotifier;
use feature_meetings::store::LocalMeetingStore;
use server_data::LocalStore;
use support_native::run;
use tempfile::TempDir;

fn assembled(home: &TempDir, helper: Option<String>) -> NativeMeetingAssembly {
    let at = |name: &str| home.path().join(name).to_str().unwrap().to_owned();
    assemble_native_meetings(NativeMeetingsInit {
        settings: MeetingSettings::default(),
        profile: MeetingHostProfile {
            app_support_name: "soguem".to_owned(),
            display_name: "soguem".to_owned(),
            paths: MeetingPaths { support_directory: at("support"), recordings: at("recordings"), models: at("models"), diarization: at("diarization") },
        },
        store: LocalMeetingStore::new(LocalStore::temporary().unwrap()),
        notifier: Rc::new(SilentMeetingNotifier),
        summary_runner: None,
        audio_helper: Some(Rc::new(move || helper.clone())),
        clients: None,
    })
}

#[test]
fn 헬퍼와_전사_환경이_없어도_조립은_끝나고_안내가_남는다() {
    run(async {
        let home = tempfile::tempdir().unwrap();
        let NativeMeetingAssembly { services, notices } = assembled(&home, None);
        assert!(notices.iter().any(|notice| notice.starts_with("녹음 도구(meeting-audio)가 없어")), "{notices:?}");
        assert!(notices.iter().any(|notice| notice == "전사 환경이 없어 녹음만 남습니다. 설정의 미팅 카드에서 설치합니다."), "{notices:?}");
        assert!(!(services.model_ready)());
        let refused = services.recorder.start("m1").await.unwrap_err();
        assert!(refused.to_string().contains("녹음 도구(meeting-audio)가 없어"), "{refused}");
        assert!(refused.to_string().contains("cargo build -p meeting-audio"), "{refused}");
    });
}

#[test]
fn 헬퍼가_있으면_헬퍼_안내가_빠진다() {
    run(async {
        let home = tempfile::tempdir().unwrap();
        let notices = assembled(&home, Some("/opt/meeting-audio".to_owned())).notices;
        assert!(!notices.iter().any(|notice| notice.contains("meeting-audio")), "{notices:?}");
    });
}
