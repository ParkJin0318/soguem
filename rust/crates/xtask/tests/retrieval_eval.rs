use std::cell::RefCell;
use std::rc::Rc;

use httpkit::{Address, Request, Response, bind, handler};
use jskit::rt::run;
use jskit::{Num, Value, json};
use serde::Deserialize;
use xtask::retrieval_eval::fake_knowledge::{Reply, answer};
use xtask::retrieval_eval::flags::Flags;
use xtask::retrieval_eval::gpu::{Usage, client_nanoseconds, listed_utilization, usage_of};
use xtask::retrieval_eval::metrics::{Query, Runs, bootstrap, latency, same_top1, summarize};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Golden {
    queries: Vec<Query>,
    a: Runs,
    b: Runs,
    summary_a: Value,
    summary_b: Value,
    bootstrap: Value,
    same: Value,
    same_top1: Value,
}

fn text_of(value: &impl serde::Serialize) -> String {
    json::stringify(value)
}

fn args(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn 검색_지표와_부트스트랩이_원본과_같은_값을_낸다() {
    let Golden { queries, a, b, summary_a, summary_b, bootstrap: gained, same, same_top1: share } =
        serde_json::from_str(include_str!("golden/eval-metrics.json")).unwrap();
    assert_eq!(text_of(&summarize(&queries, &a)), text_of(&summary_a));
    assert_eq!(text_of(&summarize(&queries, &b)), text_of(&summary_b));
    assert_eq!(text_of(&bootstrap(&queries, &a, &b)), text_of(&gained));
    assert_eq!(text_of(&bootstrap(&queries, &a, &a)), text_of(&same));
    assert_eq!(text_of(&same_top1(&queries, &a, &b)), text_of(&share));
}

#[test]
fn 걸린_시간은_평균과_90_백분위를_낸다() {
    let times: Vec<f64> = (1..=10).map(f64::from).collect();
    assert_eq!(latency(&times), (Num(6.0), Num(10.0)));
    assert_eq!(text_of(&latency(&[])), "[0,0]");
}

#[test]
fn gpu_시간은_고른_프로세스의_것만_더한다() {
    let entry = |pid: i64, times: [i64; 2]| {
        format!(
            "+-o AGXDeviceUserClient  <class AGXDeviceUserClient>\n    {{\n      \"IOUserClientCreator\" = \"pid {pid}, llama-server\"\n      \"AppUsage\" = ({{\"accumulatedGPUTime\"={}}},{{\"accumulatedGPUTime\"={}}})\n    }}\n",
            times[0], times[1]
        )
    };
    let listing = [entry(10, [100, 20]), entry(11, [5, 5]), entry(12, [1, 2])].join("\n");
    assert_eq!(client_nanoseconds(&listing, &[10, 12]), 123.0);
    assert_eq!(client_nanoseconds(&listing, &[1]).to_bits(), 0.0_f64.to_bits());
    assert_eq!(listed_utilization("\"PerformanceStatistics\" = {\"Device Utilization %\"=37,\"Renderer Utilization %\"=30}"), Some(37.0));
    assert_eq!(listed_utilization("없음"), None);
}

#[test]
fn 장치_사용률은_평균과_90_백분위로_줄인다() {
    assert_eq!(usage_of(&[10.0, 30.0, 25.0]), Usage { mean: Num(21.7), p90: Num(30.0), samples: 3 });
    assert_eq!(text_of(&usage_of(&[])), r#"{"mean":0,"p90":0,"samples":0}"#);
}

#[test]
fn 옵션은_이름_다음_값을_읽는다() {
    let flags = Flags::new(args("--vault /v --skip-kb --cells mcp,cli --duty 0.25 --runs"));
    assert_eq!(flags.value("--vault"), Some("/v"));
    assert!(flags.has("--skip-kb") && !flags.has("--fresh"));
    assert_eq!(flags.list("--cells"), Some(vec!["mcp".to_owned(), "cli".to_owned()]));
    assert_eq!(flags.number("--duty", 0.5), 0.25);
    assert_eq!(flags.number("--runs", 2.0), 2.0);
}

#[test]
fn 평가의_soguem_은_검색과_관문을_평가_서버에_넘긴다() {
    run(async {
        let heard: Rc<RefCell<Vec<Value>>> = Rc::default();
        let bodies = heard.clone();
        let server = bind(
            Address::loopback(0),
            handler(move |request: Request| {
                let bodies = bodies.clone();
                async move {
                    let body: Value = request.json().await.unwrap();
                    let status = if body["op"] == "get" { 404 } else { 200 };
                    let said = format!("{} 답", body["op"].as_str().unwrap());
                    bodies.borrow_mut().push(body);
                    Response::text(status, said)
                }
            }),
        )
        .unwrap();
        let url = format!("http://127.0.0.1:{}", server.port());
        let ask = async |line: &str| answer(&args(line), Some(&url), "eval-1", || Ok(r#"{"tool_name":"Grep"}"#.to_owned())).await.unwrap();
        let reply = |text: &str, code: i32| Some(Reply { text: text.to_owned(), code });
        assert_eq!(ask("knowledge search 재순위 모델 --source wiki,meeting -n 5").await, reply("search 답", 0));
        assert_eq!(ask("knowledge search 주제 --json").await, reply("search 답", 0));
        assert_eq!(ask("knowledge get wiki:concepts/x.html --offset 20000").await, reply("get 답", 1));
        assert_eq!(ask("session hook").await, reply("gate 답", 0));
        assert_eq!(ask("knowledge links wiki:x").await, None);
        assert_eq!(ask("meeting list").await, None);
        assert_eq!(answer(&args("knowledge search 주제"), None, "", || Ok(String::new())).await.unwrap(), None);
        let wanted = serde_json::json!([
            { "op": "search", "query": "재순위 모델", "sources": ["wiki", "meeting"], "k": 5 },
            { "op": "search", "query": "주제" },
            { "op": "get", "id": "wiki:concepts/x.html", "offset": 20000 },
            { "op": "gate", "key": "eval-1", "payload": { "tool_name": "Grep" } },
        ]);
        assert_eq!(text_of(&*heard.borrow()), text_of(&wanted));
        server.stop(true);
    });
}
