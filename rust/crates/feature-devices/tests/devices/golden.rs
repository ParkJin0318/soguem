use feature_devices::{
    AdbDeviceLine, AnnexBReader, GrpcFrameReader, Point, ProtoMessage, ProtoWriter, Size, ToolSpace, avc_config, blocked_reason, capture_stem,
    describe_accessibility, describe_hierarchy, input_text_argument, launch_command, open_url_command, parse_adb_devices, parse_discovery, parse_display_info,
    parse_getprop, parse_main_display, part_path, physical_view, png_size, tool_divisor, tool_to_touch, unlimited_screenrecord, video_size, visible_area,
};
use indexmap::IndexMap;
use jskit::{Result, time};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::support::{bytes, golden, hex, list, number, read, same, text};

fn attempt<T: Serialize>(result: Result<T>) -> Value {
    match result {
        Ok(value) => json!({ "value": value }),
        Err(error) => json!({ "error": error.to_string() }),
    }
}

fn size(value: &Value) -> Size {
    Size { width: number(&value["width"]), height: number(&value["height"]) }
}

fn written(size: Size) -> Value {
    json!({ "width": size.width, "height": size.height })
}

fn entries(value: &Value) -> IndexMap<String, String> {
    read::<Vec<(String, String)>>(value).into_iter().collect()
}

fn write(ops: &Value) -> ProtoWriter {
    list(ops).iter().fold(ProtoWriter::new(), |writer, op| {
        let (field, value) = (read(&op["field"]), &op["value"]);
        match text(&op["op"]) {
            "varint" => writer.varint(field, number(value) as i64),
            "string" => writer.string(field, text(value)),
            "bytes" => writer.bytes(field, &bytes(value)),
            _ => writer.message(field, write(value)),
        }
    })
}

fn facts(source: &[u8]) -> Result<Vec<Value>> {
    let message = ProtoMessage::decode(source)?;
    let fact = |field: u64| {
        json!({
            "field": field, "int": message.int(field), "bool": message.bool(field), "bytes": hex(message.bytes(field)),
            "string": message.string(field), "nested": attempt(message.message(field).map(|nested| nested.int(1))),
            "count": attempt(message.messages(field).map(|nested| nested.iter().map(|entry| entry.int(1)).collect::<Vec<_>>())),
        })
    };
    Ok([1, 2, 3, 4, 7, 15, 16, 2047, 5, 6, 8].map(fact).into())
}

#[test]
fn protobuf_를_원본과_같은_바이트로_쓰고_같은_값으로_읽는다() {
    let golden = golden("protobuf");
    for case in list(&golden["written"]) {
        same(&hex(&write(&case["ops"]).finish()), &case["hex"], case);
    }
    for case in list(&golden["decoded"]) {
        same(&attempt(facts(&bytes(&case["hex"]))), &case["facts"], &case["hex"]);
    }
}

#[test]
fn grpc_조각마다_원본과_같은_메시지가_나온다() {
    for case in list(&golden("grpc")) {
        let mut reader = GrpcFrameReader::new();
        for (chunk, expected) in list(&case["chunks"]).iter().zip(list(&case["messages"])) {
            let mut messages = Vec::new();
            reader
                .push(&bytes(chunk), |message| {
                    messages.push(hex(message));
                    Ok(())
                })
                .unwrap();
            same(&messages, expected, case);
        }
    }
}

#[test]
fn h264_조각마다_원본과_같은_프레임이_나온다() {
    let golden = golden("h264");
    for case in list(&golden["streams"]) {
        let mut reader = AnnexBReader::new();
        for step in list(&case["steps"]) {
            let frames = match step.get("chunk") {
                Some(chunk) => reader.push(&bytes(chunk)),
                None => reader.flush(),
            };
            same(&frames.iter().map(|frame| hex(frame)).collect::<Vec<_>>(), &step["frames"], case);
        }
        same(&reader.preamble(), &case["preamble"], case);
        same(&reader.pictures, &case["pictures"], case);
    }
    let long = &golden["long"];
    let mut reader = AnnexBReader::new();
    reader.push(text(&long["text"]).repeat(read(&long["count"])).as_bytes());
    same(&reader.preamble(), &long["preamble"], &Value::Null);
    for case in list(&golden["configs"]) {
        same(&hex(&avc_config(&bytes(&case["sps"]), &bytes(&case["pps"]))), &case["config"], case);
    }
}

#[test]
fn adb_의_출력을_원본과_같게_읽는다() {
    let golden = golden("adb");
    for case in list(&golden["devices"]) {
        same(&parse_adb_devices(text(&case["text"])), &case["lines"], case);
    }
    for case in list(&golden["getprop"]) {
        same(&parse_getprop(text(&case["text"])).into_iter().collect::<Vec<_>>(), &case["values"], case);
    }
    for case in list(&golden["display"]) {
        same(&parse_display_info(text(&case["text"])), &case["value"], case);
    }
    for case in list(&golden["png"]) {
        let size = png_size(&bytes(&case["hex"])).map(|(width, height)| json!({ "width": width, "height": height }));
        same(&size, &case["size"], case);
    }
    for case in list(&golden["help"]) {
        same(&unlimited_screenrecord(text(&case["text"])), &case["unlimited"], case);
    }
    for case in list(&golden["discovery"]) {
        let found = parse_discovery(text(&case["text"]), 7).map(|emulator| {
            let auth = emulator.auth;
            let mut credentials = Map::from_iter([("port".to_owned(), auth.port.into())]);
            for (name, value) in [("token", auth.token), ("jwks", auth.jwks), ("jwkActive", auth.jwk_active)] {
                credentials.extend(value.map(|value| (name.to_owned(), value.into())));
            }
            json!({ "pid": emulator.pid, "avd": emulator.avd, "serial": emulator.serial, "auth": credentials })
        });
        same(&found, &case["value"], case);
    }
}

#[test]
fn adb_로_보내는_명령이_원본과_같다() {
    let golden = golden("adb");
    for case in list(&golden["launch"]) {
        same(&attempt(launch_command(text(&case["app"]))), &case["command"], case);
    }
    for case in list(&golden["url"]) {
        same(&open_url_command(text(&case["url"])), &case["command"], case);
    }
    for case in list(&golden["typed"]) {
        same(&input_text_argument(text(&case["text"])), &case["argument"], case);
    }
    for case in list(&golden["video"]) {
        same(&written(video_size(size(&case["display"]), size(&case["request"]))), &case["size"], case);
    }
}

#[test]
fn 실기기의_모습과_붙일_수_없는_까닭이_원본과_같다() {
    let golden = golden("adb");
    for case in list(&golden["reasons"]) {
        same(&blocked_reason(text(&case["state"])), &case["reason"], case);
    }
    for case in list(&golden["views"]) {
        let line = &case["line"];
        let line = AdbDeviceLine { serial: read(&line["serial"]), state: read(&line["state"]), props: read(&line["props"]) };
        let props = case["props"].is_array().then(|| entries(&case["props"]));
        let (view, expected) = (serde_json::to_value(physical_view(&line, props.as_ref())).unwrap(), &case["view"]);
        assert!(jskit::json::equals(&view, expected), "{view}\n{expected}");
    }
}

#[test]
fn 안드로이드_화면의_글과_좌표가_원본과_같다() {
    let golden = golden("android");
    for case in list(&golden["hierarchy"]) {
        same(&describe_hierarchy(text(&case["xml"]), number(&case["divisor"])), &case["text"], case);
    }
    for case in list(&golden["many"]) {
        let described = describe_hierarchy(&r#"<node text="a" bounds="[0,0][1,1]"/>"#.repeat(read(&case["count"])), 1.0);
        let lines: Vec<_> = described.split('\n').collect();
        same(&lines.len(), &case["lines"], case);
        same(&lines.last(), &case["last"], case);
    }
    for case in list(&golden["areas"]) {
        let configured = size(&case["configured"]);
        let area = visible_area(&ProtoMessage::decode(&bytes(&case["hex"])).unwrap(), configured).unwrap();
        same(&written(area), &case["area"], case);
        let divisor = tool_divisor(area.width, area.height, None);
        same(&divisor, &case["divisor"], case);
        let point = Point { x: number(&case["point"]["x"]), y: number(&case["point"]["y"]) };
        let touch = tool_to_touch(point, ToolSpace { area, divisor }, configured);
        same(&json!({ "x": touch.x, "y": touch.y }), &case["touch"], case);
    }
    for case in list(&golden["divisors"]) {
        let divisor = tool_divisor(number(&case["width"]), number(&case["height"]), case["edge"].as_i64());
        same(&divisor, &case["divisor"], case);
    }
}

#[test]
fn ios_화면의_글과_크기가_원본과_같다() {
    let golden = golden("ios");
    for case in list(&golden["displays"]) {
        same(&parse_main_display(text(&case["text"])).map(written), &case["size"], case);
    }
    for case in list(&golden["trees"]) {
        same(&describe_accessibility(&case["tree"]), &case["text"], &case["tree"]);
    }
    let flat = &golden["flat"];
    let button = json!({ "role": "AXButton", "label": "a", "frame": { "x": 0, "y": 0, "width": 1, "height": 1 } });
    let described = describe_accessibility(&json!({ "children": vec![button; read(&flat["count"])] }));
    let lines: Vec<_> = described.split('\n').collect();
    same(&lines[lines.len() - 2..].to_vec(), &flat["text"], &Value::Null);
}

#[test]
fn 저장하는_파일의_이름이_원본과_같다() {
    let golden = golden("captures");
    for case in list(&golden["parts"]) {
        same(&part_path(text(&case["output"]), read(&case["index"])), &case["path"], case);
    }
    for case in list(&golden["stems"]) {
        let [year, month, day, hour, minute, second] = read::<[i64; 6]>(&case["at"]);
        let at = time::from_local(year, month + 1, day, hour, minute, second).unwrap();
        same(&capture_stem(text(&case["name"]), at), &case["stem"], case);
    }
}
