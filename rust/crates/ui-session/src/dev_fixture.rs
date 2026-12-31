mod scenes;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::{FutureExt, StreamExt};
use jskit::{json, text, time};
use shared_protocol::{ComposerInjection, WireImage, session_items_topic};
use shared_session::{AttachedFile, AttachedSnippet, RewindPoint};
use ui_base::prelude::*;
use ui_base::{ClaimedTopics, DaemonClient, Incoming, answer_intents, claim_topics_above, fixture_scene, interval_ticks, later, sleep};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::spawn_local;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

use crate::composer_state::{ComposerMenuKind, ComposerPicker, composer_state};
use crate::generated_ui::dev_sample::sample_generated_ui;
use crate::review_state::{DiffLayout, ReviewTab, review_state};
use crate::side_chat::side_chat;
use scenes::{SHOTS, Scene, merged};

const ANSWER_MS: u32 = 120;
const STREAM_MS: u32 = 60;
const REVISION_FLOOR: i64 = 1_000_000;

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

fn sample_capture(width: u32, height: u32) -> Result<String, JsValue> {
    let canvas: HtmlCanvasElement = document().create_element("canvas")?.unchecked_into();
    canvas.set_width(width);
    canvas.set_height(height);
    let pen: CanvasRenderingContext2d = canvas.get_context("2d")?.ok_or(JsValue::NULL)?.unchecked_into();
    let (wide, high) = (f64::from(width), f64::from(height));
    let unit = wide / 360.0;
    pen.set_fill_style_str("#ffffff");
    pen.fill_rect(0.0, 0.0, wide, high);
    pen.set_fill_style_str("#eef0f3");
    pen.fill_rect(0.0, 0.0, wide, unit * 28.0);
    pen.set_fill_style_str("#1c1c1e");
    pen.set_font(&format!("600 {}px -apple-system, sans-serif", unit * 11.0));
    pen.fill_text(&format!("{width} × {height}"), unit * 10.0, unit * 18.0)?;
    pen.set_font(&format!("{}px -apple-system, sans-serif", unit * 7.0));
    let (mut y, mut row) = (unit * 44.0, 1);
    while y < high - unit * 6.0 {
        pen.set_fill_style_str("#1c1c1e");
        pen.fill_text(&format!("{row}. 설정 › 로그인 기기 › 이 기기에서 로그아웃 (build 4.12.0)"), unit * 10.0, y)?;
        pen.set_fill_style_str("#c8ccd2");
        pen.fill_rect(unit * 10.0, (y + unit * 5.0).round(), wide - unit * 20.0, 1.0);
        y += unit * 16.0;
        row += 1;
    }
    let url = canvas.to_data_url_with_type("image/png")?;
    Ok(url.split_once(',').map(|(_, data)| data.to_owned()).unwrap_or_default())
}

fn shot_image(image_id: &str) -> Option<WireImage> {
    let shot = SHOTS.iter().find(|shot| shot.id == image_id)?;
    let data = sample_capture(shot.width, shot.height).ok()?;
    Some(WireImage { id: image_id.to_owned(), media_type: "image/png".to_owned(), data })
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    let name = fixture_scene("");
    let topics = claim_topics_above(client, |topic| topic.starts_with("session"), REVISION_FLOOR);
    let scene = Scene::new(&name, time::now_ms());
    for (topic, value) in scene.topics() {
        topics.state(&topic, value);
    }
    let id = scene.id.clone();
    let scene = Rc::new(RefCell::new(scene));
    let (answering, published) = (scene.clone(), topics.clone());
    answer_intents(client, move |name, args| {
        if !name.starts_with("session") {
            return None;
        }
        let answer = if name == "session.image" {
            json::to_value(shot_image(args["imageID"].as_str().unwrap_or_default()))
        } else {
            answering.borrow_mut().answer(name, args, time::now_ms(), |topic, value| published.state(topic, value))
        };
        Some(later(Ok(answer), ANSWER_MS).boxed_local())
    });
    arrange(&name, &id, scene, topics);
}

fn file(path: &str, directory: bool) -> AttachedFile {
    AttachedFile { path: path.to_owned(), directory }
}

fn arrange(name: &str, id: &str, scene: Rc<RefCell<Scene>>, topics: ClaimedTopics) {
    let composer = composer_state(id);
    match name {
        "picker" => composer.set_picker(Some(ComposerPicker::Resume)),
        "slash" => composer.edit("/"),
        "mention" => composer.edit("@sess"),
        "menu" => composer.set_menu(Some(ComposerMenuKind::Model)),
        "mode" => composer.set_menu(Some(ComposerMenuKind::Mode)),
        "context" => composer.set_shows_context(true),
        "rewind" => {
            let text = "세션 목록 정렬이 어디서 정해지는지 찾아 줘".to_owned();
            let point = RewindPoint { item_id: "fixture-parity-user".to_owned(), text, at: None, code: true };
            composer.set_picker(Some(ComposerPicker::RewindScope { point }));
        }
        "draft" => composer.edit("테스트 기대값이 맞는지부터 확인해 줘.\n구현을 바꾸기 전에."),
        "attachments" => composer.inject(ComposerInjection {
            draft: "이 넷을 보고 빠진 것을 찾아 줘".to_owned(),
            images: shot_image("fixture-shot-small").map(|shot| vec![shot]),
            files: Some(vec![file("/Users/dev/soguem/rust/crates/shared-protocol/src/protocol/sessions.rs", false), file("/Users/dev/designs", true)]),
            snippets: Some(vec![AttachedSnippet {
                label: Some("Claude 의 답".to_owned()), text: "입력란의 첨부는 코어가 글머리에 붙입니다.".to_owned()
            }]),
            ..Default::default()
        }),
        "cues" => {
            composer.edit("보관할 초안");
            composer.toggle_stash();
            let paste = composer.next_paste_id();
            composer.set_paste(paste, "줄\n".repeat(40));
            composer.edit(format!("!git log --oneline ultrathink [Pasted text #{paste} +40 lines]"));
        }
        "stream" => stream(scene, topics),
        "glide" => arrive(scene, topics),
        "genui-stream" => stream_generated_ui(scene, topics),
        "review" => review_state(id).set(|review| review.open = true),
        "side" => side_chat(id).show(),
        "desktop" => review_state(id).set(|review| {
            review.open = true;
            review.layout = DiffLayout::Split;
        }),
        "files" => review_state(id).set(|review| {
            review.open = true;
            review.tab = ReviewTab::File;
            review.show_tree = true;
        }),
        _ => {}
    }
}

fn upsert(scene: &RefCell<Scene>, topics: &ClaimedTopics, item: Value) {
    let mut scene = scene.borrow_mut();
    let seq = scene.head["itemsSeq"].as_i64().unwrap_or(0) + 1;
    scene.head["itemsSeq"] = seq.into();
    match scene.items.iter().position(|known| known["id"] == item["id"]) {
        Some(index) => scene.items[index] = item.clone(),
        None => {
            scene.items.push(item.clone());
            scene.head["itemCount"] = scene.items.len().into();
        }
    }
    let topic = session_items_topic(&scene.id);
    drop(scene);
    topics.receive(Incoming::Event { topic, value: json!({ "seq": seq, "upsert": [item] }).into() });
}

fn stream_generated_ui(scene: Rc<RefCell<Scene>>, topics: ClaimedTopics) {
    let Some(item) = scene.borrow().items.iter().find(|item| item["id"] == "fixture-genui").cloned() else { return };
    let full = json::stringify(&sample_generated_ui());
    spawn_local(async move {
        let (mut length, total) = (0, text::len(&full));
        let mut ticks = interval_ticks(STREAM_MS);
        while length < total {
            ticks.next().await;
            length = total.min(length + 90);
            let next = if length == total {
                json!({ "input": sample_generated_ui(), "partialInput": "", "state": "succeeded", "result": "UI generated" })
            } else {
                json!({ "partialInput": text::slice(&full, 0, length as i64) })
            };
            let mut item = item.clone();
            item["content"]["call"] = merged(&item["content"]["call"], next);
            upsert(&scene, &topics, item);
        }
    });
}

fn arrive(scene: Rc<RefCell<Scene>>, topics: ClaimedTopics) {
    let Some(last) = scene.borrow().items.last().cloned() else { return };
    spawn_local(async move {
        for round in 1..=2 {
            sleep(1500).await;
            let paragraphs: Vec<String> = (1..=12)
                .map(|line| {
                    format!("{round}-{line}. 새로 들어온 긴 답의 한 문단입니다. 바닥을 따라가던 대화는 이 행이 들어오면 한 번에 붙지 않고 미끄러져 내려갑니다.")
                })
                .collect();
            let content = json!({ "kind": "assistant", "text": paragraphs.join("\n\n"), "isStreaming": false });
            upsert(&scene, &topics, merged(&last, json!({ "id": format!("glide-{round}"), "content": content })));
        }
    });
}

fn stream(scene: Rc<RefCell<Scene>>, topics: ClaimedTopics) {
    let Some(last) = scene.borrow().items.last().filter(|last| last["content"]["kind"] == "assistant").cloned() else { return };
    let start = last["content"]["text"].as_str().unwrap_or_default().to_owned();
    let full = format!(
        "{start}, 300]);\n```\n\n기대값은 **시각이 없는 행이 맨 뒤**입니다. 구현의 `startOf` 가 맞게 고쳐졌는지 다시 돌려 보겠습니다.\n\n- 테스트 기대값: 맞음\n- 구현: `byStart` 를 `visible` 에만 걸었고 `classify` 에는 안 걸었습니다\n\n그래서 분류 결과를 그대로 쓰는 대시보드 행이 옛 순서로 남았습니다."
    );
    spawn_local(async move {
        let (mut length, total) = (text::len(&start), text::len(&full));
        let mut ticks = interval_ticks(STREAM_MS);
        while length < total {
            ticks.next().await;
            length = total.min(length + 6);
            let content = json!({ "kind": "assistant", "text": text::slice(&full, 0, length as i64), "isStreaming": length < total });
            upsert(&scene, &topics, merged(&last, json!({ "content": content })));
        }
    });
}
