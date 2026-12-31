use serde::{Deserialize, Serialize};

pub const DEVICES_TOPIC: &str = "devices.list";
pub const DEVICE_SCREEN_STREAM: &str = "devices.screen";

pub fn device_session_topic(session_id: &str) -> String {
    format!("devices.session:{session_id}")
}

pub fn device_open_topic(session_id: &str) -> String {
    format!("devices.open:{session_id}")
}

jskit::string_enum! {
    pub enum DevicePlatform { Android = "android", Ios = "ios" }
}

jskit::string_enum! {
    pub enum DevicePower { Booted = "booted", Booting = "booting", Shutdown = "shutdown", Blocked = "blocked" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceView {
    pub id: String,
    pub platform: DevicePlatform,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub power: DevicePower,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub physical: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DevicesUnavailable {
    pub platform: DevicePlatform,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DevicesValue {
    pub devices: Vec<DeviceView>,
    pub unavailable: Vec<DevicesUnavailable>,
}

jskit::string_enum! {
    pub enum DeviceSessionStatus { Idle = "idle", Booting = "booting", Ready = "ready", Failed = "failed" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSessionValue {
    pub status: DeviceSessionStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub buttons: Vec<DeviceButton>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<DeviceRecordingView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capturing: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved: Option<DeviceSavedView>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRecordingView {
    pub started_at: String,
    pub saving: bool,
}

jskit::string_enum! {
    pub enum DeviceSavedTone { Success = "success", Warning = "warning", Error = "error" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DeviceSavedView {
    pub id: String,
    pub tone: DeviceSavedTone,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

jskit::string_enum! {
    pub enum DeviceButton {
        Home = "home", Back = "back", AppSwitcher = "app-switcher", Lock = "lock", VolumeUp = "volume-up", VolumeDown = "volume-down",
    }
}

pub const DEVICE_BUTTONS: &[DeviceButton] = DeviceButton::ALL;
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DevicesAttachArgs {
    pub id: String,
    pub device: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DevicesShutdownArgs {
    pub device: String,
}

jskit::string_enum! {
    pub enum DeviceRecordAction { Start = "start", Stop = "stop" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DevicesRecordArgs {
    pub id: String,
    pub action: DeviceRecordAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closing: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DevicesDismissArgs {
    pub id: String,
    pub notice: String,
}
