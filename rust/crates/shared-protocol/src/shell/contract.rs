use serde::{Deserialize, Serialize};

use crate::protocol::server::folder_key;
use crate::wire::names;

names! {
    pub const SHELL_CHANNELS: ShellChannels {
        open_path: "open-path",
        reveal_path: "reveal-path",
        choose_directory: "choose-directory",
        choose_file: "choose-file",
        widget_visible: "widget-visible",
        window_front: "window-front",
    }
}

pub const SHELL_DATA_FOLDER: &str = "soguem-shell";

pub fn shell_data_folder(home: &str, live_home: &str) -> String {
    if home == live_home { SHELL_DATA_FOLDER.to_owned() } else { format!("{SHELL_DATA_FOLDER}.{}", folder_key(home)) }
}

pub const WIDGET_ROUTE: &str = "widget";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetMetrics {
    pub width: i64,
    pub height: i64,
    pub inset: i64,
    pub edge: i64,
}

pub const WIDGET_METRICS: WidgetMetrics = WidgetMetrics { width: 380, height: 130, inset: 20, edge: 24 };

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonEndpoint {
    pub port: u16,
    pub token: String,
}
