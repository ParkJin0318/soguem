use shared_protocol::{control_socket_path, service_label};
use soguem_tools::APP_ENDPOINT_FILE;

use crate::sys::{env, homedir, join, tmpdir};

fn app_support() -> String {
    join(&[&homedir(), "Library", "Application Support"])
}

pub fn legacy_support_directory() -> String {
    join(&[&app_support(), "soguem"])
}

pub fn live_support_directory() -> String {
    legacy_support_directory()
}

pub fn support_directory() -> String {
    env("SOGUEM_HOME").filter(|home| !home.is_empty()).unwrap_or_else(|| join(&[&app_support(), "soguem-dev"]))
}

pub fn meeting_support_directory() -> String {
    if env("SOGUEM_HOME").is_some_and(|home| !home.is_empty()) { support_directory() } else { legacy_support_directory() }
}

pub fn updates_directory() -> String {
    join(&[&support_directory(), "updates"])
}

pub fn lock_path() -> String {
    join(&[&support_directory(), "daemon.lock"])
}

pub fn cli_endpoint_path() -> String {
    join(&[&support_directory(), APP_ENDPOINT_FILE])
}

fn home_or_default(home: Option<&str>) -> String {
    home.map_or_else(support_directory, str::to_owned)
}

pub fn control_socket(home: Option<&str>) -> String {
    control_socket_path(&home_or_default(home), &tmpdir())
}

pub fn server_label(home: Option<&str>) -> String {
    service_label(&home_or_default(home), &live_support_directory())
}

pub fn server_runtime_directory(home: Option<&str>) -> String {
    join(&[&home_or_default(home), "server"])
}

pub fn server_cli_path(home: Option<&str>) -> String {
    join(&[&server_runtime_directory(home), "bin", "soguem"])
}

pub fn server_log_path(home: Option<&str>) -> String {
    join(&[&home_or_default(home), "logs", "server.log"])
}
