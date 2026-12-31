use jskit::{Result, bail, json, text};
use serde_json::{Map, Value};
use server_data::sys::{dirname, exists, join, mkdir_all, read_text, rename, write_file};
use shared_base::t;

jskit::string_enum! {
    pub enum SettingsFileSource { UserSettings = "userSettings", ProjectSettings = "projectSettings", LocalSettings = "localSettings" }
    pub enum PermissionBehavior { Allow = "allow", Ask = "ask", Deny = "deny" }
    pub enum RuleOperation { Add = "add", Remove = "remove" }
}

pub const SETTINGS_FILE_SOURCES: &[SettingsFileSource] = SettingsFileSource::ALL;

pub fn settings_file_path(source: SettingsFileSource, home: &str, project_dir: &str) -> String {
    match source {
        SettingsFileSource::UserSettings => join(&[home, ".claude", "settings.json"]),
        SettingsFileSource::ProjectSettings => join(&[project_dir, ".claude", "settings.json"]),
        SettingsFileSource::LocalSettings => join(&[project_dir, ".claude", "settings.local.json"]),
    }
}

pub fn is_settings_file_source(source: &str) -> bool {
    SettingsFileSource::parse(source).is_some()
}

pub fn edit_permission_rule(path: &str, behavior: PermissionBehavior, rule: &str, operation: RuleOperation) -> Result<bool> {
    let mut settings = read_settings(path)?;
    let mut permissions = settings.get("permissions").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut rules = permissions.get(behavior.as_str()).and_then(Value::as_array).cloned().unwrap_or_default();
    let present = rules.iter().any(|entry| entry == rule);
    if present == (operation == RuleOperation::Add) {
        return Ok(false);
    }
    match operation {
        RuleOperation::Add => rules.push(rule.into()),
        RuleOperation::Remove => rules.retain(|entry| entry != rule),
    }
    permissions.insert(behavior.as_str().to_owned(), rules.into());
    settings.insert("permissions".to_owned(), permissions.into());
    write_settings(path, settings)?;
    Ok(true)
}

pub fn set_settings_value(path: &str, key: &str, value: Option<Value>) -> Result<bool> {
    let mut settings = read_settings(path)?;
    match value {
        None => {
            if settings.shift_remove(key).is_none() {
                return Ok(false);
            }
        }
        Some(value) => {
            let nested = value.is_object() || value.is_array();
            if !nested && settings.get(key).is_some_and(|current| json::equals(current, &value)) {
                return Ok(false);
            }
            settings.insert(key.to_owned(), value);
        }
    }
    write_settings(path, settings)?;
    Ok(true)
}

pub fn add_to_settings_list(path: &str, key: &str, values: &[&str]) -> Result<bool> {
    let mut settings = read_settings(path)?;
    let mut list = settings.get(key).and_then(Value::as_array).cloned().unwrap_or_default();
    let added: Vec<Value> = values.iter().filter(|value| !list.iter().any(|entry| entry == *value)).map(|value| (*value).into()).collect();
    if added.is_empty() {
        return Ok(false);
    }
    list.extend(added);
    settings.insert(key.to_owned(), list.into());
    write_settings(path, settings)?;
    Ok(true)
}

pub fn settings_value(path: &str, key: &str) -> Option<Value> {
    read_settings(path).ok()?.shift_remove(key)
}

fn read_settings(path: &str) -> Result<Map<String, Value>> {
    if !exists(path) {
        return Ok(Map::new());
    }
    let content = read_text(path)?;
    if text::trim(&content).is_empty() {
        return Ok(Map::new());
    }
    match json::parse(&content) {
        Some(Value::Object(settings)) => Ok(settings),
        Some(_) => bail!("{}", t!("Left the settings file unchanged because its top level isn't an object: {path}", path = path)),
        None => bail!("{}", t!("Left the settings file unchanged because it isn't valid JSON: {path}", path = path)),
    }
}

fn write_settings(path: &str, settings: Map<String, Value>) -> Result<()> {
    mkdir_all(&dirname(path))?;
    let temporary = format!("{path}.soguem-{}.tmp", std::process::id());
    write_file(&temporary, format!("{}\n", json::pretty(&settings)))?;
    rename(&temporary, path)
}
