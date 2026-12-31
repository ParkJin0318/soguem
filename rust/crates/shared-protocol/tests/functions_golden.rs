mod support;

use jskit::Error;
use jskit::json::stringify;
use jskit::regex::RegexExt;
use serde_json::{Value, json};
use shared_protocol::events::{BrowserOpen, DesktopOpen, DevicesOpen, SessionComposer, SessionItems};
use shared_protocol::topics::{BrowserSession, DesktopSession, DevicesSession, Session, SessionChanges};
use shared_protocol::{
    ApiError, ApiErrorArgs, AppUnavailableError, AuthError, CliFailure, ControlRequest, DecodedScreenFrame, DryRunAbort, KeyedEvent, KeyedTopic,
    REMOTE_PAIR_CODE, UsageError, avc_codec, browser_address, browser_frame, browser_open_topic, browser_session_topic, browser_viewport_label,
    claude_model_display_name, cli_error, cli_failure, control_socket_path, decode_browser_frame, decode_screen_frame, desktop_open_topic,
    desktop_session_topic, device_open_topic, device_session_topic, folder_key, host_of, is_loopback_host, is_trusted_url, parse_browser_input,
    parse_build_stamp, parse_client_message, parse_control_line, parse_screen_input, redact_url, remote_allows_intent, remote_allows_topic, rgb_frame,
    rgb_to_rgba, screen_frame, server_app_executable, service_label, session_changes_topic, session_composer_topic, session_items_topic,
    session_notification_group, session_topic, shell_data_folder, usage_range_label, wt_error_of,
};
use support::{bytes, compare, encoded, golden, read, text, wire};

fn check(name: &str, call: impl Fn(&[Value]) -> Value) {
    compare(&golden("functions"), name, call);
}

fn raw(value: &Value) -> String {
    value.as_str().map_or_else(|| stringify(value), str::to_owned)
}

fn whole(value: &Value) -> i64 {
    value.as_i64().unwrap()
}

#[test]
fn 화면_입력을_같은_틀로_읽는다() {
    check("parseScreenInput", |args| wire(&parse_screen_input(&raw(&args[0]))));
    check("parseBrowserInput", |args| wire(&parse_browser_input(&raw(&args[0]))));
}

#[test]
fn 화면_조각을_같은_바이트로_싸고_푼다() {
    check("screenFrame", |args| encoded(screen_frame(whole(&args[0]) as u8, &bytes(&args[1]))).into());
    check("rgbFrame", |args| encoded(rgb_frame(whole(&args[0]), whole(&args[1]), &bytes(&args[2]))).into());
    check("browserFrame", |args| encoded(browser_frame(whole(&args[0]), whole(&args[1]), &bytes(&args[2]))).into());
    check("avcCodec", |args| wire(&avc_codec(&bytes(&args[0]))));
    check("rgbToRgba", |args| encoded(rgb_to_rgba(&bytes(&args[0]), Some(vec![9; whole(&args[1]) as usize]))).into());
    check("decodeScreenFrame", |args| {
        let frame = bytes(&args[0]);
        let data = |kind: &str, data: &[u8]| json!({ "kind": kind, "data": encoded(data) });
        match decode_screen_frame(&frame) {
            None => Value::Null,
            Some(DecodedScreenFrame::Config { description, codec }) => json!({ "kind": "config", "description": encoded(description), "codec": codec }),
            Some(DecodedScreenFrame::Key { data: body }) => data("key", body),
            Some(DecodedScreenFrame::Delta { data: body }) => data("delta", body),
            Some(DecodedScreenFrame::Jpeg { data: body }) => data("jpeg", body),
            Some(DecodedScreenFrame::Png { data: body }) => data("png", body),
            Some(DecodedScreenFrame::Rgb { width, height, pixels }) => json!({ "kind": "rgb", "width": width, "height": height, "pixels": encoded(pixels) }),
        }
    });
    check("decodeBrowserFrame", |args| {
        let frame = bytes(&args[0]);
        decode_browser_frame(&frame).map_or(Value::Null, |frame| json!({ "width": frame.width, "height": frame.height, "jpeg": encoded(frame.jpeg) }))
    });
}

#[test]
fn 주소를_같은_꼴로_읽고_같은_자리를_믿는다() {
    check("browserAddress", |args| wire(&browser_address(text(&args[0]))));
    check("isLoopbackHost", |args| is_loopback_host(text(&args[0])).into());
    check("isTrustedURL", |args| is_trusted_url(text(&args[0]), &read::<Vec<String>>(&args[1])).into());
    check("hostOf", |args| wire(&host_of(text(&args[0]))));
    check("browserViewportLabel", |args| browser_viewport_label(read(&args[0])).into());
}

#[test]
fn 서버의_이름과_자리가_같다() {
    check("serverAppExecutable", |args| server_app_executable(text(&args[0])).into());
    check("parseBuildStamp", |args| wire(&parse_build_stamp(text(&args[0]))));
    check("folderKey", |args| folder_key(text(&args[0])).into());
    check("serviceLabel", |args| service_label(text(&args[0]), text(&args[1])).into());
    check("controlSocketPath", |args| control_socket_path(text(&args[0]), text(&args[1])).into());
    check("shellDataFolder", |args| shell_data_folder(text(&args[0]), text(&args[1])).into());
}

#[test]
fn 줄과_메시지를_같은_꼴로_읽는다() {
    check("parseControlLine", |args| wire(&parse_control_line::<ControlRequest>(&raw(&args[0]))));
    check("parseClientMessage", |args| wire(&parse_client_message(&raw(&args[0]))));
}

fn name_of(error: &Error) -> &'static str {
    match error {
        error if error.is::<DryRunAbort>() => "DryRunAbort",
        error if error.is::<UsageError>() => "UsageError",
        error if error.is::<AuthError>() => "AuthError",
        error if error.is::<AppUnavailableError>() => "AppUnavailableError",
        error => wt_error_of(error).map_or("Error", |_| "WtError"),
    }
}

#[test]
fn 명령줄_오류의_글과_도움말과_종료_코드가_같다() {
    check("redactUrl", |args| redact_url(text(&args[0])).into());
    check("apiError", |args| {
        let error =
            ApiError::new(ApiErrorArgs { service: read(&args[0]), status: read(&args[1]), url: read(&args[2]), body: read(&args[3]), hint: read(&args[4]) });
        wire(&cli_failure(&error.into()))
    });
    check("cliError", |args| {
        let error = cli_error(&read::<CliFailure>(&args[0]));
        assert_eq!(name_of(&error), text(&args[1]));
        wire(&cli_failure(&error))
    });
    check("plainFailure", |args| wire(&cli_failure(&Error::msg(text(&args[0]).to_owned()))));
}

#[test]
fn 휴대폰에_여는_토픽과_의도가_같다() {
    check("remoteAllowsTopic", |args| remote_allows_topic(text(&args[0])).into());
    check("remoteAllowsIntent", |args| remote_allows_intent(text(&args[0])).into());
    check("pairCode", |args| REMOTE_PAIR_CODE.test(text(&args[0])).into());
}

#[test]
fn 이름과_열쇠가_같다() {
    check("sessionNotificationGroup", |args| session_notification_group(text(&args[0])).into());
    check("claudeModelDisplayName", |args| claude_model_display_name(read(&args[0])).into());
    check("usageRangeLabel", |args| usage_range_label(read(&args[0])).into());
    check("keyed", |args| {
        let (written, marked) = match text(&args[0]) {
            "session:" => (session_topic("아이디"), Session::topic("아이디")),
            "session.items:" => (session_items_topic("아이디"), SessionItems::topic("아이디")),
            "session.composer:" => (session_composer_topic("아이디"), SessionComposer::topic("아이디")),
            "session.changes:" => (session_changes_topic("아이디"), SessionChanges::topic("아이디")),
            "browser.session:" => (browser_session_topic("아이디"), BrowserSession::topic("아이디")),
            "browser.open:" => (browser_open_topic("아이디"), BrowserOpen::topic("아이디")),
            "desktop.session:" => (desktop_session_topic("아이디"), DesktopSession::topic("아이디")),
            "desktop.open:" => (desktop_open_topic("아이디"), DesktopOpen::topic("아이디")),
            "devices.session:" => (device_session_topic("아이디"), DevicesSession::topic("아이디")),
            "devices.open:" => (device_open_topic("아이디"), DevicesOpen::topic("아이디")),
            other => panic!("모르는 열쇠 {other}"),
        };
        assert_eq!(written, marked);
        written.into()
    });
}
