use std::cell::RefCell;
use std::rc::Rc;

use jskit::{Result, bail};
use serde_json::{Value, json};
use shared_content::{A2UISurface, A2UISurfaces, validate_render};
use shared_protocol::models::{IntegrationSettings, IntegrationSettingsPatch};
use shared_protocol::onboarding::{ChecklistPlace, ONBOARDING_CATALOG_ID, chat_steps, checklist_count, draft_checklist, onboarding_catalog};
use shared_protocol::protocol::onboarding::{
    OnboardingChatActionArgs, OnboardingChatAvailability, OnboardingChatItem, OnboardingChatProgress, OnboardingChatStatus, OnboardingChatStreamEvent,
    OnboardingChatValue, OnboardingStreamSurface, OnboardingStreamText, OnboardingSurfaceState,
};
use ui_base::after;

const C: &str = ONBOARDING_CATALOG_ID;

jskit::string_enum! {
    enum Screen { Work = "work", Modules = "modules", Vault = "vault", Start = "start" }
}

fn screen(name: Screen) -> Vec<Value> {
    let screen = match name {
        Screen::Work => json!([
            { "createSurface": { "surfaceId": "work", "catalogId": C } },
            { "updateComponents": { "surfaceId": "work", "components": [
                { "id": "root", "component": "Column", "children": ["pick", "row"] },
                {
                    "id": "pick", "component": "ChoicePicker", "selection": "multiple", "value": { "path": "/work" }, "options": [
                        { "value": "code", "label": "코드 작업", "description": "Claude Code 세션으로 구현하고 커밋합니다", "icon": "code" },
                        { "value": "meeting", "label": "회의 녹음·정리", "description": "통화를 녹음하고 요약을 남깁니다", "icon": "meeting" },
                        { "value": "notes", "label": "문서·지식 정리", "description": "개인 위키를 읽고 씁니다", "icon": "notes" },
                        { "value": "schedule", "label": "일정 관리", "description": "회의 일정을 보고 시작을 알립니다", "icon": "calendar" },
                    ],
                },
                { "id": "row", "component": "Row", "children": ["next"] },
                { "id": "next", "component": "Button", "label": "다음", "variant": "primary", "action": { "event": { "name": "work_done", "context": { "work": { "path": "/work" } } } } },
            ] } },
        ]),
        Screen::Modules => json!([
            { "createSurface": { "surfaceId": "modules", "catalogId": C } },
            { "updateDataModel": { "surfaceId": "modules", "path": "/modules", "value": ["sessions", "git", "wiki"] } },
            { "updateComponents": { "surfaceId": "modules", "components": [
                { "id": "root", "component": "Column", "children": ["picker", "row"] },
                { "id": "picker", "component": "ModulePicker", "value": { "path": "/modules" }, "reasons": {
                    "sessions": "Claude Code 가 이 맥에 있습니다", "git": "코드 작업을 한다고 하셨습니다",
                    "wiki": "문서·지식 정리를 한다고 하셨습니다",
                } },
                { "id": "row", "component": "Row", "children": ["next"] },
                { "id": "next", "component": "Button", "label": "이대로 갑니다", "variant": "primary", "action": { "event": { "name": "modules_done", "context": { "modules": { "path": "/modules" } } } } },
            ] } },
        ]),
        Screen::Vault => json!([
            { "createSurface": { "surfaceId": "vault", "catalogId": C } },
            { "updateComponents": { "surfaceId": "vault", "components": [
                { "id": "root", "component": "Column", "children": ["field", "row"] },
                { "id": "field", "component": "PathField", "field": "vaultPath", "value": { "path": "/vault" } },
                { "id": "row", "component": "Row", "children": ["next"] },
                { "id": "next", "component": "Button", "label": "다음", "variant": "primary", "action": { "event": { "name": "vault_done", "context": { "vault": { "path": "/vault" } } } } },
            ] } },
        ]),
        Screen::Start => json!([
            { "createSurface": { "surfaceId": "start", "catalogId": C } },
            { "updateComponents": { "surfaceId": "start", "components": [
                { "id": "root", "component": "Column", "children": ["ready", "card"] },
                { "id": "ready", "component": "ReadinessList" },
                { "id": "card", "component": "StartCard" },
            ] } },
        ]),
    };
    match screen {
        Value::Array(messages) => messages,
        _ => Vec::new(),
    }
}

fn says(name: Screen) -> &'static str {
    match name {
        Screen::Work => "이 맥에서 Claude Code 를 찾았습니다. 먼저 주로 하시는 일을 골라 주십시오.",
        Screen::Modules => "코드 작업과 문서 정리라 아래 셋을 켜 두었습니다. 필요 없는 것은 끄고, 더 쓸 것은 「다른 기능」에서 켜 주십시오.",
        Screen::Vault => "위키가 읽을 vault 폴더를 확인해 주십시오. 비우면 soguem 레포의 llm-wiki 를 씁니다.",
        Screen::Start => "준비가 끝났습니다. 빠진 준비물은 시작한 뒤 설정에서 채워도 됩니다.",
    }
}

fn surface_of(name: Screen) -> A2UISurface {
    let result = validate_render(&onboarding_catalog(), &A2UISurfaces::new(), &screen(name));
    assert!(result.errors.is_empty(), "픽스처 화면 {name}: {}", result.errors.join("; "));
    result.surfaces[name.as_str()].clone()
}

fn first_half(text: &str) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    String::from_utf16_lossy(&units[..units.len().div_ceil(2)])
}

pub struct FixturePlace;

impl ChecklistPlace for FixturePlace {
    fn exists(&self, _path: &str) -> bool {
        true
    }

    fn vault(&self, settings: &IntegrationSettings) -> String {
        let vault = jskit::text::trim(&settings.vault_path);
        if vault.is_empty() { format!("{}/llm-wiki", settings.soguem_repo_path) } else { vault.to_owned() }
    }
}

pub struct ChatFixtureIO {
    pub draft: Box<dyn Fn() -> IntegrationSettings>,
    pub patch: Box<dyn Fn(IntegrationSettingsPatch)>,
    pub publish: Box<dyn Fn(OnboardingChatValue)>,
    pub emit: Box<dyn Fn(OnboardingChatStreamEvent)>,
    pub opened: bool,
}

struct Talk {
    sequence: usize,
    status: OnboardingChatStatus,
    items: Vec<OnboardingChatItem>,
    step: usize,
}

impl Talk {
    fn id(&mut self) -> String {
        self.sequence += 1;
        format!("item-{}", self.sequence)
    }

    fn opening() -> Self {
        Self { sequence: 0, status: OnboardingChatStatus::Idle, items: Vec::new(), step: 0 }
    }

    fn opened() -> Self {
        let mut talk = Self { status: OnboardingChatStatus::Waiting, step: 2, ..Self::opening() };
        let work = A2UISurface { data_model: json!({ "work": ["code", "notes"] }), ..surface_of(Screen::Work) };
        talk.say(says(Screen::Work));
        talk.show(work, OnboardingSurfaceState::Answered);
        talk.press("다음".to_owned(), Vec::new());
        talk.say(says(Screen::Modules));
        talk.show(surface_of(Screen::Modules), OnboardingSurfaceState::Open);
        talk
    }

    fn say(&mut self, text: &str) {
        let id = self.id();
        self.items.push(OnboardingChatItem::Agent { id, text: text.to_owned() });
    }

    fn hear(&mut self, text: String) {
        let id = self.id();
        self.items.push(OnboardingChatItem::Human { id, text });
    }

    fn show(&mut self, surface: A2UISurface, state: OnboardingSurfaceState) {
        let id = self.id();
        self.items.push(OnboardingChatItem::Surface { id, surface, state });
    }

    fn press(&mut self, label: String, changes: Vec<String>) {
        let id = self.id();
        self.items.push(OnboardingChatItem::Action { id, label, changes });
    }

    fn answer(
        &mut self,
        OnboardingChatActionArgs { surface_id, component_id, data_model }: OnboardingChatActionArgs,
    ) -> Result<(IntegrationSettingsPatch, Vec<String>)> {
        let asked = self.items.iter_mut().find_map(|item| match item {
            OnboardingChatItem::Surface { surface, state, .. } if surface.surface_id == surface_id && *state == OnboardingSurfaceState::Open => {
                Some((surface, state))
            }
            _ => None,
        });
        let Some((surface, state)) = asked else { bail!("이 화면은 이미 답했거나 닫혔습니다.") };
        let mut patch = IntegrationSettingsPatch::default();
        let mut changes = Vec::new();
        if let Some(modules) = data_model.get("modules").and_then(Value::as_array) {
            let modules: Vec<String> = modules.iter().filter_map(Value::as_str).map(str::to_owned).collect();
            changes.push(format!("켤 기능: {}", modules.join(", ")));
            patch.modules = Some(modules);
        }
        if let Some(vault) = data_model.get("vault").and_then(Value::as_str) {
            let vault = jskit::text::trim(vault);
            changes.push(format!("vault 폴더: {}", if vault.is_empty() { "비움" } else { vault }));
            patch.vault_path = Some(vault.to_owned());
        }
        let label = surface.components.get(&component_id).and_then(|component| component.prop("label")).and_then(Value::as_str).unwrap_or("다음").to_owned();
        surface.data_model = data_model;
        *state = OnboardingSurfaceState::Answered;
        self.press(label, changes.clone());
        Ok((patch, changes))
    }
}

#[derive(Clone)]
pub struct ChatFixture {
    io: Rc<ChatFixtureIO>,
    talk: Rc<RefCell<Talk>>,
}

pub fn chat_fixture(io: ChatFixtureIO) -> ChatFixture {
    let talk = if io.opened { Talk::opened() } else { Talk::opening() };
    ChatFixture { io: Rc::new(io), talk: Rc::new(RefCell::new(talk)) }
}

impl ChatFixture {
    pub fn value(&self) -> OnboardingChatValue {
        let draft = (self.io.draft)();
        let count = checklist_count(&draft_checklist(&draft, &FixturePlace));
        let talk = self.talk.borrow();
        OnboardingChatValue {
            availability: OnboardingChatAvailability::Ready { account: "dev@example.com".to_owned(), agent: None },
            status: talk.status,
            failure: None,
            items: talk.items.clone(),
            progress: OnboardingChatProgress {
                modules: draft.modules.len() as i64,
                filled: count.filled,
                fields: count.fields,
                steps: chat_steps(&talk.items),
            },
        }
    }

    fn publish(&self) {
        (self.io.publish)(self.value());
    }

    fn emit(&self, text: Option<String>, surface: Option<A2UISurface>) {
        (self.io.emit)(OnboardingChatStreamEvent {
            text: text.map(|text| OnboardingStreamText { id: "stream".to_owned(), text }),
            surface: surface.map(|surface| OnboardingStreamSurface { id: "preview".to_owned(), surface }),
        });
    }

    fn next(&self) {
        let step = self.talk.borrow().step;
        let Some(&name) = Screen::ALL.get(step) else { return };
        {
            let mut talk = self.talk.borrow_mut();
            talk.step += 1;
            talk.status = OnboardingChatStatus::Thinking;
        }
        self.publish();
        let surface = surface_of(name);
        let text = says(name);
        let fixture = self.clone();
        after(400, move || fixture.emit(Some(first_half(text)), None));
        let fixture = self.clone();
        let preview = A2UISurface { components: surface.components.clone().into_iter().take(2).collect(), ..surface.clone() };
        after(900, move || fixture.emit(Some(text.to_owned()), Some(preview)));
        let fixture = self.clone();
        after(1600, move || {
            fixture.emit(None, None);
            {
                let mut talk = fixture.talk.borrow_mut();
                talk.say(text);
                talk.show(surface, OnboardingSurfaceState::Open);
                talk.status = OnboardingChatStatus::Waiting;
            }
            fixture.publish();
        });
    }

    pub fn start(&self) {
        if self.talk.borrow().status == OnboardingChatStatus::Idle {
            self.next();
        }
    }

    pub fn action(&self, args: OnboardingChatActionArgs) -> Result<()> {
        let (patch, changes) = self.talk.borrow_mut().answer(args)?;
        if !changes.is_empty() {
            (self.io.patch)(patch);
        }
        self.next();
        Ok(())
    }

    pub fn send(&self, text: String) {
        {
            let mut talk = self.talk.borrow_mut();
            talk.hear(text);
            talk.say("말씀하신 대로 반영하겠습니다. 화면에서 이어 골라 주십시오.");
        }
        self.publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shared_protocol::models::new_integration_settings;

    fn press(surface_id: &str, data_model: Value) -> OnboardingChatActionArgs {
        OnboardingChatActionArgs { surface_id: surface_id.to_owned(), component_id: "next".to_owned(), data_model }
    }

    #[test]
    fn 픽스처_화면은_모두_카탈로그_검사를_지난다() {
        for &name in Screen::ALL {
            let surface = surface_of(name);
            assert_eq!(surface.surface_id, name.as_str());
            assert!(surface.components.contains_key("root"));
        }
    }

    #[test]
    fn 열린_화면에_답하면_고른_값이_초안_변경이_된다() {
        let mut talk = Talk::opened();
        let ids: Vec<&str> = talk.items.iter().map(OnboardingChatItem::id).collect();
        assert_eq!(ids, ["item-1", "item-2", "item-3", "item-4", "item-5"]);
        let (patch, changes) = talk.answer(press("modules", json!({ "modules": ["sessions", 3, "wiki"] }))).unwrap();
        assert_eq!(patch.modules.unwrap(), ["sessions", "wiki"]);
        assert_eq!(changes, ["켤 기능: sessions, wiki"]);
        assert!(matches!(&talk.items[4], OnboardingChatItem::Surface { state: OnboardingSurfaceState::Answered, .. }));
        assert!(matches!(&talk.items[5], OnboardingChatItem::Action { label, .. } if label == "이대로 갑니다"));
        assert_eq!(talk.answer(press("modules", json!({}))).unwrap_err().to_string(), "이 화면은 이미 답했거나 닫혔습니다.");
    }

    #[test]
    fn 빈_vault_는_비움으로_적는다() {
        let mut talk = Talk::opening();
        talk.show(surface_of(Screen::Vault), OnboardingSurfaceState::Open);
        let (patch, changes) = talk.answer(press("vault", json!({ "vault": "  " }))).unwrap();
        assert_eq!((patch.vault_path.as_deref(), changes), (Some(""), vec!["vault 폴더: 비움".to_owned()]));
    }

    #[test]
    fn 흘러나오는_글은_utf16_길이의_절반을_올려_자른다() {
        assert_eq!(first_half("가나다"), "가나");
        assert_eq!(first_half("abcd"), "ab");
        assert_eq!(first_half(""), "");
    }

    #[test]
    fn 비운_vault_는_레포의_llm_wiki_로_읽는다() {
        let settings = |vault: &str| {
            new_integration_settings(IntegrationSettingsPatch {
                soguem_repo_path: Some("/repo".to_owned()),
                vault_path: Some(vault.to_owned()),
                ..IntegrationSettingsPatch::default()
            })
        };
        assert_eq!(FixturePlace.vault(&settings(" ")), "/repo/llm-wiki");
        assert_eq!(FixturePlace.vault(&settings("/notes ")), "/notes");
        assert!(FixturePlace.exists("/없는/길"));
    }
}
