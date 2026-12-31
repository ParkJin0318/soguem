use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Once;

use agent_drivers::testing::{CalledTool, call_tool, list_tools};
use feature_genui::{TripStopImage, commons_filename, genui_mcp_server, plain_text, trip_stop_images, valid_trip_titles};
use httpkit::{Fetch, FetchRequest, FetchResponse};
use jskit::json;
use jskit::rt::{Deferred, boxed, run, sleep, start};
use serde::Deserialize;
use serde_json::{Value, json};
use server_engine::{ExternalSendGuard, GuardDecision};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};

const ORIGINAL: &str = "https://upload.wikimedia.org/wikipedia/commons/a/ab/Half_Moon_Bay.jpg";
const THUMB: &str = "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Half_Moon_Bay.jpg/320px-Half_Moon_Bay.jpg";

fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

fn call(name: &str, args: Value) -> CalledTool {
    korean();
    run(async { call_tool(Some(&genui_mcp_server()), name, args).await.unwrap() })
}

fn passed(text: &str) -> CalledTool {
    CalledTool { text: text.to_owned(), is_error: false }
}

fn fetcher(answer: impl Fn(&FetchRequest) -> FetchResponse + 'static) -> Fetch {
    Rc::new(move |request| {
        let response = answer(&request);
        boxed(async move { Ok(response) })
    })
}

fn summary(thumb: &str, original: &str) -> FetchResponse {
    FetchResponse::of_json(200, &json!({ "thumbnail": { "source": thumb }, "originalimage": { "source": original } }))
}

fn commons(artist: &str, license: &str) -> FetchResponse {
    let metadata = json!({ "Artist": { "value": artist }, "LicenseShortName": { "value": license } });
    FetchResponse::of_json(200, &json!({ "query": { "pages": { "1": { "imageinfo": [{ "extmetadata": metadata }] } } } }))
}

fn stops(titles: &[&str], fetch: &Fetch) -> Vec<TripStopImage> {
    let titles: Vec<String> = titles.iter().map(|title| (*title).to_owned()).collect();
    run(async { trip_stop_images(&titles, fetch).await.stops })
}

#[test]
fn 세_도구를_광고하고_인자는_원본_계약의_여섯_개다() {
    let tools = list_tools(Some(&genui_mcp_server())).unwrap();
    assert_eq!(tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>(), ["generateSandboxedUi", "render_table", "get_trip_stop_images"]);
    assert!(tools.iter().all(|tool| tool["_meta"]["anthropic/alwaysLoad"] == true));
    let schema = &tools[0]["inputSchema"];
    let names: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
    assert_eq!(names, ["initialHeight", "placeholderMessages", "css", "html", "jsFunctions", "jsExpressions"]);
    assert!(schema["required"].as_array().is_none_or(Vec::is_empty));
    assert!(tools[0]["description"].as_str().unwrap().contains("PARAMETER ORDER IS CRITICAL"));
}

#[test]
fn 화면_생성은_고정_문구를_돌려준다() {
    assert_eq!(call("generateSandboxedUi", json!({ "css": "a{}", "html": "<p>x</p>" })), passed("UI generated"));
}

#[test]
fn 표는_칸_수가_어긋나면_고칠_자리를_알려_거절한다() {
    let bad = call("render_table", json!({ "title": "t", "columns": ["a", "b"], "rows": [["1"]], "source": "예시" }));
    assert!(bad.is_error);
    assert!(bad.text.contains("rows[0]"), "{}", bad.text);
    let good = call("render_table", json!({ "title": "t", "columns": ["a", "b"], "rows": [["1", 2]], "source": "예시" }));
    assert_eq!(good, passed("Table rendered"));
}

#[test]
fn 작업_세션의_발신_가드가_세_도구를_발신으로_보지_않는다() {
    for tool in genui_mcp_server().tools.iter() {
        let decision = ExternalSendGuard::DEFAULT.decision(&format!("mcp__genui__{}", tool.name), None, None);
        assert!(matches!(decision, GuardDecision::Allow { .. }), "{}", tool.name);
    }
}

#[test]
fn 사진_조회는_제목_수를_지키게_한다() {
    assert!(call("get_trip_stop_images", json!({ "wikipedia_titles": [] })).is_error);
}

#[test]
fn commons_파일_이름을_썸네일과_원본에서_같게_읽는다() {
    assert_eq!(commons_filename(ORIGINAL).as_deref(), Some("Half_Moon_Bay.jpg"));
    assert_eq!(commons_filename(THUMB).as_deref(), Some("Half_Moon_Bay.jpg"));
    assert_eq!(commons_filename("https://upload.wikimedia.org/wikipedia/en/a/ab/X.jpg"), None);
}

#[test]
fn 메타데이터의_html_을_글자로_푼다() {
    assert_eq!(plain_text(&json!("<a href=\"x\">Jane &amp; Co</a> &#169;")).unwrap(), "Jane & Co ©");
    assert_eq!(plain_text(&json!(3)).unwrap(), "");
}

#[test]
fn 제목은_1_8개이고_비어_있을_수_없다() {
    assert_eq!(valid_trip_titles(&json!([" Big Sur "])), Some(vec!["Big Sur".to_owned()]));
    assert_eq!(valid_trip_titles(&json!([])), None);
    assert_eq!(valid_trip_titles(&json!(vec!["x"; 9])), None);
    assert_eq!(valid_trip_titles(&json!(["  "])), None);
    assert_eq!(valid_trip_titles(&json!("Big Sur")), None);
}

#[test]
fn 저작자와_라이선스가_갖춰진_사진만_돌려주고_나머지는_없음으로_남긴다() {
    let fetch = fetcher(|request| {
        let url = &request.url;
        if url.contains("/page/summary/Half%20Moon%20Bay") || url.contains("/page/summary/No%20License") {
            summary(THUMB, ORIGINAL)
        } else if url.contains("/page/summary/Foreign") {
            summary("https://evil.example/x.jpg", ORIGINAL)
        } else if url.contains("commons.wikimedia.org") {
            commons("<b>Jane</b>", "CC BY-SA 4.0")
        } else {
            FetchResponse::of_json(404, &json!({}))
        }
    });
    let first = stops(&["Half Moon Bay", "Foreign", "Missing"], &fetch);
    assert_eq!(first.iter().map(TripStopImage::available).collect::<Vec<_>>(), [true, false, false]);
    let TripStopImage::Available { image_url, artist, license, credit_url, .. } = &first[0] else { panic!("사진이 없습니다") };
    assert_eq!([image_url, artist, license], [THUMB, "Jane", "CC BY-SA 4.0"]);
    assert_eq!(credit_url, "https://commons.wikimedia.org/wiki/File:Half_Moon_Bay.jpg");

    let restricted = fetcher(|request| if request.url.contains("commons") { commons("Jane", "All rights reserved") } else { summary(THUMB, ORIGINAL) });
    assert!(!stops(&["No License"], &restricted)[0].available());
}

#[test]
fn 썸네일과_원본이_다른_파일이면_쓰지_않는다() {
    let other = "https://upload.wikimedia.org/wikipedia/commons/thumb/c/cd/Other.jpg/320px-Other.jpg";
    let fetch = fetcher(move |request| if request.url.contains("commons.wikimedia.org") { commons("Jane", "CC0") } else { summary(other, ORIGINAL) });
    assert!(!stops(&["Mismatch"], &fetch)[0].available());
}

#[test]
fn 네_장씩_받되_느린_한_장이_나머지를_막지_않고_답은_준_차례다() {
    run(async {
        let asked: Rc<RefCell<Vec<String>>> = Rc::default();
        let (seen, held) = (asked.clone(), Deferred::<()>::new());
        let first = held.clone();
        let fetch: Fetch = Rc::new(move |request| {
            let place = request.url.rsplit('/').next().unwrap().to_owned();
            seen.borrow_mut().push(place.clone());
            let first = first.clone();
            boxed(async move {
                if place == "P0" {
                    first.wait().await;
                }
                Ok(FetchResponse::of_json(404, &json!({})))
            })
        });
        let titles: Vec<String> = (0..8).map(|index| format!("P{index}")).collect();
        let answer = start({
            let (titles, fetch) = (titles.clone(), fetch.clone());
            async move { trip_stop_images(&titles, &fetch).await }
        });
        sleep(20).await;
        assert_eq!(*asked.borrow(), titles);
        assert!(!answer.settled());
        held.resolve(());
        let places: Vec<String> = answer.wait().await.stops.iter().map(|stop| json::to_value(stop)["place"].as_str().unwrap().to_owned()).collect();
        assert_eq!(places, titles);
    });
}

#[derive(Deserialize)]
struct Golden {
    tools: Value,
    filenames: Vec<(String, Option<String>)>,
    texts: Vec<(Value, String)>,
    titles: Vec<(Value, Option<Vec<String>>)>,
    trip: GoldenTrip,
    calls: Vec<GoldenCall>,
}

#[derive(Deserialize)]
struct GoldenTrip {
    requests: Vec<GoldenRequest>,
    text: String,
}

#[derive(Debug, PartialEq, Deserialize)]
struct GoldenRequest {
    url: String,
    agent: Option<String>,
}

#[derive(Deserialize)]
struct GoldenCall {
    name: String,
    args: Value,
    result: GoldenResult,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenResult {
    text: String,
    is_error: bool,
}

fn golden() -> Golden {
    serde_json::from_str(include_str!("golden/genui.json")).unwrap()
}

#[test]
fn 광고하는_도구가_원본과_글자까지_같다() {
    korean();
    let tools = list_tools(Some(&genui_mcp_server())).unwrap();
    assert_eq!(json::stringify(&tools), json::stringify(&golden().tools));
}

#[test]
fn 도구의_답이_원본과_같다() {
    for expected in golden().calls {
        let result = call(&expected.name, expected.args.clone());
        assert_eq!((result.text, result.is_error), (expected.result.text, expected.result.is_error), "{} {}", expected.name, expected.args);
    }
}

#[test]
fn 이름과_글자와_제목을_원본과_같게_읽는다() {
    let golden = golden();
    for (url, name) in golden.filenames {
        assert_eq!(commons_filename(&url), name, "{url}");
    }
    for (given, text) in golden.texts {
        assert_eq!(plain_text(&given).unwrap_or_else(|_| "ERROR".to_owned()), text, "{given}");
    }
    for (given, titles) in golden.titles {
        assert_eq!(valid_trip_titles(&given), titles, "{given}");
    }
}

#[test]
fn 사진을_묻는_요청과_답이_원본과_같다() {
    let expected = golden().trip;
    let requests: Rc<RefCell<Vec<GoldenRequest>>> = Rc::default();
    let seen = requests.clone();
    let fetch = fetcher(move |request| {
        let agent = request.headers.get("user-agent").map(|value| value.to_str().unwrap().to_owned());
        seen.borrow_mut().push(GoldenRequest { url: request.url.clone(), agent });
        if request.url.contains("commons.wikimedia.org") {
            return commons("<b>Jane &amp; Co</b>", "Public domain");
        }
        summary(
            "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Caf%C3%A9_(1)!.jpg/320px-x.jpg",
            "https://upload.wikimedia.org/wikipedia/commons/a/ab/Caf%C3%A9_(1)!.jpg",
        )
    });
    let titles = vec!["Café & Bar, Zürich (old)!*'~".to_owned()];
    let answer = run(async { trip_stop_images(&titles, &fetch).await });
    assert_eq!(json::stringify(&answer), expected.text);
    assert_eq!(*requests.borrow(), expected.requests);
}
