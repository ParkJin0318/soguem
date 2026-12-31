use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::FutureExt;
use jskit::Result;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use shared_base::MODULE_CATALOG;
use shared_protocol::models::{IntegrationSettings, IntegrationSettingsPatch, THEME_MODES, ThemeMode, ThemeSettings, new_integration_settings};
use shared_protocol::onboarding::{SUGGESTED_MODULES, chat_steps, draft_checklist};
use shared_protocol::protocol::app::{
    AppModuleValue, AppStateValue, SettingsCheckItem, SettingsCheckValue, SettingsFormOption, SettingsFormStateValue, SettingsOption, SettingsSetupID,
    SettingsSetupOffer, SettingsSetupStateValue, SettingsStateValue, SettingsSuggestValue,
};
use shared_protocol::protocol::onboarding::{
    ONBOARDING_CHAT_STREAM_EVENT, ONBOARDING_CHAT_TOPIC, ONBOARDING_DRAFT_TOPIC, ONBOARDING_INTENTS, OnboardingChatAvailability, OnboardingChatProgress,
    OnboardingChatStatus, OnboardingChatValue, OnboardingDraftPatchArgs, OnboardingDraftValue,
};
use ui_base::{DaemonClient, Incoming, answer_intents, claim_topics, force_scheme, sleep};

use super::chat_fixture::{ChatFixtureIO, FixturePlace, chat_fixture};
use super::fixture_route::onboarding_fixture_scene;

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

const HOME: &str = "/Users/dev";
const CLAUDE: &str = "/Users/dev/.local/bin/claude";
const PACKS: &str = "/Users/dev/code/soguem/server/packs";

const TRANSCRIPTION_NOTE: &str = "한국어·영어·일본어 전사 모델(약 110MB)을 받습니다. ffmpeg 가 없으면 Homebrew 로 함께 설치합니다.";
const DIARIZATION_NOTE: &str = "전용 python 환경에 sherpa-onnx·onnxruntime·scipy(약 160MB)를 넣고 모델 둘(약 45MB)을 내려받습니다.";
const SCREEN_CAPTURE_NOTE: &str =
    "macOS 의 화면 기록 권한을 요청합니다. 이미 거절했으면 시스템 설정의 그 항목을 엽니다. 화면을 녹화하지 않고 회의 창 제목만 읽습니다.";
const KNOWLEDGE_NOTE: &str = concat!(
    "llama.cpp 가 없으면 Homebrew 로 설치하고, 임베딩 모델(약 560MB)을 받고, 재순위 모델을 이 맥에서 만듭니다",
    "(변환 도구를 받느라 몇 분 걸립니다). 이미 있는 것은 건너뜁니다. 첫 색인은 GPU 를 절반 아래로 쓰며 위키 600쪽·미팅 100건에 8분 남짓 걸립니다.",
);
const WIKI_TOOLS_NOTE: &str = concat!(
    "문서 추출(PaddleOCR-VL)·전사(TinyASR)·웹 원본 넣기의 python 환경(2GB 가까이)을 만들고 ",
    "OCR 모델(약 900MB)과 전사 모델(약 40MB)을 받습니다. uv 가 없으면 Homebrew 로 함께 설치합니다. 처음엔 몇 분 걸립니다.",
);

fn mode_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "시스템",
        ThemeMode::Light => "라이트",
        ThemeMode::Dark => "다크",
    }
}

fn option(value: &str, label: &str) -> SettingsFormOption {
    SettingsFormOption { value: value.to_owned(), label: label.to_owned() }
}

fn form() -> SettingsFormStateValue {
    SettingsFormStateValue {
        recording: false,
        model_options: vec![option("claude:opus", "Claude · Opus"), option("claude:sonnet", "Claude · Sonnet")],
        language_options: vec![option("ko", "한국어"), option("en", "영어")],
        scheduled_prompt_lead_options: vec![option("1", "1분 전")],
        scheduled_prompt_trail_options: vec![option("3", "3분 뒤")],
        theme_mode_options: THEME_MODES.iter().map(|mode| option(mode.as_str(), mode_label(*mode))).collect(),
        session_notification_kinds: Vec::new(),
        session_notification_levels: Vec::new(),
    }
}

fn field(name: &str) -> SettingsCheckItem {
    SettingsCheckItem { field: Some(name.to_owned()), ..SettingsCheckItem::default() }
}

fn offer(ready: bool, id: SettingsSetupID, note: &str) -> SettingsCheckItem {
    let setup = (!ready).then(|| SettingsSetupOffer { id, note: note.to_owned(), state: None });
    SettingsCheckItem { setup, ..SettingsCheckItem::default() }
}

fn check(settings: &SettingsStateValue, ready: bool) -> Vec<SettingsCheckItem> {
    let any =
        |ids: &[&str]| -> Vec<String> { ids.iter().filter(|id| settings.modules.iter().any(|module| module == *id)).map(|id| (*id).to_owned()).collect() };
    let has = |ids: &[&str]| !any(ids).is_empty();
    let mut items = Vec::new();
    let mut add = |modules: &[&str], label: &str, ok: bool, detail: &str, extra: SettingsCheckItem| {
        let modules = any(modules);
        if !modules.is_empty() {
            items.push(SettingsCheckItem { modules, label: label.to_owned(), ok, detail: detail.to_owned(), ..extra });
        }
    };
    add(&["sessions", "meetings"], "claude 실행 파일", true, CLAUDE, field("claudeExecutable"));
    add(&["wiki"], "vault 폴더", true, &format!("{HOME}/notes"), field("vaultPath"));
    if has(&["meetings"]) {
        let meetings = &["meetings"];
        add(meetings, "녹음 도구(meeting-audio)", true, "/Applications/soguem.app/Contents/Resources/bin/meeting-audio", SettingsCheckItem::default());
        for (id, label, missing, note) in [
            (SettingsSetupID::Transcription, "전사 환경", "없습니다. 없으면 녹음만 남습니다.", TRANSCRIPTION_NOTE),
            (SettingsSetupID::Diarization, "화자 구분 환경", "없습니다. 없으면 화자를 나누지 않습니다.", DIARIZATION_NOTE),
        ] {
            add(meetings, label, ready, if ready { "갖춰져 있습니다." } else { missing }, offer(ready, id, note));
        }
        let detail = if ready {
            "허용돼 있습니다. 통화 중인 회의 창 제목을 미팅 이름으로 씁니다."
        } else {
            "허용되지 않았습니다. 없으면 일정에 없는 통화가 회의 제목 대신 앱 이름으로 저장됩니다."
        };
        add(meetings, "화면 기록 권한", ready, detail, offer(ready, SettingsSetupID::ScreenCapture, SCREEN_CAPTURE_NOTE));
    }
    let detail = if ready {
        "갖춰져 있습니다. 뜻으로 찾고 재순위까지 매깁니다."
    } else {
        "llama.cpp·임베딩 모델·재순위 모델 이 없습니다. 없으면 낱말로만 찾습니다(뜻으로 찾기·재순위 없음)."
    };
    add(&["wiki", "meetings"], "지식 검색 모델", ready, detail, offer(ready, SettingsSetupID::Knowledge, KNOWLEDGE_NOTE));
    let detail = if ready {
        "갖춰져 있습니다. 문서를 OCR 로 뽑고 음성을 바로 전사합니다."
    } else {
        "없습니다. 없으면 첫 추출·전사가 환경과 모델(5GB 남짓)을 받느라 몇 분 걸립니다."
    };
    add(&["wiki"], "문서 추출·전사 도구", ready, detail, offer(ready, SettingsSetupID::WikiTools, WIKI_TOOLS_NOTE));
    add(&["sessions"], "soguem 스킬 팩", true, PACKS, SettingsCheckItem::default());
    add(&["genui"], "생성 UI 스킬 팩", true, &format!("{PACKS}/genui"), SettingsCheckItem::default());
    add(&["plugins"], "soguem 레포의 packs 폴더", true, PACKS, SettingsCheckItem::default());
    add(&["git"], "git", true, "/usr/bin/git", SettingsCheckItem::default());
    let dated = !settings.calendar_ics_url.is_empty();
    let detail = if dated { "적혀 있습니다." } else { "비어 있습니다. 캘린더 탭이 설정 안내를 띄웁니다." };
    add(&["calendar"], "캘린더 ICS 주소", dated, detail, field("calendarICSURL"));
    items
}

fn suggest() -> SettingsSuggestValue {
    SettingsSuggestValue {
        skills: Vec::new(),
        claude_executable: vec![SettingsOption { value: CLAUDE.to_owned(), detail: Some("PATH".to_owned()), group: None, recommended: Some(true) }],
        agy_executable: Vec::new(),
    }
}

fn app() -> AppStateValue {
    let modules = MODULE_CATALOG
        .iter()
        .map(|spec| AppModuleValue {
            id: spec.id.clone(),
            title: spec.title(),
            description: spec.description(),
            requires: spec.requires.clone(),
            enabled: false,
        })
        .collect();
    AppStateValue { bootstrapped: true, onboarding: true, modules, ..AppStateValue::default() }
}

fn detected(scheme: Option<&str>) -> SettingsStateValue {
    let mode = scheme.and_then(ThemeMode::parse).unwrap_or(ThemeMode::System);
    new_integration_settings(IntegrationSettingsPatch {
        modules: Some(Vec::new()),
        soguem_repo_path: Some(format!("{HOME}/code/soguem")),
        theme: Some(ThemeSettings { mode }),
        ..IntegrationSettingsPatch::default()
    })
}

fn unavailable(ready: bool, modules: usize) -> OnboardingChatValue {
    OnboardingChatValue {
        availability: if ready {
            OnboardingChatAvailability::Ready { account: "dev@example.com".to_owned(), agent: None }
        } else {
            OnboardingChatAvailability::Unavailable {
                reason: "Claude Code 에 로그인돼 있지 않습니다. 터미널에서 claude 를 열어 로그인하면 대화로 설정할 수 있습니다.".to_owned(),
            }
        },
        status: OnboardingChatStatus::Idle,
        failure: None,
        items: Vec::new(),
        progress: OnboardingChatProgress { modules: modules as i64, filled: 0, fields: 0, steps: chat_steps(&[]) },
    }
}

fn args_of<T: DeserializeOwned>(args: Value) -> Result<T> {
    Ok(serde_json::from_value(args)?)
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    let route = onboarding_fixture_scene();
    let (scene, scheme) = (route.scene.as_str(), route.scheme.as_deref());
    force_scheme(scheme);
    let ready = matches!(scene, "ready" | "welcome" | "style" | "chat");

    let topics =
        claim_topics(client, |topic| ["app", "settings", "settings.form", "settings.setup", ONBOARDING_DRAFT_TOPIC, ONBOARDING_CHAT_TOPIC].contains(&topic));
    topics.state("settings.form", form());
    topics.state("settings.setup", SettingsSetupStateValue::default());
    let settings = detected(scheme);
    topics.state("settings", &settings);
    let draft = Rc::new(RefCell::new(IntegrationSettings {
        modules: SUGGESTED_MODULES.iter().map(|id| (*id).into()).collect(),
        claude_executable: CLAUDE.to_owned(),
        ..settings
    }));
    let publish_draft = {
        let (topics, draft) = (topics.clone(), draft.clone());
        move || {
            let draft = draft.borrow().clone();
            let checklist = draft_checklist(&draft, &FixturePlace);
            topics.state(ONBOARDING_DRAFT_TOPIC, OnboardingDraftValue { draft, checklist });
        }
    };
    publish_draft();
    let patch_draft = {
        let draft = draft.clone();
        move |patch: IntegrationSettingsPatch| {
            let next = draft.borrow().clone().patched(patch);
            draft.replace(next);
            publish_draft();
        }
    };
    let chat = matches!(scene, "chat" | "welcome" | "style").then(|| {
        let (publish, emit, draft) = (topics.clone(), topics.clone(), draft.clone());
        chat_fixture(ChatFixtureIO {
            draft: Box::new(move || draft.borrow().clone()),
            patch: Box::new(patch_draft.clone()),
            publish: Box::new(move |value| publish.state(ONBOARDING_CHAT_TOPIC, value)),
            emit: Box::new(move |value| emit.receive(Incoming::Event { topic: ONBOARDING_CHAT_STREAM_EVENT.to_owned(), value: json!(value).into() })),
            opened: scene == "chat",
        })
    });
    topics.state(ONBOARDING_CHAT_TOPIC, chat.as_ref().map_or_else(|| unavailable(ready, draft.borrow().modules.len()), |chat| chat.value()));
    topics.state("app", app());

    let answer = Rc::new(move |name: &str, args: Value| -> Result<Value> {
        if name == "settings.suggest" {
            return Ok(json!(suggest()));
        }
        if name == "settings.check" {
            let settings = args_of(args["settings"].clone())?;
            return Ok(json!(SettingsCheckValue { items: check(&settings, ready) }));
        }
        if name == ONBOARDING_INTENTS.patch {
            patch_draft(args_of::<OnboardingDraftPatchArgs>(args)?.patch);
        } else if let Some(chat) = &chat {
            if name == ONBOARDING_INTENTS.chat_start {
                chat.start();
            } else if name == ONBOARDING_INTENTS.chat_send {
                chat.send(args["text"].as_str().unwrap_or_default().to_owned());
            } else if name == ONBOARDING_INTENTS.chat_action {
                chat.action(args_of(args)?)?;
            }
        }
        Ok(Value::Null)
    });
    let answered = [
        "settings.suggest",
        "settings.check",
        "settings.save",
        ONBOARDING_INTENTS.open,
        ONBOARDING_INTENTS.patch,
        ONBOARDING_INTENTS.start,
        ONBOARDING_INTENTS.chat_start,
        ONBOARDING_INTENTS.chat_stop,
        ONBOARDING_INTENTS.chat_send,
        ONBOARDING_INTENTS.chat_action,
    ];
    answer_intents(client, move |name, args| {
        if !answered.contains(&name) {
            return None;
        }
        let (answer, name, args) = (answer.clone(), name.to_owned(), args.clone());
        Some(
            async move {
                sleep(120).await;
                answer(&name, args)
            }
            .boxed_local(),
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(modules: &[&str], ready: bool) -> Vec<(String, bool, bool)> {
        let settings = new_integration_settings(IntegrationSettingsPatch {
            modules: Some(modules.iter().map(|id| (*id).to_owned()).collect()),
            ..IntegrationSettingsPatch::default()
        });
        check(&settings, ready).into_iter().map(|item| (item.label, item.ok, item.setup.is_some())).collect()
    }

    #[test]
    fn 준비물은_켠_기능의_것만_나온다() {
        assert_eq!(labels(&[], false), []);
        let git = labels(&["git", "calendar"], false);
        assert_eq!(git, [("git".to_owned(), true, false), ("캘린더 ICS 주소".to_owned(), false, false)]);
    }

    #[test]
    fn 빠진_준비물에는_설치_제안이_붙고_갖췄으면_없다() {
        let missing = labels(&["meetings", "wiki"], false);
        assert_eq!(missing.iter().filter(|(_, ok, offered)| !ok && *offered).count(), 5);
        assert!(labels(&["meetings", "wiki"], true).iter().all(|(_, ok, offered)| *ok && !offered));
    }

    #[test]
    fn 처음_설정은_고른_모습과_빈_기능을_갖는다() {
        assert_eq!(detected(Some("dark")).theme.mode, ThemeMode::Dark);
        assert_eq!(detected(Some("sepia")).theme.mode, ThemeMode::System);
        assert!(detected(None).modules.is_empty());
    }
}
