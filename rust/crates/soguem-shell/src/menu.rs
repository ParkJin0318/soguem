use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSEventModifierFlags, NSMenu, NSMenuItem};
use objc2_foundation::{NSString, ns_string};
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, Wry};

use crate::native::application;
use crate::shell::{Shell, WINDOW_TITLE, main_window};
use crate::webview_hooks::reload_from_origin;
use crate::zoom::ZoomChange;

const RELOAD: &str = "reload";
const FORCE_RELOAD: &str = "force-reload";
const DEVELOPER_TOOLS: &str = "developer-tools";
const ACTUAL_SIZE: &str = "actual-size";
const ZOOM_IN: &str = "zoom-in";
const ZOOM_OUT: &str = "zoom-out";

fn item(app: &AppHandle, id: &str, text: &str, keys: &str) -> tauri::Result<MenuItem<Wry>> {
    MenuItem::with_id(app, id, text, true, Some(keys))
}

pub fn show_menu(app: &AppHandle) -> tauri::Result<()> {
    app.set_menu(build_menu(app)?)?;
    let Some(mtm) = MainThreadMarker::new() else { return Ok(()) };
    if let Some(item) = submenu(mtm, "View").and_then(|view| view.itemWithTitle(ns_string!("Zoom In"))) {
        item.setKeyEquivalent(ns_string!("+"));
        item.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
    }
    if let Some(edit) = submenu(mtm, "Edit") {
        add_substitutions(mtm, &edit);
    }
    Ok(())
}

fn submenu(mtm: MainThreadMarker, title: &str) -> Option<Retained<NSMenu>> {
    application(mtm).mainMenu()?.itemWithTitle(&NSString::from_str(title))?.submenu()
}

fn add_substitutions(mtm: MainThreadMarker, edit: &NSMenu) {
    let title = ns_string!("Substitutions");
    let substitutions = NSMenu::initWithTitle(NSMenu::alloc(mtm), title);
    let add = |title: &str, action: Sel| {
        unsafe { substitutions.addItemWithTitle_action_keyEquivalent(&NSString::from_str(title), Some(action), ns_string!("")) };
    };
    add("Show Substitutions", sel!(orderFrontSubstitutionsPanel:));
    substitutions.addItem(&NSMenuItem::separatorItem(mtm));
    add("Smart Quotes", sel!(toggleAutomaticQuoteSubstitution:));
    add("Smart Dashes", sel!(toggleAutomaticDashSubstitution:));
    add("Text Replacement", sel!(toggleAutomaticTextReplacement:));
    let place = edit.indexOfItemWithTitle(ns_string!("Speech"));
    if place >= 0 {
        unsafe { edit.insertItemWithTitle_action_keyEquivalent_atIndex(title, None, ns_string!(""), place) }.setSubmenu(Some(&substitutions));
    }
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let separator = || PredefinedMenuItem::separator(app);
    let named = |action: &str| format!("{action} {WINDOW_TITLE}");
    let application = Submenu::with_items(
        app,
        WINDOW_TITLE,
        true,
        &[
            &PredefinedMenuItem::about(app, Some(&named("About")), None)?,
            &separator()?,
            &PredefinedMenuItem::services(app, None)?,
            &separator()?,
            &PredefinedMenuItem::hide(app, Some(&named("Hide")))?,
            &PredefinedMenuItem::hide_others(app, None)?,
            &PredefinedMenuItem::show_all(app, None)?,
            &separator()?,
            &PredefinedMenuItem::quit(app, Some(&named("Quit")))?,
        ],
    )?;
    let file = Submenu::with_items(app, "File", true, &[&PredefinedMenuItem::close_window(app, None)?])?;
    let speech = Submenu::with_items(app, "Speech", true, &[&PredefinedMenuItem::start_speaking(app, None)?, &PredefinedMenuItem::stop_speaking(app, None)?])?;
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &separator()?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::paste_and_match_style(app, None)?,
            &PredefinedMenuItem::delete(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
            &separator()?,
            &speech,
        ],
    )?;
    let view = Submenu::with_items(
        app,
        "View",
        true,
        &[
            &item(app, RELOAD, "Reload", "Cmd+R")?,
            &item(app, FORCE_RELOAD, "Force Reload", "Shift+Cmd+R")?,
            &item(app, DEVELOPER_TOOLS, "Toggle Developer Tools", "Alt+Cmd+I")?,
            &separator()?,
            &item(app, ACTUAL_SIZE, "Actual Size", "Cmd+0")?,
            &MenuItem::with_id(app, ZOOM_IN, "Zoom In", true, None::<&str>)?,
            &item(app, ZOOM_OUT, "Zoom Out", "Cmd+-")?,
            &separator()?,
            &PredefinedMenuItem::fullscreen(app, Some("Toggle Full Screen"))?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::maximize(app, Some("Zoom"))?,
            &separator()?,
            &PredefinedMenuItem::bring_all_to_front(app, None)?,
        ],
    )?;
    let help = Submenu::new(app, "Help", true)?;
    let menu = Menu::with_items(app, &[&application, &file, &edit, &view, &window, &help])?;
    window.set_as_windows_menu_for_nsapp()?;
    help.set_as_help_menu_for_nsapp()?;
    Ok(menu)
}

pub fn run_menu_item(app: &AppHandle, event: MenuEvent) {
    let Some(window) = main_window(app) else { return };
    let outcome = match event.id().as_ref() {
        RELOAD => window.reload(),
        FORCE_RELOAD => reload_from_origin(&window),
        DEVELOPER_TOOLS => {
            if window.is_devtools_open() {
                window.close_devtools();
            } else {
                window.open_devtools();
            }
            Ok(())
        }
        ACTUAL_SIZE => change_zoom(app, ZoomChange::Reset),
        ZOOM_IN => change_zoom(app, ZoomChange::In),
        ZOOM_OUT => change_zoom(app, ZoomChange::Out),
        _ => Ok(()),
    };
    if let Err(error) = outcome {
        jskit::console_error!("{error}");
    }
}

fn change_zoom(app: &AppHandle, change: ZoomChange) -> tauri::Result<()> {
    let Some(window) = main_window(app) else { return Ok(()) };
    window.set_zoom(app.state::<Shell>().zoom.change(change)?)
}
