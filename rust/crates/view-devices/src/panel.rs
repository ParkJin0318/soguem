use serde::Serialize;
use shared_base::from_iso;
use shared_protocol::devices::screen::ScreenInput;
use shared_protocol::{
    DEVICES_TOPIC, DeviceButton, DevicePlatform, DevicePower, DeviceRecordAction, DeviceRecordingView, DeviceSavedTone, DeviceSavedView, DeviceSessionStatus,
    DeviceSessionValue, DeviceView, DevicesAttachArgs, DevicesDismissArgs, DevicesRecordArgs, DevicesShutdownArgs, DevicesValue, IDArgs, Intent, NoArgs,
    device_open_topic, device_session_topic, intents,
};
use ui_base::prelude::*;
use ui_kit::icons::{Camera, ChevronDown, ChevronLeft, Circle, Lock, Power, RotateCw, Smartphone, Square, Video, Volume1, Volume2, X};
use ui_kit::ui::{
    Banner, BannerContainer, BannerStatus, EmptyState, StatusDot, StatusDotVariant, Text, TextColor, TextType, Timer, TimerFormat, Toolbar, ToolbarSide,
    ToolbarSize,
};
use ui_kit::{Button, ButtonVariant, IconButton, Menu, MenuAlign, MenuItem, MenuTrigger, Size, Spinner};
use ui_session::{PanelBadgeProps, PanelWatchProps, SessionPanelProps, SessionPanelSpec, close_session_panel, use_open_panel};

use crate::screen::DeviceScreen;
use crate::screen_client::ScreenClient;

const PANEL_ID: &str = "devices";
const HEAD_BUTTONS: [DeviceButton; 4] = [DeviceButton::Back, DeviceButton::Home, DeviceButton::AppSwitcher, DeviceButton::Lock];
const QUICK_DEVICES: usize = 4;

fn button_label(button: DeviceButton) -> String {
    match button {
        DeviceButton::Back => t!("Back"),
        DeviceButton::Home => t!("Home"),
        DeviceButton::AppSwitcher => t!("App switcher"),
        DeviceButton::Lock => t!("Lock"),
        DeviceButton::VolumeUp => t!("Volume up"),
        DeviceButton::VolumeDown => t!("Volume down"),
    }
}

fn button_icon(button: DeviceButton) -> Element {
    match button {
        DeviceButton::Back => rsx! { ChevronLeft { size: 16 } },
        DeviceButton::Home => rsx! { Circle { size: 16 } },
        DeviceButton::AppSwitcher => rsx! { Square { size: 16 } },
        DeviceButton::Lock => rsx! { Lock { size: 16 } },
        DeviceButton::VolumeUp => rsx! { Volume2 { size: 16 } },
        DeviceButton::VolumeDown => rsx! { Volume1 { size: 16 } },
    }
}

fn power_section(power: DevicePower) -> String {
    match power {
        DevicePower::Booted | DevicePower::Booting => tc!("devices", "Running"),
        DevicePower::Shutdown => t!("Boot"),
        DevicePower::Blocked => t!("Can't attach"),
    }
}

fn power_dot(power: DevicePower) -> (StatusDotVariant, String) {
    match power {
        DevicePower::Booted => (StatusDotVariant::Success, tc!("devices", "Running")),
        DevicePower::Booting => (StatusDotVariant::Warning, t!("Booting")),
        DevicePower::Shutdown => (StatusDotVariant::Neutral, tc!("devices", "Off")),
        DevicePower::Blocked => (StatusDotVariant::Warning, t!("Can't attach")),
    }
}

#[component]
fn PowerDot(power: DevicePower) -> Element {
    let (variant, label) = power_dot(power);
    rsx! {
        StatusDot { variant, is_pulsing: power == DevicePower::Booting, label }
    }
}

fn session_power(status: DeviceSessionStatus) -> DevicePower {
    match status {
        DeviceSessionStatus::Ready => DevicePower::Booted,
        DeviceSessionStatus::Booting => DevicePower::Booting,
        DeviceSessionStatus::Idle | DeviceSessionStatus::Failed => DevicePower::Shutdown,
    }
}

fn device_label(device: &DeviceView) -> String {
    match &device.detail {
        Some(detail) => format!("{} · {detail}", device.name),
        None => device.name.clone(),
    }
}

fn menu_label(device: &DeviceView) -> String {
    match &device.reason {
        Some(reason) => format!("{} — {reason}", device_label(device)),
        None => device_label(device),
    }
}

fn section_starts(devices: &[DeviceView]) -> Vec<Option<String>> {
    let sections: Vec<String> = devices.iter().map(|device| power_section(device.power)).collect();
    (0..sections.len()).map(|index| Some(&sections[index]).filter(|section| index == 0 || sections[index - 1] != **section).cloned()).collect()
}

fn idle_session() -> DeviceSessionValue {
    DeviceSessionValue {
        status: DeviceSessionStatus::Idle,
        device: None,
        error_title: None,
        error: None,
        buttons: Vec::new(),
        recording: None,
        capturing: None,
        saved: None,
    }
}

#[derive(Clone, Copy)]
struct Asking {
    intents: Intents,
    error: Signal<Option<String>>,
}

impl Asking {
    fn ask(self, name: &'static str, args: impl Serialize) {
        let answer = self.intents.call::<Value>(name, args);
        let mut error = self.error;
        spawn(async move {
            if let Err(failure) = answer.await {
                error.set(Some(error_message(&failure)));
            }
        });
    }

    fn ask_quietly(self, name: &'static str, args: impl Serialize) {
        drop(self.intents.call::<Value>(name, args));
    }
}

#[allow(non_snake_case)]
pub fn DevicePanel(props: SessionPanelProps) -> Element {
    let SessionPanelProps { session_id, active, .. } = props;
    let intents = use_intent();
    let DevicesValue { devices, unavailable } = use_topic::<DevicesValue>(DEVICES_TOPIC)().unwrap_or_default();
    let session = use_topic::<DeviceSessionValue>(device_session_topic(&session_id))().unwrap_or_else(idle_session);
    let mut error = use_signal(|| None::<String>);
    let client_ref = use_hook(|| CopyValue::new(None::<ScreenClient>));
    let asking = Asking { intents, error };

    use_layout(active, move || {
        if active {
            asking.ask_quietly(intents::DevicesRefresh::NAME, NoArgs);
        }
    });

    let attach = use_callback({
        let id = session_id.clone();
        move |device: String| {
            error.set(None);
            asking.ask(intents::DevicesAttach::NAME, DevicesAttachArgs { id: id.clone(), device });
        }
    });
    let attached = session.device.clone();
    let mut items: Vec<MenuItem> = devices
        .iter()
        .zip(section_starts(&devices))
        .map(|(device, section)| {
            let (power, text) = (device.power, menu_label(device));
            let label = rsx! {
                PowerDot { power }
                "{text}"
            };
            let is_attached = attached.as_ref().is_some_and(|attached| attached.id == device.id);
            let id = device.id.clone();
            let item = MenuItem::new(label, move || attach.call(id.clone()))
                .disabled(power == DevicePower::Blocked || (is_attached && session.status != DeviceSessionStatus::Failed));
            match section {
                Some(section) => item.section(section),
                None => item,
            }
        })
        .collect();
    items.extend(unavailable.into_iter().map(|entry| {
        let platform = if entry.platform == DevicePlatform::Ios { "iOS" } else { "Android" };
        MenuItem::new(format!("{platform} — {}", entry.reason), || {}).disabled(true).divider(true)
    }));
    let reload = rsx! {
        RotateCw { size: 16 }
        {t!("Reload list")}
    };
    items.push(MenuItem::new(reload, move || asking.ask(intents::DevicesRefresh::NAME, NoArgs)).divider(true));
    if let Some(device) = &attached {
        let args = IDArgs { id: session_id.clone() };
        items.push(MenuItem::new(t!("Detach from session"), move || asking.ask(intents::DevicesDetach::NAME, args.clone())));
        if device.physical != Some(true) {
            let shut_down = rsx! {
                Power { size: 16 }
                {t!("Shut down device")}
            };
            let args = DevicesShutdownArgs { device: device.id.clone() };
            items.push(MenuItem::new(shut_down, move || asking.ask(intents::DevicesShutdown::NAME, args.clone())).danger(true));
        }
    }
    let status = session.status;
    let picked = attached.as_ref().map_or_else(|| t!("Choose device"), device_label);
    let picker = use_callback(move |MenuTrigger { open, .. }: MenuTrigger| {
        rsx! {
            Button { variant: ButtonVariant::Ghost, size: Size::Sm, class: "dv-picker", title: t!("Choose device"), on_click: move |_| open.call(()),
                PowerDot { power: session_power(status) }
                span { class: "dv-picker-name", "{picked}" }
                ChevronDown { size: 12 }
            }
        }
    });

    let press = move |button: DeviceButton| {
        if let Some(client) = client_ref.peek().as_ref() {
            client.send(&ScreenInput::Button { button });
        }
    };
    let ready = status == DeviceSessionStatus::Ready;
    let shown = if ready { session.buttons.clone() } else { Vec::new() };
    let head = HEAD_BUTTONS.into_iter().filter(|button| shown.contains(button)).map(|button| {
        rsx! {
            IconButton { key: "{button}", label: button_label(button), on_click: move |_| press(button), {button_icon(button)} }
        }
    });
    let more: Vec<MenuItem> = shown
        .iter()
        .filter(|button| !HEAD_BUTTONS.contains(button))
        .map(|&button| {
            let label = rsx! {
                {button_icon(button)}
                {button_label(button)}
            };
            MenuItem::new(label, move || press(button))
        })
        .collect();
    let more_trigger = use_callback(move |MenuTrigger { open, .. }: MenuTrigger| {
        rsx! {
            IconButton { label: t!("More buttons"), on_click: move |_| open.call(()),
                Volume2 { size: 16 }
            }
        }
    });

    let record = |action| DevicesRecordArgs { id: session_id.clone(), action, closing: None };
    let start_recording = {
        let args = record(DeviceRecordAction::Start);
        move |()| {
            error.set(None);
            asking.ask(intents::DevicesRecord::NAME, args.clone());
        }
    };
    let stop_recording = {
        let args = record(DeviceRecordAction::Stop);
        move |()| asking.ask_quietly(intents::DevicesRecord::NAME, args.clone())
    };
    let save_screenshot = {
        let args = IDArgs { id: session_id.clone() };
        move |_| asking.ask_quietly(intents::DevicesScreenshot::NAME, args.clone())
    };
    let close = {
        let id = session_id.clone();
        move |_| close_session_panel(&id, PANEL_ID)
    };
    let saved = session.saved.clone().map(|saved| {
        let args = DevicesDismissArgs { id: session_id.clone(), notice: saved.id.clone() };
        rsx! {
            SavedBanner { saved, on_dismiss: move |()| asking.ask_quietly(intents::DevicesDismiss::NAME, args.clone()) }
        }
    });

    let body = match (status, attached) {
        (DeviceSessionStatus::Ready, Some(attached)) if active => rsx! {
            for device in [attached] {
                DeviceScreen { key: "{device.id}", device, client_ref }
            }
        },
        (DeviceSessionStatus::Booting, attached) => {
            let label = attached.map_or_else(|| t!("Booting the device…"), |device| t!("Booting {name}…", name = device.name));
            rsx! {
                div { class: "dv-center", role: "status",
                    Spinner { size: 18 }
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{label}" }
                }
            }
        }
        (DeviceSessionStatus::Failed, attached) => {
            let title = session.error_title.unwrap_or_else(|| t!("Couldn't boot the device"));
            rsx! {
                div { class: "dv-center",
                    EmptyState {
                        is_compact: true,
                        title: rsx! { "{title}" },
                        description: session.error.map(|error| rsx! { "{error}" }),
                        actions: attached.map(|device| rsx! {
                            Button { size: Size::Sm, on_click: move |_| attach.call(device.id.clone()),
                                RotateCw { size: 14 }
                                {t!("Attach again")}
                            }
                        }),
                    }
                }
            }
        }
        _ => rsx! {
            IdleHint { devices, on_attach: attach }
        },
    };

    rsx! {
        div { class: "dv-panel",
            Toolbar {
                class: "dv-head",
                label: t!("Device screens"),
                size: ToolbarSize::Sm,
                dividers: vec![ToolbarSide::Bottom],
                start_content: rsx! {
                    Menu { items, trigger: picker }
                },
                end_content: rsx! {
                    if ready {
                        IconButton { label: t!("Save screenshot"), pending: session.capturing == Some(true), on_click: save_screenshot,
                            Camera { size: 16 }
                        }
                        RecordControl { recording: session.recording, active, on_start: start_recording, on_stop: stop_recording }
                    }
                    {head}
                    if !more.is_empty() {
                        Menu { align: MenuAlign::Right, items: more, trigger: more_trigger }
                    }
                    IconButton { label: t!("Close"), on_click: close,
                        X { size: 16 }
                    }
                },
            }
            if let Some(message) = error() {
                Banner {
                    class: "dv-banner",
                    container: BannerContainer::Section,
                    status: BannerStatus::Error,
                    role: "alert",
                    title: rsx! { span { class: "selectable", "{message}" } },
                    is_dismissable: true,
                    dismiss_label: t!("Close"),
                    on_dismiss: move |()| error.set(None),
                }
            }
            {saved}
            div { class: "dv-body", {body} }
        }
    }
}

#[component]
fn RecordControl(recording: Option<DeviceRecordingView>, active: bool, on_start: EventHandler<()>, on_stop: EventHandler<()>) -> Element {
    let Some(recording) = recording else {
        return rsx! {
            IconButton { label: t!("Record screen"), on_click: move |_| on_start.call(()),
                Video { size: 16 }
            }
        };
    };
    if recording.saving {
        return rsx! {
            Button { variant: ButtonVariant::Ghost, size: Size::Sm, pending: true, disabled: true, {t!("Saving")} }
        };
    }
    let start_time = from_iso(&recording.started_at);
    let elapsed = start_time.map(|start| clock_text((jskit::time::now_ms() - start) as f64 / 1000.0)).unwrap_or_default();
    let label = if active { tc!("devices", "Stop") } else { format!("{elapsed}{}", tc!("devices", "Stop")) };
    rsx! {
        Button {
            variant: ButtonVariant::Ghost,
            size: Size::Sm,
            class: "dv-recording",
            title: t!("Stop recording and save"),
            aria_label: label,
            on_click: move |_| on_stop.call(()),
            StatusDot { variant: StatusDotVariant::Error, is_pulsing: active, label: tc!("devices", "Recording") }
            if active {
                Timer { format: TimerFormat::Clock, start_time, class: "dv-elapsed" }
            } else {
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, class: "dv-elapsed",
                    time { {elapsed} }
                }
            }
            {tc!("devices", "Stop")}
        }
    }
}

#[component]
fn SavedBanner(saved: DeviceSavedView, on_dismiss: EventHandler<()>) -> Element {
    let status = match saved.tone {
        DeviceSavedTone::Success => BannerStatus::Success,
        DeviceSavedTone::Warning => BannerStatus::Warning,
        DeviceSavedTone::Error => BannerStatus::Error,
    };
    let reveal = |path: String| {
        rsx! {
            Button {
                size: Size::Sm,
                variant: ButtonVariant::Ghost,
                on_click: move |_| {
                    if let Some(shell) = shell::bridge() {
                        let _ = shell.reveal_path(&path);
                    }
                },
                {tc!("devices", "Show in Finder")}
            }
        }
    };
    rsx! {
        Banner {
            class: "dv-banner",
            container: BannerContainer::Section,
            status,
            title: rsx! { "{saved.title}" },
            description: saved.detail.map(|detail| rsx! { span { class: "selectable", "{detail}" } }),
            end_content: saved.path.map(reveal),
            is_dismissable: true,
            dismiss_label: t!("Close"),
            on_dismiss,
        }
    }
}

#[component]
fn IdleHint(devices: Vec<DeviceView>, on_attach: EventHandler<String>) -> Element {
    let booted: Vec<DeviceView> = devices.into_iter().filter(|device| device.power == DevicePower::Booted).take(QUICK_DEVICES).collect();
    let quick = (!booted.is_empty()).then(|| {
        rsx! {
            div { class: "dv-quick",
                for device in booted {
                    Button {
                        key: "{device.id}",
                        size: Size::Sm,
                        on_click: {
                            let id = device.id.clone();
                            move |_| on_attach.call(id.clone())
                        },
                        PowerDot { power: DevicePower::Booted }
                        {device_label(&device)}
                    }
                }
            }
        }
    });
    rsx! {
        div { class: "dv-center",
            EmptyState {
                is_compact: true,
                title: rsx! { {t!("No device attached")} },
                description: rsx! { {t!("Choose an emulator, simulator or connected Android device above, or ask the session to open one.")} },
                actions: quick,
            }
        }
    }
}

#[allow(non_snake_case)]
pub fn DeviceBadge(props: PanelBadgeProps) -> Element {
    let session = use_topic::<DeviceSessionValue>(device_session_topic(&props.session_id));
    let status = session.read().as_ref().map(|session| session.status).filter(|status| *status != DeviceSessionStatus::Idle);
    rsx! {
        if let Some(status) = status {
            PowerDot { power: session_power(status) }
        }
    }
}

#[allow(non_snake_case)]
pub fn DeviceWatch(props: PanelWatchProps) -> Element {
    let PanelWatchProps { session_id, open } = props;
    let intents = use_intent();
    use_core_event::<Value>(device_open_topic(&session_id), move |_| open.call(()));
    let recording = use_topic::<DeviceSessionValue>(device_session_topic(&session_id))().and_then(|session| session.recording);
    let open_id = use_open_panel(&session_id);
    let mut previous = use_hook(|| CopyValue::new(open_id.clone()));
    use_layout((open_id.clone(), session_id.clone(), recording.clone()), move || {
        let was = previous.replace(open_id.clone());
        let left = was.as_deref() == Some(PANEL_ID) && open_id.as_deref() != Some(PANEL_ID);
        if left && recording.is_some_and(|recording| !recording.saving) {
            drop(
                intents
                    .call::<Value>(intents::DevicesRecord::NAME, DevicesRecordArgs { id: session_id, action: DeviceRecordAction::Stop, closing: Some(true) }),
            );
        }
    });
    VNode::empty()
}

pub fn device_panels() -> Vec<SessionPanelSpec> {
    vec![SessionPanelSpec {
        badge: Some(DeviceBadge),
        watch: Some(DeviceWatch),
        ..SessionPanelSpec::new(PANEL_ID, t!("Device screens"), Smartphone, DevicePanel)
    }]
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde::Deserialize;
    use shared_base::locales::{UI_CATALOGS, load_catalogs};
    use shared_base::{Locale, scoped_locale};
    use shared_protocol::devices::screen::ScreenModifier;

    use super::*;
    use crate::screen::screen_modifiers;

    type Golden = HashMap<Locale, Cases>;

    #[derive(Deserialize)]
    struct Cases {
        devices: Vec<Named>,
        powers: Vec<Dot>,
        statuses: Vec<Status>,
        modifiers: Vec<Vec<ScreenModifier>>,
    }

    #[derive(Deserialize)]
    struct Named {
        device: DeviceView,
        label: String,
        menu: String,
    }

    #[derive(Deserialize)]
    struct Dot {
        power: DevicePower,
        variant: String,
        label: String,
        section: String,
    }

    #[derive(Deserialize)]
    struct Status {
        status: DeviceSessionStatus,
        power: DevicePower,
    }

    fn device(power: DevicePower) -> DeviceView {
        DeviceView { id: "adb:R5".to_owned(), platform: DevicePlatform::Android, name: "Pixel 7".to_owned(), detail: None, power, reason: None, physical: None }
    }

    #[test]
    fn 기기의_이름과_상태는_원본과_같다() {
        load_catalogs(&[Locale::Ko], UI_CATALOGS).unwrap();
        let path = format!("{}/tests/golden/panel.json", env!("CARGO_MANIFEST_DIR"));
        let golden: Golden = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for (locale, cases) in golden {
            let _scope = scoped_locale(locale);
            for case in cases.devices {
                assert_eq!((device_label(&case.device), menu_label(&case.device)), (case.label, case.menu), "{:?}", case.device);
            }
            for case in cases.powers {
                let (variant, label) = power_dot(case.power);
                assert_eq!([variant.as_str(), &label, &power_section(case.power)], [&case.variant, &case.label, &case.section]);
            }
            for case in cases.statuses {
                assert_eq!(session_power(case.status), case.power, "{:?}", case.status);
            }
            for (bits, expected) in cases.modifiers.into_iter().enumerate() {
                let held = |bit: usize| bits & bit != 0;
                assert_eq!(screen_modifiers(held(1), held(2), held(4), held(8)), expected);
            }
        }
    }

    #[test]
    fn 묶음이_바뀌는_기기에만_묶음_이름이_붙는다() {
        let powers = [DevicePower::Booted, DevicePower::Booting, DevicePower::Shutdown, DevicePower::Shutdown, DevicePower::Blocked];
        let starts = section_starts(&powers.map(device));
        assert_eq!(starts, [Some("Running"), None, Some("Boot"), None, Some("Can't attach")].map(|section| section.map(str::to_owned)));
        assert!(section_starts(&[]).is_empty());
    }
}
