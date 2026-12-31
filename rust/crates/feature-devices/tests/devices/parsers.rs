use feature_devices::{
    AdbDeviceLine, DisplayGeometry, EmulatorAuth, Point, ProtoMessage, ProtoWriter, RunningEmulator, Size, ToolSpace, blocked_reason, describe_accessibility,
    describe_hierarchy, input_text_argument, parse_adb_devices, parse_discovery, parse_display_info, parse_getprop, parse_main_display, physical_view,
    png_size, tool_divisor, tool_to_touch, video_size, visible_area,
};
use serde_json::json;
use shared_protocol::protocol::devices::{DevicePlatform, DevicePower, DeviceView};

use crate::support::{contains, korean, matches};

const FOLD_CONFIG: Size = Size { width: 2076.0, height: 2152.0 };

fn size(width: i32, height: i32) -> Size {
    Size { width: width.into(), height: height.into() }
}

fn point(x: i32, y: i32) -> Point {
    Point { x: x.into(), y: y.into() }
}

fn line(serial: &str, state: &str, props: &[(&str, &str)]) -> AdbDeviceLine {
    AdbDeviceLine { serial: serial.into(), state: state.into(), props: props.iter().map(|(name, value)| ((*name).into(), (*value).into())).collect() }
}

#[test]
fn discovery_파일에서_avd_시리얼_grpc_인증을_읽는다() {
    let discovery = [
        "emulator.build=14472402",
        "avd.id=Pixel_9a",
        "port.serial=5554",
        "port.adb=5555",
        "avd.name=Pixel 9a",
        "grpc.jwks=/tmp/avd/44197/jwks/aa",
        "grpc.token=secret",
        "grpc.jwk_active=/tmp/avd/44197/jwks/aa/active.jwk",
        "grpc.port=8554",
    ]
    .join("\n");
    assert_eq!(
        parse_discovery(&discovery, 44197),
        Some(RunningEmulator {
            pid: 44197,
            avd: "Pixel_9a".into(),
            serial: "emulator-5554".into(),
            auth: EmulatorAuth {
                port: 8554,
                token: Some("secret".into()),
                jwks: Some("/tmp/avd/44197/jwks/aa".into()),
                jwk_active: Some("/tmp/avd/44197/jwks/aa/active.jwk".into()),
            },
        })
    );
    assert_eq!(parse_discovery(&discovery.replace("grpc.token=secret\n", ""), 1).unwrap().auth.token, None);
    assert_eq!(parse_discovery("avd.id=x", 1), None);
}

#[test]
fn uiautomator_덤프에서_글_설명_누를_수_있는_id_가_있는_요소만_도구_좌표로_적는다() {
    let xml = [
        r#"<node index="0" text="" resource-id="" class="android.widget.FrameLayout" content-desc="" clickable="false" bounds="[0,0][1080,2424]">"#,
        r#"<node index="1" text="名刺 &amp; 検索" resource-id="app:id/title" class="android.widget.TextView" content-desc="" clickable="false" bounds="[100,200][500,260]"/>"#,
        r#"<node index="2" text="" resource-id="app:id/add" class="android.widget.ImageButton" content-desc="" clickable="true" bounds="[900,2200][1040,2340]"/>"#,
        "</node>",
    ]
    .concat();
    assert_eq!(
        describe_hierarchy(&xml, 2.0).split('\n').collect::<Vec<_>>(),
        [
            r#"- TextView "名刺 & 検索" id=app:id/title center=(150, 115) frame=50,100 200×30"#,
            "- ImageButton id=app:id/add (clickable) center=(485, 1135) frame=450,1100 70×70",
        ]
    );
}

#[test]
fn 도구_좌표는_긴_변이_1568_이하가_되게_정수로_나눈다() {
    assert_eq!(tool_divisor(1080.0, 2424.0, None), 2.0);
    assert_eq!(tool_divisor(402.0, 874.0, None), 1.0);
    assert_eq!(tool_divisor(1440.0, 3120.0, None), 2.0);
}

fn format(folded: Option<(i64, i64)>) -> Vec<u8> {
    let writer = ProtoWriter::new().varint(1, 2).varint(3, 267).varint(4, 600);
    match folded {
        Some((width, height)) => writer.message(7, ProtoWriter::new().varint(1, width).varint(2, height)).finish(),
        None => writer.finish(),
    }
}

#[test]
fn 보이는_화면은_접힌_폴더블이면_프레임에_실린_바깥_화면이고_아니면_avd_설정의_화면이다() {
    let area = |folded| visible_area(&ProtoMessage::decode(&format(folded)).unwrap(), FOLD_CONFIG).unwrap();
    assert_eq!(area(Some((1080, 2424))), size(1080, 2424));
    assert_eq!(area(None), FOLD_CONFIG);
    assert_eq!(area(Some((0, 0))), FOLD_CONFIG);
}

#[test]
fn 도구_좌표는_보이는_화면의_것이고_터치는_설정의_화면_크기로_보낸다() {
    let folded = ToolSpace { area: size(1080, 2424), divisor: 2.0 };
    assert_eq!(tool_to_touch(point(540, 1212), folded, FOLD_CONFIG), point(2076, 2152));
    assert_eq!(tool_to_touch(point(270, 606), folded, FOLD_CONFIG), point(1038, 1076));
    let open = ToolSpace { area: FOLD_CONFIG, divisor: 2.0 };
    assert_eq!(tool_to_touch(point(100, 200), open, FOLD_CONFIG), point(200, 400));
}

#[test]
fn simctl_io_enumerate_에서_주_화면의_픽셀_크기를_고른다_바깥_화면은_건너뛴다() {
    let text = [
        "Port:",
        "    Class: Unknown",
        "    Port Identifier: com.apple.display.captureservice",
        "",
        "Port:",
        "    Class: Display",
        "    Display class: 1",
        "    Default width: 720",
        "    Default height: 480",
        "",
        "Port:",
        "    Class: Display",
        "    Display class: 0",
        "    Default width: 1206",
        "    Default height: 2622",
    ]
    .join("\n");
    assert_eq!(parse_main_display(&text), Some(size(1206, 2622)));
    assert_eq!(parse_main_display("Port:\n    Class: Unknown"), None);
}

#[test]
fn 접근성_트리에서_보이고_글이_있는_요소를_점_좌표로_적는다() {
    let tree = json!({
        "role": "AXApplication", "label": " ", "frame": { "x": 0, "y": 0, "width": 402, "height": 874 },
        "children": [
            { "role": "AXButton", "label": "지도", "value": "위젯", "identifier": "지도", "frame": { "x": 30, "y": 88, "width": 162, "height": 184.67 } },
            { "role": "AXStaticText", "label": "숨김", "hidden": true, "frame": { "x": 0, "y": 0, "width": 10, "height": 10 } },
            {
                "role": "AXGroup", "frame": { "x": 0, "y": 0, "width": 10, "height": 10 },
                "children": [{ "role": "AXButton", "label": "끄기", "enabled": false, "frame": { "x": 0, "y": 800, "width": 40, "height": 40 } }],
            },
        ],
    });
    assert_eq!(
        describe_accessibility(&tree).split('\n').collect::<Vec<_>>(),
        [r#"- Button "지도" "위젯" id=지도 center=(111, 180) frame=30,88 162×185"#, r#"- Button "끄기" (disabled) center=(20, 820) frame=0,800 40×40"#,]
    );
    assert_eq!(describe_accessibility(&json!({ "role": "AXApplication" })), "No accessible elements are on screen.");
}

#[test]
fn adb_devices_l_에서_시리얼_상태_이름표를_읽고_데몬의_안내는_건너뛴다() {
    let text = [
        "* daemon not running; starting now at tcp:5037",
        "* daemon started successfully",
        "List of devices attached",
        "R5CT1234ABC            device usb:1-1 product:b0qksx model:SM_S908N device:b0q transport_id:3",
        "emulator-5554          device product:sdk_gphone64_arm64 model:sdk_gphone64_arm64 device:emu64a transport_id:1",
        "0123456789ABCDEF       unauthorized usb:1-2 transport_id:5",
        "adb-R5CT1234ABC-x7Yz._adb-tls-connect._tcp device product:panther model:Pixel_7 device:panther transport_id:6",
        "",
    ]
    .join("\n");
    let emulator = "sdk_gphone64_arm64";
    assert_eq!(
        parse_adb_devices(&text),
        [
            line("R5CT1234ABC", "device", &[("usb", "1-1"), ("product", "b0qksx"), ("model", "SM_S908N"), ("device", "b0q"), ("transport_id", "3")]),
            line("emulator-5554", "device", &[("product", emulator), ("model", emulator), ("device", "emu64a"), ("transport_id", "1")]),
            line("0123456789ABCDEF", "unauthorized", &[("usb", "1-2"), ("transport_id", "5")]),
            line(
                "adb-R5CT1234ABC-x7Yz._adb-tls-connect._tcp",
                "device",
                &[("product", "panther"), ("model", "Pixel_7"), ("device", "panther"), ("transport_id", "6")]
            ),
        ]
    );
}

#[test]
fn 실기기의_이름은_getprop_의_마켓_이름_모델이고_곁말은_실기기_무선과_android_판이다_승인_전이면_까닭과_함께_붙일_수_없다() {
    korean();
    let props = parse_getprop("[ro.product.model]: [SM-S908N]\n[ro.build.version.release]: [15]\n[ro.product.marketname]: []\n");
    assert_eq!(
        physical_view(&line("R5CT", "device", &[]), Some(&props)),
        DeviceView {
            id: "R5CT".into(),
            platform: DevicePlatform::Android,
            name: "SM-S908N".into(),
            detail: Some("실기기 · Android 15".into()),
            power: DevicePower::Booted,
            reason: None,
            physical: Some(true),
        }
    );
    let market = parse_getprop("[ro.product.marketname]: [Galaxy S24]\n");
    matches(
        &physical_view(&line("192.168.0.12:5555", "device", &[]), Some(&market)),
        json!({ "name": "Galaxy S24", "detail": "무선 실기기", "power": "booted" }),
    );
    assert_eq!(
        physical_view(&line("0123", "unauthorized", &[("model", "Pixel_7")]), None),
        DeviceView {
            id: "0123".into(),
            platform: DevicePlatform::Android,
            name: "Pixel 7".into(),
            detail: Some("실기기".into()),
            power: DevicePower::Blocked,
            reason: Some(blocked_reason("unauthorized").unwrap()),
            physical: Some(true),
        }
    );
    contains(&blocked_reason("offline").unwrap(), "다시 꽂거나");
}

#[test]
fn dumpsys_display_의_논리_화면은_회전을_반영한_크기다_없으면_wm_size_의_덮은_크기가_먼저다() {
    let geometry = |width: i32, height: i32, rotation: i32| Some(DisplayGeometry { width: width.into(), height: height.into(), rotation: rotation.into() });
    let line = r#"    mOverrideDisplayInfo=DisplayInfo{"Built-in Screen", displayId 0, displayGroupId 0, FLAG_SECURE, real 2400 x 1080, largest app 2400 x 2400, rotation 1, density 390}"#;
    assert_eq!(parse_display_info(line), geometry(2400, 1080, 1));
    assert_eq!(parse_display_info("Physical size: 1080x2400\nOverride size: 720x1600\n"), geometry(720, 1600, 0));
    assert_eq!(parse_display_info("Physical size: 1080x2400\n"), geometry(1080, 2400, 0));
    assert_eq!(parse_display_info("dumpsys: not found"), None);
}

#[test]
fn input_text_의_빈칸은_퍼센트_s_로_셸에는_작은따옴표로_넘긴다() {
    assert_eq!(input_text_argument("hello world"), "'hello%sworld'");
    assert_eq!(input_text_argument("it's & <ok>"), r"'it'\''s%s&%s<ok>'");
}

#[test]
fn png_머리에서_크기를_읽는다() {
    let png = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52, 0, 0, 4, 0x38, 0, 0, 9, 0x60];
    assert_eq!(png_size(&png), Some((1080, 2400)));
    assert_eq!(png_size(&[1, 2, 3]), None);
}

#[test]
fn screenrecord_의_크기는_기기_비율에_맞춰_8의_배수로_기기보다_크지_않게() {
    assert_eq!(video_size(size(1080, 2400), size(800, 1600)), size(720, 1600));
    assert_eq!(video_size(size(1080, 2400), size(4000, 4000)), size(864, 1920));
    assert_eq!(video_size(size(2400, 1080), size(600, 1200)), size(600, 272));
}
