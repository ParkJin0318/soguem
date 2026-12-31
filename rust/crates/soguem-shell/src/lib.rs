mod capture;
mod commands;
mod core_link;
mod dropped_files;
mod files;
mod launch;
mod main_window;
mod menu;
mod native;
mod notifications;
mod page_assets;
mod page_rules;
mod page_window;
mod quit;
mod recordings;
mod renderer_recovery;
mod self_test;
mod server_connection;
mod shell;
mod single_instance;
mod webview_hooks;
mod webview_preferences;
mod widget_panel;
mod zoom;

use std::env;

use jskit::Result;
use objc2::MainThreadMarker;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSUserDefaults};
use tauri::ipc::CapabilityBuilder;
use tauri::{App, AppHandle, Manager, RunEvent};

pub use capture::CaptureOptions;
pub use core_link::CoreLink;
pub use dropped_files::{DroppedFile, describe_files};
pub use files::{proposed_name, starting_folder};
pub use launch::{ShellLaunch, ShellPlace, UiSource};
pub use page_rules::{Navigation, asset_file, event_script, hash_script, judge_navigation, judge_new_window, page_url, readable_drag_regions};
pub use recordings::{RECORDING_SCHEME, recording_response};
pub use renderer_recovery::{Recovery, RendererRecovery};
pub use server_connection::{EnsureCommand, ServerConnection, ServerConnectionOptions, ServerDownInfo, ServerLaunch, parse_requirement};
pub use single_instance::{Instance, InstanceLock, claim_instance};
pub use zoom::{Zoom, ZoomChange};

use crate::shell::{MAIN_LABEL, Shell, WIDGET_LABEL, main_window, send_to_page};

const TEXT_DEFAULTS: [(&str, bool); 5] = [
    ("WebAutomaticQuoteSubstitutionEnabled", false),
    ("WebAutomaticDashSubstitutionEnabled", false),
    ("WebAutomaticTextReplacementEnabled", false),
    ("WebAutomaticSpellingCorrectionEnabled", false),
    ("WebContinuousSpellCheckingEnabled", true),
];

fn set_text_defaults() {
    let keys = TEXT_DEFAULTS.map(|(key, _)| NSString::from_str(key));
    let values = TEXT_DEFAULTS.map(|(_, on)| NSNumber::numberWithBool(on));
    let keys: Vec<&NSString> = keys.iter().map(|key| &**key).collect();
    let values: Vec<&AnyObject> = values.iter().map(|value| -> &AnyObject { value }).collect();
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&NSDictionary::from_slices(&keys, &values)) };
}

pub fn run() -> Result<()> {
    let launch = ShellPlace::from_environment()?.launch()?;
    let self_test = env::var("SOGUEM_SHELL_SELFTEST").is_ok_and(|value| value == "1");
    let instance = if self_test { None } else { Some(claim_instance(&launch.data_folder, &env::temp_dir())?) };
    if let Some(Instance::Second) = instance {
        return Ok(());
    }
    set_text_defaults();
    let mut context = tauri::generate_context!();
    context.set_assets(Box::new(page_assets::PageFolder::new(launch.ui.folder.clone())));
    let shell = Shell::new(launch, CaptureOptions::from_environment(), self_test);
    let app = tauri::Builder::default()
        .enable_macos_default_menu(false)
        .manage(shell)
        .register_asynchronous_uri_scheme_protocol(RECORDING_SCHEME, recordings::serve_recording)
        .invoke_handler(tauri::generate_handler![
            commands::open_path,
            commands::reveal_path,
            commands::choose_directory,
            commands::choose_file,
            commands::widget_visible,
            commands::core_endpoint,
            commands::notify,
            commands::notify_close,
            commands::open_section,
            commands::dock_badge,
            commands::theme_mode,
            commands::quit_app,
            commands::drag_window,
            commands::title_bar_double_click,
        ])
        .on_menu_event(menu::run_menu_item)
        .setup(move |app| {
            if let Some(Instance::First(lock)) = instance {
                watch_second_instances(app.handle(), lock);
            }
            open_shell(app)?;
            Ok(())
        })
        .build(context)
        .map_err(|error| jskit::err!("{error}"))?;
    app.run(follow_app);
    Ok(())
}

fn watch_second_instances(app: &AppHandle, lock: InstanceLock) {
    let owner = app.clone();
    lock.on_second_instance(move || {
        let shown = owner.clone();
        let started = owner.run_on_main_thread(move || {
            if let Some(window) = main_window(&shown) {
                main_window::bring_forward(&window);
            }
        });
        if let Err(error) = started {
            jskit::console_error!("{error}");
        }
    });
}

fn open_shell(app: &App) -> tauri::Result<()> {
    let handle = app.handle();
    let shell = app.state::<Shell>();
    if let Some(url) = &shell.launch.ui.dev_url {
        let origin = page_url(Some(url), None).map_err(tauri::Error::InvalidUrl)?.origin().ascii_serialization();
        let page = CapabilityBuilder::new("development-page").remote(format!("{origin}/*")).local(false);
        app.add_capability(page.windows([MAIN_LABEL, WIDGET_LABEL]).permission("bridge"))?;
    }
    if let Some(mtm) = MainThreadMarker::new() {
        quit::answer_terminate(handle, mtm);
    }
    quit::quit_on_signals(handle);
    menu::show_menu(handle)?;
    if shell.self_test {
        main_window::create_main_window(handle)?;
        widget_panel::open_widget(handle)?;
        self_test::report_and_quit(handle);
        return Ok(());
    }
    notifications::receive_clicks(handle);
    link_core(handle, &shell);
    main_window::create_main_window(handle)?;
    if shell.capture.is_none() {
        widget_panel::open_widget(handle)?;
    }
    Ok(())
}

fn link_core(app: &AppHandle, shell: &Shell) {
    let (up, down) = (app.clone(), app.clone());
    let core = CoreLink::start(
        shell.launch.server.clone(),
        move |endpoint| {
            send_to_page(&up, MAIN_LABEL, "core-up", &endpoint);
            send_to_page(&up, WIDGET_LABEL, "core-up", &endpoint);
        },
        move |info| send_to_page(&down, MAIN_LABEL, "core-down", &info),
    );
    core.connect();
    let _ = shell.core.set(core);
}

fn follow_app(app: &AppHandle, event: RunEvent) {
    match event {
        RunEvent::ExitRequested { api, .. } if !app.state::<Shell>().quit.finished() => {
            api.prevent_exit();
            quit::request_quit(app, false);
        }
        RunEvent::Reopen { .. } if main_window(app).is_none() => {
            main_window::show_main_window(app);
        }
        _ => {}
    }
}
