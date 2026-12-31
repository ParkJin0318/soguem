use std::rc::Rc;

use agent_drivers::tool_listing;
use feature_devices::{DeviceCenter, DeviceCenterInit, device_mcp_server};
use serde_json::{Value, json};
use shared_protocol::protocol::devices::DevicePlatform;

use crate::device_center::{Acts, FakeBackend, galaxy, iphone, locked, now, old_phone};
use crate::support::{golden, list, path_of, run, same, temporary, text};

#[test]
fn 도구의_이름과_설명과_스키마와_답이_원본과_같다() {
    let golden = golden("tools");
    let folder = temporary("soguem-downloads-");
    let downloads = path_of(&folder);
    let acts = Acts::default();
    let place = downloads.clone();
    let center = DeviceCenter::new(DeviceCenterInit {
        backends: vec![
            FakeBackend::new(DevicePlatform::Ios, vec![iphone(), old_phone()], None, None, acts.clone()),
            FakeBackend::new(DevicePlatform::Android, vec![], Some("SDK 가 없습니다."), None, acts.clone()),
            FakeBackend::new(DevicePlatform::Android, vec![galaxy(), locked()], None, Some("adb"), acts.clone()),
        ],
        publish: Rc::new(|_, _| {}),
        emit: Rc::new(|_, _| {}),
        downloads: Some(Rc::new(move || place.clone())),
        now: Some(Rc::new(now)),
    });
    let server = device_mcp_server("S1", &center);
    same(&json!({ "name": server.name, "version": server.version, "instructions": server.instructions }), &golden["server"], &Value::Null);
    let listing: Vec<Value> = server.tools.iter().map(tool_listing).collect();
    same(&listing, &golden["listing"], &Value::Null);
    run(async {
        for step in list(&golden["steps"]) {
            let args = step["args"].clone();
            if step["name"].is_null() {
                acts.failing.replace(args.as_str().map(str::to_owned));
                continue;
            }
            let tool = server.tools.iter().find(|tool| tool.name == text(&step["name"])).unwrap();
            let result = serde_json::to_string(&tool.call(args).await.unwrap()).unwrap().replace(&downloads, "$D");
            same(&serde_json::from_str::<Value>(&result).unwrap(), &step["result"], step);
            same(&acts.calls.take(), &step["calls"], step);
        }
    });
}
