use sha2::{Digest, Sha256};
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

use crate::files::{open_external, save_destination};
use crate::page_rules::{Navigation, judge_new_window, page_url};
use crate::shell::Shell;
use crate::webview_hooks::hook_webview;

const BRIDGE: &str = include_str!("bridge.js");

pub struct PageWindow<'a> {
    pub label: &'static str,
    pub crash_label: &'static str,
    pub route: Option<&'a str>,
}

pub fn build_page_window(
    app: &AppHandle,
    page: PageWindow<'_>,
    shape: impl FnOnce(WebviewWindowBuilder<'_, Wry, AppHandle>) -> WebviewWindowBuilder<'_, Wry, AppHandle>,
    loaded: impl Fn(&WebviewWindow) + Send + Sync + 'static,
) -> tauri::Result<WebviewWindow> {
    let shell = app.state::<Shell>();
    let dev_url = shell.launch.ui.dev_url.as_deref();
    let url = page_url(dev_url, page.route).map_err(tauri::Error::InvalidUrl)?;
    let source = if dev_url.is_some() { WebviewUrl::External(url.clone()) } else { WebviewUrl::CustomProtocol(url.clone()) };
    let builder = WebviewWindowBuilder::new(app, page.label, source)
        .initialization_script(BRIDGE)
        .disable_drag_drop_handler()
        .allow_link_preview(false)
        .devtools(true)
        .visible(false)
        .on_new_window(|url, _| {
            if judge_new_window(&url) == Navigation::OpenExternally {
                open_external(url.as_str());
            }
            NewWindowResponse::Deny
        })
        .on_download(|_, event| match event {
            DownloadEvent::Requested { destination, .. } => match save_destination(destination) {
                Some(chosen) => {
                    *destination = chosen;
                    true
                }
                None => false,
            },
            _ => true,
        })
        .on_page_load(move |window, payload| {
            if payload.event() == PageLoadEvent::Finished {
                loaded(&window);
            }
        });
    let builder = if shell.self_test { builder.incognito(true) } else { builder.profile_identifier(profile_identifier(&shell)) };
    let window = shape(builder).build()?;
    hook_webview(&window, page.crash_label, url)?;
    Ok(window)
}

fn profile_identifier(shell: &Shell) -> [u8; 16] {
    let name = shell.launch.data_folder.file_name().unwrap_or_default();
    let mut identifier = [0; 16];
    identifier.copy_from_slice(&Sha256::digest(name.as_encoded_bytes())[..16]);
    identifier
}
