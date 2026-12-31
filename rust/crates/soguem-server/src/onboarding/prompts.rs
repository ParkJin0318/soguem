use std::sync::LazyLock;

use agent_drivers::protocol::{PromptAsset, prompt_asset, render_prompt};
use jskit::{Result, json};
use serde::Serialize;
use serde_json::json;
use serde_json::ser::{PrettyFormatter, Serializer};
use shared_base::MODULE_CATALOG;
use shared_content::genui::a2ui::{A2UIAction, A2UICatalog, catalog_reference};

const CONTRACT_TEXT: &str = include_str!("../../prompts/onboarding-contract.md");
const KICKOFF_TEXT: &str = include_str!("../../prompts/onboarding-kickoff.md");
const ACTION_TEXT: &str = include_str!("../../prompts/onboarding-action.md");

static CONTRACT: LazyLock<PromptAsset> = LazyLock::new(|| embedded("onboarding-contract", CONTRACT_TEXT));
static KICKOFF: LazyLock<PromptAsset> = LazyLock::new(|| embedded("onboarding-kickoff", KICKOFF_TEXT));
static ACTION: LazyLock<PromptAsset> = LazyLock::new(|| embedded("onboarding-action", ACTION_TEXT));

fn embedded(name: &str, source: &str) -> PromptAsset {
    prompt_asset(name, source).unwrap_or_else(|error| panic!("{error}"))
}

pub fn onboarding_prompt_assets() -> [&'static PromptAsset; 3] {
    [&CONTRACT, &KICKOFF, &ACTION]
}

fn module_lines() -> String {
    let line = |spec: &shared_base::ModuleSpec| {
        let requires = if spec.requires.is_empty() { String::new() } else { format!(" (함께 켜짐: {})", spec.requires.join(", ")) };
        let parent = spec.parent.as_ref().map_or_else(String::new, |parent| format!(" ({parent} 의 하위 기능)"));
        format!("- {} {}: {}{requires}{parent}", spec.id, spec.title(), spec.description())
    };
    MODULE_CATALOG.iter().map(line).collect::<Vec<_>>().join("\n")
}

pub fn onboarding_system_prompt(catalog: &A2UICatalog) -> Result<String> {
    render_prompt(&CONTRACT, &[("catalogId", &catalog.id), ("catalog", &catalog_reference(catalog)), ("modules", &module_lines())])
}

fn bullets(lines: &[String]) -> String {
    if lines.is_empty() {
        return "- 없음".to_owned();
    }
    lines.iter().map(|line| format!("- {line}")).collect::<Vec<_>>().join("\n")
}

fn indented(value: &impl Serialize) -> Result<String> {
    let mut bytes = Vec::new();
    value.serialize(&mut Serializer::with_formatter(&mut bytes, PrettyFormatter::with_indent(b" ")))?;
    Ok(String::from_utf8(bytes)?)
}

pub fn onboarding_kickoff(scan: &impl Serialize, draft: &impl Serialize, remaining: &[String]) -> Result<String> {
    render_prompt(&KICKOFF, &[("scan", &indented(scan)?), ("draft", &json::stringify(draft)), ("remaining", &bullets(remaining))])
}

pub fn onboarding_action_turn(label: &str, action: &A2UIAction, changes: &[String], draft: &impl Serialize, remaining: &[String]) -> Result<String> {
    render_prompt(
        &ACTION,
        &[
            ("label", label),
            ("action", &json::stringify(&json!({ "action": action }))),
            ("changes", &bullets(changes)),
            ("draft", &json::stringify(draft)),
            ("remaining", &bullets(remaining)),
        ],
    )
}
