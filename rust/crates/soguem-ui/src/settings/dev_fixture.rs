use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::FutureExt;
use jskit::{Value, json, value};
use serde::Serialize;
use shared_base::{MODULE_CATALOG, ModuleID, default_sidebar};
use shared_protocol::intents::{AppUpdateCheck, SettingsCheck, SettingsPacks, SettingsSave, SettingsSetup, SettingsSuggest, SettingsTerminal};
use shared_protocol::{
    AppModuleValue, AppSectionValue, AppStateValue, AppUpdateStateValue, AppUpdateStatus, IntegrationSettingsPatch, Intent, REMOTE_INTENTS, REMOTE_PORT,
    REMOTE_TOPIC, RemoteDevice, RemotePairCode, RemotePhone, RemotePushTestReply, RemoteServe, RemoteStatus, RemoteTailscale, SettingsCheckItem,
    SettingsCheckValue, SettingsFormHelpOption, SettingsFormOption, SettingsFormStateValue, SettingsOption, SettingsPackItem, SettingsPacksValue,
    SettingsSetupID, SettingsSetupOffer, SettingsSetupOfferState, SettingsSetupStateValue, SettingsStateValue, SettingsSuggestValue, THEME_MODES, ThemeMode,
    Topic, new_integration_settings, topics,
};
use ui_base::{ClaimedTopics, DaemonClient, answer_intents, claim_topics, force_scheme, later};

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

const ANSWERED: [&str; 13] = [
    SettingsCheck::NAME,
    SettingsSuggest::NAME,
    SettingsPacks::NAME,
    SettingsSave::NAME,
    SettingsSetup::NAME,
    SettingsTerminal::NAME,
    AppUpdateCheck::NAME,
    REMOTE_INTENTS.refresh,
    REMOTE_INTENTS.serve,
    REMOTE_INTENTS.pair_start,
    REMOTE_INTENTS.pair_reset,
    REMOTE_INTENTS.device_remove,
    REMOTE_INTENTS.push_test,
];

const HOME: &str = "/Users/dev";
const REPO: &str = "/Users/dev/code/soguem";

fn mode_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "시스템",
        ThemeMode::Light => "라이트",
        ThemeMode::Dark => "다크",
    }
}

fn options(items: &[(&str, &str)]) -> Vec<SettingsFormOption> {
    items.iter().map(|(value, label)| SettingsFormOption { value: (*value).to_owned(), label: (*label).to_owned() }).collect()
}

fn form() -> SettingsFormStateValue {
    let kind = |value: &str, label: &str, help: &str| SettingsFormHelpOption { value: value.to_owned(), label: label.to_owned(), help: help.to_owned() };
    SettingsFormStateValue {
        recording: false,
        model_options: options(&[
            ("claude:opus", "Claude · Opus"),
            ("claude:sonnet", "Claude · Sonnet"),
            ("claude:haiku", "Claude · Haiku"),
            ("agy:gemini-4-neon-high", "Antigravity · Gemini 4 Neon (High)"),
        ]),
        language_options: options(&[("ko", "한국어"), ("en", "영어")]),
        scheduled_prompt_lead_options: options(&[("1", "1분 전"), ("3", "3분 전")]),
        scheduled_prompt_trail_options: options(&[("3", "3분 뒤"), ("5", "5분 뒤")]),
        theme_mode_options: THEME_MODES
            .iter()
            .map(|&mode| SettingsFormOption { value: mode.as_str().to_owned(), label: mode_label(mode).to_owned() })
            .collect(),
        session_notification_kinds: vec![
            kind("permission", "권한 요청", "세션이 도구 권한을 물을 때입니다."),
            kind("idle", "응답 완료", "턴이 끝나 사람의 다음 말을 기다릴 때입니다."),
            kind("question", "질문", "세션이 사람에게 질문을 띄웠을 때입니다."),
        ],
        session_notification_levels: options(&[("off", "끔"), ("badge", "배지"), ("banner", "배너")]),
    }
}

fn update() -> AppUpdateStateValue {
    AppUpdateStateValue {
        current: "soguem 0.9.0 · build 412 · 3f2a9c1".to_owned(),
        status: AppUpdateStatus::Ready,
        detail: "build 418 을 받아 두었습니다. 다시 시작하면 갈아 끼웁니다.".to_owned(),
        can_check: true,
        can_restart: true,
    }
}

fn check(settings: &SettingsStateValue) -> Vec<SettingsCheckItem> {
    let on =
        |ids: &[&str]| -> Vec<ModuleID> { ids.iter().filter(|id| settings.modules.iter().any(|module| module == *id)).map(|id| (*id).to_owned()).collect() };
    let item = |modules: &[&str], label: &str, ok: bool, detail: &str| SettingsCheckItem {
        modules: on(modules),
        label: label.to_owned(),
        ok,
        detail: detail.to_owned(),
        setup: None,
        command: None,
        field: None,
    };
    let offer = |id: SettingsSetupID, note: &str, state: Option<SettingsSetupOfferState>| Some(SettingsSetupOffer { id, note: note.to_owned(), state });
    let items = vec![
        item(&["sessions", "meetings"], "claude 실행 파일", true, &format!("{HOME}/.local/bin/claude")),
        item(&["meetings"], "녹음 도구(meeting-audio)", true, "/Applications/soguem.app/Contents/Resources/bin/meeting-audio"),
        SettingsCheckItem {
            setup: offer(SettingsSetupID::Transcription, "한국어·영어·일본어 전사 모델(약 110MB)을 받습니다.", Some(SettingsSetupOfferState::Running)),
            ..item(&["meetings"], "전사 환경", false, "▸ 전사 모델 받기(ko)")
        },
        SettingsCheckItem {
            setup: offer(SettingsSetupID::Diarization, "전용 python 환경에 sherpa-onnx 를 넣고 모델 둘을 내려받습니다.", None),
            ..item(&["meetings"], "화자 구분 환경", false, "없습니다. 없으면 화자를 나누지 않습니다.")
        },
        SettingsCheckItem {
            setup: offer(SettingsSetupID::ScreenCapture, "macOS 의 화면 기록 권한을 요청합니다.", Some(SettingsSetupOfferState::Failed)),
            ..item(&["meetings"], "화면 기록 권한", false, "권한 요청이 거절됐습니다. 시스템 설정에서 허용해 주십시오.")
        },
        item(&["wiki", "meetings"], "지식 검색 모델", true, "갖춰져 있습니다. 뜻으로 찾고 재순위까지 매깁니다."),
        SettingsCheckItem {
            setup: offer(
                SettingsSetupID::WikiTools,
                "문서 추출·전사의 python 환경을 만들고 OCR·전사 모델을 받습니다. 빠져 있으면 앱이 뜰 때 스스로 설치합니다.",
                Some(SettingsSetupOfferState::Running),
            ),
            ..item(&["wiki"], "문서 추출·전사 도구", false, "앞의 설치가 끝나길 기다립니다.")
        },
        item(&["plugins"], "soguem 레포의 packs 폴더", true, &format!("{REPO}/server/packs")),
        item(&["genui"], "생성 UI 스킬 팩", true, &format!("{REPO}/server/packs/soguem-genui")),
        SettingsCheckItem {
            command: Some("brew install baguette".to_owned()),
            ..item(&["devices"], "baguette(iOS 시뮬레이터 화면)", false, "없습니다. 없으면 iOS 시뮬레이터 화면을 띄우지 못합니다.")
        },
    ];
    items.into_iter().filter(|item| !item.modules.is_empty()).collect()
}

fn from_now(minutes: i64) -> String {
    jskit::time::iso(jskit::time::now_ms() + minutes * 60_000)
}

fn pairing() -> Option<RemotePairCode> {
    Some(RemotePairCode { code: "482913".to_owned(), expires_at: from_now(10) })
}

fn served() -> RemoteServe {
    RemoteServe { configured: true, funnel: false, url: Some("https://dev-mac.tail1234.ts.net/".to_owned()) }
}

fn remote_status(fresh: bool) -> RemoteStatus {
    let phone = |name: &str, online: bool| RemotePhone { name: name.to_owned(), online };
    let device = |id: &str, label: &str, subscribed: bool, minutes: i64, error: Option<&str>| RemoteDevice {
        id: id.to_owned(),
        label: label.to_owned(),
        subscribed,
        last_seen: from_now(-minutes),
        last_error: error.map(str::to_owned),
    };
    let phones = if fresh { vec![phone("dev-iphone", true)] } else { vec![phone("dev-iphone", true), phone("dev-ipad", false)] };
    let devices = vec![
        device("phone-1", "iPhone · Safari", true, 3, None),
        device("phone-2", "iPad · Safari", true, 60 * 26, Some("구독이 만료됐습니다(410).")),
        device("mac-1", "Mac · Chrome", false, 60 * 24 * 5, None),
    ];
    RemoteStatus {
        listening: true,
        port: REMOTE_PORT.into(),
        error: None,
        pwa_available: true,
        allowed_logins: vec!["dev@example.com".to_owned()],
        tailscale: RemoteTailscale {
            installed: true,
            logged_in: true,
            login_name: Some("dev@example.com".to_owned()),
            dns_name: Some("dev-mac.tail1234.ts.net".to_owned()),
            https_enabled: true,
            phones,
            error: None,
        },
        serve: if fresh { RemoteServe::default() } else { served() },
        pairing: if fresh { None } else { pairing() },
        devices: if fresh { Vec::new() } else { devices },
    }
}

fn packs() -> SettingsPacksValue {
    let pack = |name: &str, description: &str| SettingsPackItem { name: name.to_owned(), title: name.to_owned(), description: description.to_owned() };
    SettingsPacksValue {
        root: format!("{REPO}/server/packs"),
        note: "끈 팩은 다음에 뜨는 세션부터 실리지 않습니다.".to_owned(),
        problem: None,
        packs: vec![
            pack("soguem", "CLI 공통 — 진단·서버·팩 링크. 모든 세션에 실립니다."),
            pack("soguem-meeting", "앱이 녹음·정리한 미팅을 찾고 읽습니다."),
            pack("soguem-knowledge", "지식 검색과 위키 쪽을 쓰는 절차입니다."),
        ],
    }
}

fn suggestions() -> SettingsSuggestValue {
    let option = |value: &str, detail: Option<&str>, recommended: Option<bool>| SettingsOption {
        value: value.to_owned(),
        detail: detail.map(str::to_owned),
        group: None,
        recommended,
    };
    SettingsSuggestValue {
        skills: vec![option("reply-tone", Some("전역 스킬"), Some(true)), option("android-review", Some("전역 스킬"), None)],
        claude_executable: vec![option(&format!("{HOME}/.local/bin/claude"), Some("PATH"), Some(true))],
        agy_executable: vec![option("/opt/homebrew/bin/agy", None, Some(true))],
    }
}

fn app() -> AppStateValue {
    AppStateValue {
        bootstrapped: true,
        onboarding: false,
        sidebar: default_sidebar(),
        meeting_notices: Vec::new(),
        sections: MODULE_CATALOG
            .iter()
            .flat_map(|spec| spec.sections.iter().map(|section| AppSectionValue { id: section.id.clone(), group: section.group }))
            .collect(),
        modules: MODULE_CATALOG
            .iter()
            .map(|spec| AppModuleValue {
                id: spec.id.clone(),
                title: spec.title(),
                description: spec.description(),
                requires: spec.requires.clone(),
                enabled: spec.id != "git",
            })
            .collect(),
        vault_notice: Some("vault 폴더에 vault.json 이 없습니다. 위키 규칙 검사를 건너뜁니다.".to_owned()),
        error: None,
    }
}

fn settings() -> SettingsStateValue {
    new_integration_settings(IntegrationSettingsPatch {
        modules: Some(MODULE_CATALOG.iter().map(|spec| spec.id.clone()).filter(|id| id != "git").collect()),
        soguem_repo_path: Some(REPO.to_owned()),
        vault_path: Some(format!("{HOME}/notes")),
        claude_executable: Some(format!("{HOME}/.local/bin/claude")),
        packs_off: Some(vec!["soguem-meeting".to_owned()]),
        ..IntegrationSettingsPatch::default()
    })
}

struct Scene {
    claimed: ClaimedTopics,
    remote: RefCell<RemoteStatus>,
}

impl Scene {
    fn publish(&self, topic: &str, value: impl Serialize) {
        self.claimed.state(topic, value);
    }

    fn set_remote(&self, change: impl FnOnce(&mut RemoteStatus)) -> Value {
        change(&mut self.remote.borrow_mut());
        self.publish(REMOTE_TOPIC, &*self.remote.borrow());
        Value::Null
    }

    fn answer(&self, name: &str, args: &Value) -> Value {
        match name {
            SettingsCheck::NAME => {
                let settings = serde_json::from_value(args["settings"].clone()).expect("settings");
                json::to_value(SettingsCheckValue { items: check(&settings) })
            }
            SettingsSuggest::NAME => json::to_value(suggestions()),
            SettingsPacks::NAME => json::to_value(packs()),
            SettingsSave::NAME => {
                self.publish(topics::Settings::NAME, &args["settings"]);
                Value::Null
            }
            SettingsSetup::NAME | SettingsTerminal::NAME | AppUpdateCheck::NAME => Value::Null,
            name if name == REMOTE_INTENTS.refresh => json::to_value(&*self.remote.borrow()),
            name if name == REMOTE_INTENTS.serve => self.set_remote(|remote| remote.serve = served()),
            name if name == REMOTE_INTENTS.pair_start => self.set_remote(|remote| remote.pairing = pairing()),
            name if name == REMOTE_INTENTS.pair_reset => self.set_remote(|remote| remote.pairing = None),
            name if name == REMOTE_INTENTS.device_remove => self.set_remote(|remote| remote.devices.retain(|device| args["deviceId"] != value!(device.id))),
            name if name == REMOTE_INTENTS.push_test => json::to_value(RemotePushTestReply { ok: true, error: None }),
            _ => Value::Null,
        }
    }
}

pub fn install(client: &DaemonClient, hash: &str) {
    if INSTALLED.replace(true) {
        return;
    }
    force_scheme(hash.split('/').find(|part| matches!(*part, "light" | "dark")));
    let topics = [topics::App::NAME, topics::Settings::NAME, topics::SettingsForm::NAME, topics::SettingsSetup::NAME, topics::AppUpdate::NAME, REMOTE_TOPIC];
    let claimed = claim_topics(client, move |topic| topics.contains(&topic));
    let scene = Rc::new(Scene { claimed, remote: RefCell::new(remote_status(hash.split('/').any(|part| part == "fresh"))) });
    scene.publish(topics::App::NAME, app());
    scene.publish(topics::SettingsForm::NAME, form());
    scene.publish(topics::SettingsSetup::NAME, SettingsSetupStateValue::default());
    scene.publish(topics::AppUpdate::NAME, update());
    scene.publish(topics::Settings::NAME, settings());
    scene.set_remote(|_| {});
    answer_intents(client, move |name, args| {
        if !ANSWERED.contains(&name) {
            return None;
        }
        let (scene, name, args) = (scene.clone(), name.to_owned(), args.clone());
        Some(
            async move {
                later((), 120).await;
                Ok(scene.answer(&name, &args))
            }
            .boxed_local(),
        )
    });
}
