use serde_json::Value;
use shared_base::resolve_modules;
use zodlite::{array, enumeration, object, shape, string};

use super::none;
use crate::models::integration_settings_schema;
use crate::protocol::*;
use crate::wire::NoArgs;

fn resolved(modules: Value) -> Value {
    let modules: Vec<&str> = modules.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    resolve_modules(&modules).into()
}

intents! {
    "app.update.check" => AppUpdateCheck(NoArgs) -> () = none();
    "app.update.restart" => AppUpdateRestart(NoArgs) -> () = none();
    "settings.save" => SettingsSave(SettingsSaveArgs) -> () = object(shape! { "settings": integration_settings_schema() });
    "settings.check" => SettingsCheck(SettingsCheckArgs) -> SettingsCheckValue = object(shape! { "settings": integration_settings_schema() });
    "settings.terminal" => SettingsTerminal(SettingsTerminalArgs) -> () = object(shape! { "settings": integration_settings_schema(), "command": string() });
    "settings.suggest" => SettingsSuggest(SettingsSuggestArgs) -> SettingsSuggestValue = object(shape! { "modules": array(string()).transform(resolved) });
    "settings.packs" => SettingsPacks(NoArgs) -> SettingsPacksValue = none();
    "settings.setup" => SettingsSetup(SettingsSetupArgs) -> () = object(shape! { "id": enumeration(SETTINGS_SETUP_IDS) });
}
