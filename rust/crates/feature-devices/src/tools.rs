use std::rc::Rc;

use agent_drivers::{AppTool, AppToolServer, ToolContent, ToolExtras, ToolResult, create_tool_server, tool, tool_error, tool_text, tool_with};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jskit::{Result, Value, num};
use serde::Deserialize;
use shared_base::error_message;
use shared_protocol::protocol::devices::{DEVICE_BUTTONS, DeviceButton, DeviceRecordAction};
use zodlite::{boolean, enumeration, number, shape, string};

use crate::backend::{Point, held};
use crate::device_center::DeviceCenter;

pub const DEVICE_MCP_SERVER: &str = "device";

const PREFIX: &str = "mcp__device__";
const READ_TOOLS: &[&str] = &["device_list", "device_detach", "device_screenshot", "device_inspect"];
const DRIVE_TOOLS: &[&str] = &["device_tap", "device_swipe", "device_type", "device_button", "device_open_url", "device_launch"];

const COORDINATES: &str = "Coordinates are pixels of the image device_screenshot returns for this device.";

const LIST: &str = "List the Android emulators, iOS simulators and Android devices connected over USB or Wi-Fi adb, whether each is usable, and which one is attached to this session.";
const ATTACH: &str = "Attach an emulator, simulator or connected Android device to this session and show it live in the panel next to the conversation, booting an emulator or simulator first if needed (this can take a minute). Call it before building or running a mobile app so the user can watch. Name a device from device_list (its name or id), or pass \"ios\" or \"android\"; leave it out to use the one booted device.";
const RECORD: &str = "Record the attached device's screen, for example to share a flow with others. start begins; stop saves an MP4 to ~/Downloads and returns its path. The panel shows the recording.";
const LAUNCH: &str = "Launch an installed app on the attached device: its bundle id on iOS, its package name (or package/activity) on Android.";

pub fn device_auto_allowed(session_id: &str, center: &DeviceCenter, name: &str, input: &Value) -> bool {
    let Some(name) = name.strip_prefix(PREFIX) else { return false };
    if name == "device_screenshot" && input.get("save") == Some(&Value::Bool(true)) {
        return false;
    }
    if READ_TOOLS.contains(&name) {
        return true;
    }
    DRIVE_TOOLS.contains(&name) && center.session(session_id).device.is_none_or(|device| device.physical != Some(true))
}

#[derive(Deserialize)]
struct NoArgs {}

#[derive(Deserialize)]
struct AttachArgs {
    device: Option<String>,
}

#[derive(Deserialize)]
struct ScreenshotArgs {
    save: Option<bool>,
}

#[derive(Deserialize)]
struct RecordArgs {
    action: DeviceRecordAction,
}

#[derive(Deserialize)]
struct TapArgs {
    x: f64,
    y: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwipeArgs {
    from_x: f64,
    from_y: f64,
    to_x: f64,
    to_y: f64,
    duration_ms: Option<f64>,
}

#[derive(Deserialize)]
struct TypeArgs {
    text: String,
}

#[derive(Deserialize)]
struct ButtonArgs {
    button: DeviceButton,
}

#[derive(Deserialize)]
struct UrlArgs {
    url: String,
}

#[derive(Deserialize)]
struct LaunchArgs {
    app: String,
}

fn detail(value: Option<&String>, around: impl FnOnce(&str) -> String) -> String {
    value.map(|value| around(value)).unwrap_or_default()
}

fn at(x: f64, y: f64) -> String {
    format!("({}, {})", num::to_string(x), num::to_string(y))
}

struct Bench {
    session_id: String,
    center: Rc<DeviceCenter>,
}

impl Bench {
    async fn list(&self) -> Result<ToolResult> {
        let value = self.center.refresh().await;
        let attached = self.center.session(&self.session_id).device.map(|device| device.id);
        let devices = value.devices.iter().map(|device| {
            format!(
                "- {}{} [{}] {}{}{}",
                device.name,
                detail(device.detail.as_ref(), |detail| format!(" ({detail})")),
                device.id,
                device.power.as_str(),
                detail(device.reason.as_ref(), |reason| format!(" ({reason})")),
                if attached.as_ref() == Some(&device.id) { " — attached" } else { "" },
            )
        });
        let unavailable = value.unavailable.iter().map(|entry| format!("{} is unavailable: {}", entry.platform.as_str(), entry.reason));
        let lines: Vec<String> = devices.chain(unavailable).collect();
        Ok(tool_text(if lines.is_empty() { "No devices.".to_owned() } else { lines.join("\n") }))
    }

    async fn attach(&self, args: AttachArgs) -> Result<ToolResult> {
        let device = self.center.attach(&self.session_id, args.device.as_deref()).await?.device;
        let target = self.center.target(&self.session_id)?;
        let shot = target.backend.screenshot(&target.id).await.ok();
        let name = device.as_ref().map_or("the device", |device| &device.name);
        let named = detail(device.as_ref().and_then(|device| device.detail.as_ref()), |detail| format!(" ({detail})"));
        let sized = shot.map(|shot| format!(" device_screenshot images are {}×{}; {COORDINATES}", shot.width, shot.height)).unwrap_or_default();
        Ok(tool_text(format!("Attached {name}{named}. It is showing in the panel.{sized}")))
    }

    async fn detach(&self) -> Result<ToolResult> {
        self.center.detach(&self.session_id);
        Ok(tool_text("Detached."))
    }

    async fn screenshot(&self, args: ScreenshotArgs) -> Result<ToolResult> {
        let target = self.center.target(&self.session_id)?;
        let saved = if args.save == Some(true) { Some(self.center.save_screenshot(&self.session_id).await?) } else { None };
        let shot = target.backend.screenshot(&target.id).await?;
        let place = detail(saved.as_ref(), |path| format!(". Saved to {path}"));
        Ok(ToolResult {
            content: vec![
                ToolContent::Image { data: STANDARD.encode(&shot.png), mime_type: "image/png".to_owned() },
                ToolContent::Text { text: format!("{}: {}×{}{place}", target.device.name, shot.width, shot.height) },
            ],
            is_error: Some(false),
        })
    }

    async fn record(&self, args: RecordArgs) -> Result<ToolResult> {
        if args.action == DeviceRecordAction::Start {
            self.center.start_recording(&self.session_id).await?;
            return Ok(tool_text("Recording. Call device_record with action stop to save it."));
        }
        let Some(outcome) = self.center.stop_recording(&self.session_id, false).await? else {
            let Some(last) = self.center.last_recording(&self.session_id) else { return Ok(tool_text("No recording is running.")) };
            let reason = detail(last.detail.as_ref(), |detail| format!(" — {detail}"));
            let path = detail(last.path.as_ref(), |path| format!(" ({path})"));
            return Ok(tool_text(format!("No recording is running. The last one ended: {}{reason}{path}", last.title)));
        };
        let note = detail(outcome.note.as_ref(), |note| format!(" {note}"));
        Ok(tool_text(format!("Saved the recording to {}.{note}", outcome.files.join(", "))))
    }

    async fn inspect(&self) -> Result<ToolResult> {
        let target = self.center.target(&self.session_id)?;
        Ok(tool_text(target.backend.inspect(&target.id).await?))
    }

    async fn tap(&self, args: TapArgs) -> Result<ToolResult> {
        let target = self.center.target(&self.session_id)?;
        target.backend.tap(&target.id, args.x, args.y).await?;
        Ok(tool_text(format!("Tapped {}.", at(args.x, args.y))))
    }

    async fn swipe(&self, args: SwipeArgs) -> Result<ToolResult> {
        let target = self.center.target(&self.session_id)?;
        let (from, to) = (Point { x: args.from_x, y: args.from_y }, Point { x: args.to_x, y: args.to_y });
        target.backend.swipe(&target.id, from, to, args.duration_ms.unwrap_or(300.0)).await?;
        Ok(tool_text(format!("Swiped {} → {}.", at(from.x, from.y), at(to.x, to.y))))
    }

    async fn type_text(&self, args: TypeArgs) -> Result<ToolResult> {
        let target = self.center.target(&self.session_id)?;
        target.backend.type_text(&target.id, &args.text).await?;
        Ok(tool_text("Typed."))
    }

    async fn button(&self, args: ButtonArgs) -> Result<ToolResult> {
        let target = self.center.target(&self.session_id)?;
        target.backend.press(&target.id, args.button).await?;
        Ok(tool_text(format!("Pressed {}.", args.button.as_str())))
    }

    async fn open_url(&self, args: UrlArgs) -> Result<ToolResult> {
        let target = self.center.target(&self.session_id)?;
        target.backend.open_url(&target.id, &args.url).await?;
        Ok(tool_text(format!("Opened {}.", args.url)))
    }

    async fn launch(&self, args: LaunchArgs) -> Result<ToolResult> {
        let target = self.center.target(&self.session_id)?;
        target.backend.launch(&target.id, &args.app).await?;
        Ok(tool_text(format!("Launched {}.", args.app)))
    }
}

async fn guarded(run: impl Future<Output = Result<ToolResult>> + 'static) -> Result<ToolResult> {
    Ok(held(run).await.unwrap_or_else(|error| tool_error(error_message(&error))))
}

macro_rules! guarded_by {
    ($bench:ident, |$own:ident| $run:expr) => {{
        let bench = $bench.clone();
        move |_: NoArgs| {
            let $own = bench.clone();
            guarded(async move { $run.await })
        }
    }};
    ($bench:ident, |$own:ident, $args:ident: $kind:ty| $run:expr) => {{
        let bench = $bench.clone();
        move |$args: $kind| {
            let $own = bench.clone();
            guarded(async move { $run.await })
        }
    }};
}

pub fn device_mcp_server(session_id: &str, center: &Rc<DeviceCenter>) -> AppToolServer {
    let bench = Rc::new(Bench { session_id: session_id.to_owned(), center: center.clone() });
    let tools: Vec<AppTool> = vec![
        tool("device_list", LIST, shape! {}, guarded_by!(bench, |own| own.list())),
        tool_with(
            "device_attach",
            ATTACH,
            shape! { "device": string().optional().describe("Device name or id from device_list, or \"ios\" / \"android\"") },
            ToolExtras { always_load: true, ..ToolExtras::default() },
            guarded_by!(bench, |own, args: AttachArgs| own.attach(args)),
        ),
        tool(
            "device_detach",
            "Detach the device from this session and close its panel. The device keeps running.",
            shape! {},
            guarded_by!(bench, |own| own.detach()),
        ),
        tool(
            "device_screenshot",
            format!("Take a screenshot of the attached device as the user sees it. {COORDINATES}"),
            shape! { "save": boolean().optional().describe("Also save a full-resolution PNG to ~/Downloads and return its path") },
            guarded_by!(bench, |own, args: ScreenshotArgs| own.screenshot(args)),
        ),
        tool("device_record", RECORD, shape! { "action": enumeration(DeviceRecordAction::ALL) }, guarded_by!(bench, |own, args: RecordArgs| own.record(args))),
        tool(
            "device_inspect",
            format!(
                "List the on-screen elements of the attached device (accessibility tree on iOS, UI hierarchy on Android) with their text and center coordinates. {COORDINATES}"
            ),
            shape! {},
            guarded_by!(bench, |own| own.inspect()),
        ),
        tool(
            "device_tap",
            format!("Tap a point on the attached device. {COORDINATES}"),
            shape! { "x": number(), "y": number() },
            guarded_by!(bench, |own, args: TapArgs| own.tap(args)),
        ),
        tool(
            "device_swipe",
            format!("Drag one finger from a point to another on the attached device — scroll, swipe between pages, pull to refresh. {COORDINATES}"),
            shape! {
                "fromX": number(),
                "fromY": number(),
                "toX": number(),
                "toY": number(),
                "durationMs": number().int().min(50).max(5000).optional().describe("Default 300"),
            },
            guarded_by!(bench, |own, args: SwipeArgs| own.swipe(args)),
        ),
        tool(
            "device_type",
            "Type text into the focused field of the attached device. Tap the field first.",
            shape! { "text": string().min(1).max(5000) },
            guarded_by!(bench, |own, args: TypeArgs| own.type_text(args)),
        ),
        tool(
            "device_button",
            "Press a hardware button on the attached device. back is Android only.",
            shape! { "button": enumeration(DEVICE_BUTTONS) },
            guarded_by!(bench, |own, args: ButtonArgs| own.button(args)),
        ),
        tool(
            "device_open_url",
            "Open a URL or deep link on the attached device.",
            shape! { "url": string().min(1) },
            guarded_by!(bench, |own, args: UrlArgs| own.open_url(args)),
        ),
        tool("device_launch", LAUNCH, shape! { "app": string().min(1) }, guarded_by!(bench, |own, args: LaunchArgs| own.launch(args))),
    ];
    create_tool_server(DEVICE_MCP_SERVER, tools)
}
