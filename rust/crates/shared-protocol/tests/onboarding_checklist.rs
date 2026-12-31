mod support;

use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use shared_content::A2UISurface;
use shared_protocol::{
    ChecklistCount, ChecklistPlace, IntegrationSettings, IntegrationSettingsPatch, ONBOARDING_CATALOG_ID, OnboardingChatItem, OnboardingChecklistRow,
    OnboardingChecklistState, OnboardingField, OnboardingStep, OnboardingStepID, OnboardingStepState, OnboardingSurfaceState, chat_steps, checklist_count,
    draft_checklist, new_integration_settings, remaining_lines,
};
use support::{korean, read};

struct Place(&'static [&'static str]);

impl ChecklistPlace for Place {
    fn exists(&self, path: &str) -> bool {
        !self.0.contains(&path)
    }

    fn vault(&self, settings: &IntegrationSettings) -> String {
        match settings.vault_path.trim() {
            "" => format!("{}/llm-wiki", settings.soguem_repo_path),
            written => written.to_owned(),
        }
    }
}

fn settings(modules: &[&str], patch: IntegrationSettingsPatch) -> IntegrationSettings {
    korean();
    new_integration_settings(IntegrationSettingsPatch {
        soguem_repo_path: patch.soguem_repo_path.or(Some("/repo/soguem".into())),
        claude_executable: patch.claude_executable.or(Some("/bin/claude".into())),
        modules: Some(modules.iter().map(|id| (*id).into()).collect()),
        ..patch
    })
}

fn rows(modules: &[&str], patch: IntegrationSettingsPatch, missing: &'static [&'static str]) -> Vec<OnboardingChecklistRow> {
    draft_checklist(&settings(modules, patch), &Place(missing))
}

fn fields(rows: &[OnboardingChecklistRow]) -> Vec<&str> {
    rows.iter().map(|row| row.field.as_str()).collect()
}

fn row(rows: &[OnboardingChecklistRow], field: OnboardingField) -> &OnboardingChecklistRow {
    rows.iter().find(|row| row.field == field).unwrap()
}

fn agents(rows: Vec<OnboardingChecklistRow>) -> Vec<OnboardingChecklistRow> {
    rows.into_iter().filter(|row| row.field.as_str().ends_with("Executable")).collect()
}

fn patch() -> IntegrationSettingsPatch {
    IntegrationSettingsPatch::default()
}

#[test]
fn 칸_점검_고른_기능이_쓰는_칸만_옛_양식의_차례로_낸다() {
    assert_eq!(fields(&rows(&["meetings"], patch(), &[])), ["claudeExecutable"]);
    let all = rows(&["sessions", "wiki", "git", "calendar"], patch(), &[]);
    assert_eq!(fields(&all), ["claudeExecutable", "soguemRepoPath", "vaultPath", "calendarICSURL"]);
    assert_eq!(rows(&["plugins"], patch(), &[]), []);
}

#[test]
fn 칸_점검_이름만_적은_claude_와_없는_폴더는_빈_칸이다() {
    let written = IntegrationSettingsPatch { claude_executable: Some("claude".into()), vault_path: Some("~/notes".into()), ..patch() };
    let rows = rows(&["sessions", "wiki"], written, &["~/notes"]);
    let claude = row(&rows, OnboardingField::ClaudeExecutable);
    assert_eq!((claude.state, claude.value.as_deref()), (OnboardingChecklistState::Empty, Some("claude")));
    let vault = row(&rows, OnboardingField::VaultPath);
    assert_eq!((vault.state, vault.value.as_deref(), vault.note.as_deref()), (OnboardingChecklistState::Empty, Some("~/notes"), Some("이 폴더가 없습니다")));
}

#[test]
fn 칸_점검_에이전트는_하나만_적혀_있어도_된다_적힌_칸만_내고_하나도_없으면_첫_칸을_채우라고_하고_나머지는_대신_채워도_되는_칸이다() {
    let written = |claude: &str, agy: &str| IntegrationSettingsPatch { claude_executable: Some(claude.into()), agy_executable: Some(agy.into()), ..patch() };
    let agy_only = agents(rows(&["sessions"], written("claude", "/opt/homebrew/bin/agy"), &[]));
    assert_eq!(
        agy_only,
        [OnboardingChecklistRow {
            field: OnboardingField::AgyExecutable,
            label: "agy 경로".into(),
            uses: "세션".into(),
            value: Some("/opt/homebrew/bin/agy".into()),
            state: OnboardingChecklistState::Filled,
            note: None,
        }]
    );
    let both: Vec<_> = rows(&["meetings"], written("/bin/claude", "~/bin/agy"), &[]).iter().map(|row| (row.field, row.state)).collect();
    assert_eq!(
        both,
        [(OnboardingField::ClaudeExecutable, OnboardingChecklistState::Filled), (OnboardingField::AgyExecutable, OnboardingChecklistState::Filled)]
    );
    let none = agents(rows(&["sessions"], written("claude", "agy"), &[]));
    let shown: Vec<_> = none.iter().map(|row| (row.field, row.state, row.note.as_deref())).collect();
    assert_eq!(
        shown,
        [
            (OnboardingField::ClaudeExecutable, OnboardingChecklistState::Empty, Some("이름만 적으면 앱이 못 찾을 수 있습니다")),
            (OnboardingField::AgyExecutable, OnboardingChecklistState::Optional, Some("claude 경로 대신 이 칸만 채워도 됩니다")),
        ]
    );
    assert_eq!(checklist_count(&none), ChecklistCount { filled: 0, fields: 1 });
}

#[test]
fn 칸_점검_soguem_레포는_세션을_켰을_때만_묻고_비우거나_없는_폴더여도_비워도_되는_칸이라_세지_않는다_팩은_앱에_실린_것이다() {
    let blank = rows(&["sessions"], IntegrationSettingsPatch { soguem_repo_path: Some(String::new()), ..patch() }, &[]);
    let repo = row(&blank, OnboardingField::SoguemRepoPath);
    assert_eq!(
        (repo.state, repo.note.as_deref()),
        (OnboardingChecklistState::Optional, Some("비우면 ~/Documents/GitHub(없으면 홈) 아래 폴더를 새 세션 메뉴에 냅니다"))
    );
    let gone = rows(&["sessions"], patch(), &["/repo/soguem"]);
    let repo = row(&gone, OnboardingField::SoguemRepoPath);
    assert_eq!(
        (repo.state, repo.value.as_deref(), repo.note.as_deref()),
        (OnboardingChecklistState::Optional, Some("/repo/soguem"), Some("이 폴더가 없습니다"))
    );
    assert_eq!(checklist_count(&gone), ChecklistCount { filled: 1, fields: 1 });
    assert_eq!(remaining_lines(&gone, &[]), ["칸 soguemRepoPath(soguem 레포 · 쓰는 기능 세션 · PathField): /repo/soguem — 이 폴더가 없습니다"]);
    assert_eq!(row(&rows(&["sessions"], patch(), &[]), OnboardingField::SoguemRepoPath).state, OnboardingChecklistState::Filled);
    assert!(!fields(&rows(&["git", "plugins", "genui"], patch(), &[])).contains(&"soguemRepoPath"));
}

#[test]
fn 칸_점검_비운_vault_는_기본_자리가_있으면_기본값이고_세지_않는다() {
    let present = rows(&["wiki"], patch(), &[]);
    assert_eq!(
        present,
        [OnboardingChecklistRow {
            field: OnboardingField::VaultPath,
            label: "vault 폴더".into(),
            uses: "위키".into(),
            value: Some("/repo/soguem/llm-wiki".into()),
            state: OnboardingChecklistState::Fallback,
            note: None,
        }]
    );
    assert_eq!(checklist_count(&present), ChecklistCount { filled: 0, fields: 0 });
    let missing = rows(&["wiki"], patch(), &["/repo/soguem/llm-wiki"]);
    assert_eq!((missing[0].state, missing[0].note.as_deref()), (OnboardingChecklistState::Empty, Some("기본 자리에 폴더가 없습니다")));
}

#[test]
fn 칸_점검_캘린더_주소는_적혔는지만_싣는다() {
    let ics = "https://calendar.google.com/calendar/ical/me/private-abc123/basic.ics";
    let rows = rows(&["calendar"], IntegrationSettingsPatch { calendar_ics_url: Some(ics.into()), ..patch() }, &[]);
    assert_eq!(
        (rows[0].field, rows[0].value.as_deref(), rows[0].state),
        (OnboardingField::CalendarIcsUrl, Some("적혀 있음"), OnboardingChecklistState::Filled)
    );
    assert!(!serde_json::to_string(&rows[0]).unwrap().contains("private-abc123"));
}

#[test]
fn 남은_것_채운_칸은_빼고_부품_이름까지_적는다() {
    let rows = rows(&["calendar"], patch(), &[]);
    let readiness: Vec<_> = read(&json!([
        { "modules": ["meetings"], "label": "전사 환경", "ok": false, "detail": "없습니다." },
        { "modules": ["git"], "label": "git", "ok": true, "detail": "/usr/bin/git" },
        { "modules": ["calendar"], "label": "캘린더 ICS 주소", "ok": false, "detail": "비어 있습니다.", "field": "calendarICSURL" },
    ]));
    assert_eq!(
        remaining_lines(&rows, &readiness),
        ["칸 calendarICSURL(캘린더 ICS 주소 · 쓰는 기능 캘린더 · SecretField): 비어 있음", "준비물(ReadinessList): 1개 빠짐 — 전사 환경"]
    );
}

fn surface(id: &str, components: &[&str]) -> OnboardingChatItem {
    korean();
    let components: Map<String, Value> =
        components.iter().enumerate().map(|(index, component)| (format!("c{index}"), json!({ "id": format!("c{index}"), "component": component }))).collect();
    OnboardingChatItem::Surface {
        id: id.into(),
        state: OnboardingSurfaceState::Answered,
        surface: A2UISurface {
            surface_id: id.into(),
            catalog_id: ONBOARDING_CATALOG_ID.into(),
            data_model: read(&json!({})),
            components: read::<IndexMap<_, _>>(&components.into()),
        },
    }
}

fn states(steps: &[OnboardingStep]) -> Vec<&str> {
    steps.iter().map(|step| step.state.as_str()).collect()
}

#[test]
fn 단계_화면이_없으면_하는_일부터다() {
    assert_eq!(states(&chat_steps(&[])), ["current", "todo", "todo", "todo", "todo"]);
}

#[test]
fn 단계_들른_단계는_끝_거치지_않은_단계는_건너뜀() {
    let items = [surface("a", &["ChoicePicker", "Button"]), surface("b", &["ModulePicker", "Button"]), surface("c", &["StartCard"])];
    let steps: Vec<String> = chat_steps(&items).iter().map(|step| format!("{}:{}", step.id, step.state)).collect();
    assert_eq!(steps, ["work:done", "modules:done", "values:skipped", "ready:skipped", "start:current"]);
}

#[test]
fn 단계_되묻는_화면은_앞_단계를_잇고_기능으로_돌아가면_뒤_단계는_다시_남은_것이다() {
    let items = [
        surface("a", &["ChoicePicker"]),
        surface("b", &["ModulePicker"]),
        surface("c", &["PathField"]),
        surface("d", &["Text", "ChoicePicker"]),
        surface("e", &["ModulePicker"]),
    ];
    let asked = chat_steps(&items[..4]);
    assert_eq!(asked.iter().find(|step| step.state == OnboardingStepState::Current).map(|step| step.id), Some(OnboardingStepID::Values));
    assert_eq!(states(&chat_steps(&items)), ["done", "current", "todo", "todo", "todo"]);
}
