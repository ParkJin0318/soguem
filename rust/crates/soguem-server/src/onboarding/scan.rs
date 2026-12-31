use std::rc::Rc;

use jskit::{Result, Value, text};
use serde::Serialize;
use serde_json::{Map, json};
use shared_base::MODULE_IDS;
use shared_protocol::{IntegrationSettings, OnboardingChecklistRow, SettingsCheckItem, SettingsOption, SettingsSuggestArgs};

use super::checklist::checklist_count;
use super::draft::DraftSuggestions;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ScannedPart {
    pub label: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingScan {
    pub claude: Option<String>,
    pub agy: Option<String>,
    pub soguem_repo: String,
    pub machine: Vec<ScannedPart>,
}

#[derive(Clone)]
pub struct ScanSeams {
    pub suggestions: Rc<dyn DraftSuggestions>,
    pub check: Rc<dyn Fn(&IntegrationSettings) -> Vec<SettingsCheckItem>>,
}

const DETAIL_LIMIT: i64 = 120;

fn recommended(options: &[SettingsOption]) -> Option<String> {
    options.iter().find(|option| option.recommended == Some(true)).or_else(|| options.first()).map(|option| option.value.clone())
}

fn scanned(item: SettingsCheckItem) -> ScannedPart {
    let detail = if text::len(&item.detail) as i64 > DETAIL_LIMIT { format!("{}…", text::slice(&item.detail, 0, DETAIL_LIMIT)) } else { item.detail };
    ScannedPart { label: item.label, ok: item.ok, detail }
}

pub async fn scan_machine(draft: IntegrationSettings, seams: ScanSeams) -> Result<OnboardingScan> {
    let all = IntegrationSettings { modules: MODULE_IDS.clone(), ..draft };
    let local = seams.suggestions.suggest(SettingsSuggestArgs { modules: all.modules.clone() }).await?;
    Ok(OnboardingScan {
        claude: recommended(&local.claude_executable),
        agy: recommended(&local.agy_executable),
        machine: (seams.check)(&all).into_iter().map(scanned).collect(),
        soguem_repo: all.soguem_repo_path,
    })
}

pub fn draft_summary(draft: &IntegrationSettings, readiness: &[SettingsCheckItem], checklist: &[OnboardingChecklistRow]) -> Map<String, Value> {
    let count = checklist_count(checklist);
    let calendar = if text::trim(&draft.calendar_ics_url).is_empty() { "(비어 있음)" } else { "(적혀 있음)" };
    let missing: Vec<String> = readiness.iter().filter(|item| !item.ok).map(|item| format!("{}: {}", item.label, item.detail)).collect();
    let entries = [
        ("locale", json!(draft.locale)),
        ("modules", json!(draft.modules)),
        ("claudeExecutable", json!(draft.claude_executable)),
        ("agyExecutable", json!(draft.agy_executable)),
        ("soguemRepoPath", json!(draft.soguem_repo_path)),
        ("vaultPath", json!(draft.vault_path)),
        ("calendarICSURL", json!(calendar)),
        ("theme", json!(draft.theme)),
        ("filled", json!(format!("{}/{}", count.filled, count.fields))),
        ("missing", json!(missing)),
    ];
    entries.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}
