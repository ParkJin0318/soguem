mod support;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use agent_drivers::{AgentDefinition, PlanUsage, PlanUsageLimit};
use feature_usage::{PlanProbe, UsageModule, UsageOptions, install};
use jskit::rt::{Deferred, LocalFuture, boxed, ready, run};
use jskit::{Num, Result, err, time};
use serde_json::{Value, json};
use server_data::{EntityKind, LocalStore};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, BaseServices};
use shared_protocol::{IntegrationSettings, Topic, UsageRange, UsageRefreshArgs, UsageStateValue, UsageTokensArgs, UsageTokensValue, intents, topics};
use support::{korean, local};
use tempfile::TempDir;

struct Fixture {
    root: TempDir,
    server: Rc<FakeServer>,
    host: Rc<AppHost>,
    usage: Rc<UsageModule>,
}

impl Fixture {
    fn last(&self) -> UsageStateValue {
        self.server.last_as(topics::Usage::NAME).unwrap()
    }

    async fn refresh(&self, force: Option<bool>) {
        self.server.ask::<intents::UsageRefresh>(&UsageRefreshArgs { force }).await.unwrap();
    }

    async fn refreshed(&self, force: Option<bool>) {
        self.refresh(force).await;
        self.usage.settled().await;
    }

    async fn tokens(&self, range: UsageRange) -> UsageTokensValue {
        self.server.ask::<intents::UsageTokens>(&UsageTokensArgs { range }).await.unwrap()
    }
}

async fn make(options: UsageOptions, change: impl FnOnce(&mut IntegrationSettings)) -> Fixture {
    korean();
    let root = tempfile::tempdir().unwrap();
    let server = FakeServer::new();
    let store = LocalStore::temporary().unwrap();
    let mut settings = IntegrationSettings { modules: vec!["usage".to_owned()], ..IntegrationSettings::default() };
    change(&mut settings);
    store.upsert(EntityKind::Setting, &settings).unwrap();
    let init = AppHostInit::new(server.clone(), store, |_| Ok(BaseServices { packs_root: "/packs".to_owned(), ..BaseServices::default() }));
    let home = root.path().to_str().unwrap().to_owned();
    let host = AppHost::new(AppHostInit { home: Some(home), ..init }).unwrap();
    let usage = install(&host, options).unwrap();
    host.r#use(usage.clone()).unwrap();
    host.bootstrap().wait().await;
    Fixture { root, server, host, usage }
}

type Answer = LocalFuture<Result<Option<PlanUsage>>>;

fn probe(ask: impl Fn(Rc<dyn AgentDefinition>) -> Answer + 'static) -> UsageOptions {
    let probe_plan: PlanProbe = Rc::new(ask);
    UsageOptions { probe_plan: Some(probe_plan), ..UsageOptions::default() }
}

fn plan(utilization: f64) -> PlanUsage {
    let limit = PlanUsageLimit { label: "5시간 한도".to_owned(), utilization: Num(utilization), resets_at: Some("11월 27일 15:00".to_owned()) };
    PlanUsage { limits: vec![limit], fetched_at: time::parse("2026-11-27T03:00:00.000Z").unwrap(), ..PlanUsage::default() }
}

fn no_agy(settings: &mut IntegrationSettings) {
    settings.agy_executable = String::new();
}

fn shown(value: &impl serde::Serialize) -> Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn 새로고침은_바로_답하고_묻는_동안은_loading_받으면_막대가_선다_한도를_알리는_에이전트마다_한_줄이다() {
    run(async {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let gate: Deferred<()> = Deferred::new();
        let (own, held) = (asked.clone(), gate.clone());
        let options = probe(move |definition| {
            own.borrow_mut().push(definition.kind().as_str());
            let held = held.clone();
            boxed(async move {
                held.wait().await;
                Ok(Some(match definition.kind().as_str() {
                    "claude" => PlanUsage { subscription: Some("max".to_owned()), ..plan(41.4) },
                    _ => PlanUsage { fetched_at: 1, note: Some("지금 걸린 한도가 없습니다.".to_owned()), ..PlanUsage::default() },
                }))
            })
        });
        let made = make(options, |_| {}).await;
        assert_eq!(made.last().plans, []);

        made.refresh(None).await;
        asked.borrow_mut().sort();
        assert_eq!(*asked.borrow(), ["agy", "claude"]);
        let rows: Vec<Value> = made.last().plans.iter().map(|row| json!([row.agent, row.label, row.state])).collect();
        assert_eq!(rows, [json!(["claude", "Claude", "loading"]), json!(["agy", "Antigravity", "loading"])]);

        gate.resolve(());
        made.usage.settled().await;
        let last = made.last();
        assert_eq!(
            shown(&last.plans[0]),
            json!({
                "agent": "claude", "label": "Claude", "state": "ready", "subscription": "Claude Max", "fetchedAt": "2026-11-27T03:00:00.000Z",
                "meters": [{ "label": "5시간 한도", "fraction": 0.414, "value": "41% 사용", "detail": "11월 27일 15:00 초기화" }],
            })
        );
        let agy = shown(&last.plans[1]);
        assert_eq!((&agy["agent"], &agy["state"], &agy["meters"]), (&json!("agy"), &json!("ready"), &json!([])));
        assert_eq!(agy["note"], "지금 걸린 한도가 없습니다.");
        assert!(!last.scanning);
        assert!(last.scanned_at.is_some());
        assert!(made.server.published().iter().any(|sent| sent.topic == topics::Usage::NAME && sent.value["scanning"] == true));
        made.host.shutdown().await;
    });
}

#[test]
fn 받은_지_얼마_안_된_한도는_다시_묻지_않는다_수동_새로고침과_시간이_지난_뒤에만_묻는다() {
    run(async {
        let now = Rc::new(Cell::new(local(2026, 11, 27, 12, 0)));
        let asked = Rc::new(Cell::new(0));
        let (own, clock) = (asked.clone(), now.clone());
        let options = probe(move |_| {
            own.set(own.get() + 1);
            ready(Ok(Some(plan(f64::from(own.get() * 10)))))
        });
        let made = make(UsageOptions { now: Some(Rc::new(move || clock.get())), ..options }, no_agy).await;
        made.refreshed(None).await;
        assert_eq!(asked.get(), 1);
        made.refreshed(None).await;
        assert_eq!(asked.get(), 1);
        made.refreshed(Some(true)).await;
        assert_eq!(asked.get(), 2);
        now.set(now.get() + 61_000);
        made.refreshed(None).await;
        assert_eq!(asked.get(), 3);
        made.host.shutdown().await;
    });
}

#[test]
fn 못_받으면_까닭을_적고_직전_막대를_남긴다_실행_파일을_못_찾은_것도_실패다() {
    run(async {
        let answers = RefCell::new(VecDeque::from([Ok(Some(plan(30.0))), Err(err!("요금제 한도 조회 시간이 지났습니다.")), Ok(None)]));
        let made = make(probe(move |_| ready(answers.borrow_mut().pop_front().unwrap())), no_agy).await;
        let row = || shown(&made.last().plans[0]);
        made.refreshed(Some(true)).await;
        assert_eq!((&row()["state"], &row()["meters"][0]["value"]), (&json!("ready"), &json!("30% 사용")));
        made.refreshed(Some(true)).await;
        assert_eq!((&row()["state"], &row()["meters"][0]["value"]), (&json!("failed"), &json!("30% 사용")));
        assert_eq!(row()["note"], "요금제 한도를 가져오지 못했습니다 · 요금제 한도 조회 시간이 지났습니다.");
        made.refreshed(Some(true)).await;
        assert_eq!(row()["state"], "failed");
        assert!(row()["note"].as_str().unwrap().contains("실행 파일을 찾지 못했습니다"));
        made.host.shutdown().await;
    });
}

#[test]
fn 설정에서_실행_파일을_비운_에이전트는_묻지_않고_줄도_없다() {
    run(async {
        let asked = Rc::new(RefCell::new(Vec::new()));
        let own = asked.clone();
        let options = probe(move |definition| {
            own.borrow_mut().push(definition.kind().as_str());
            ready(Ok(Some(plan(10.0))))
        });
        let made = make(options, |settings| settings.claude_executable = "  ".to_owned()).await;
        made.refreshed(None).await;
        assert_eq!(*asked.borrow(), ["agy"]);
        assert_eq!(made.last().plans.iter().map(|row| row.agent.clone()).collect::<Vec<_>>(), ["agy"]);
        made.host.shutdown().await;
    });
}

fn write(path: PathBuf, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn 홈의_기록에서_세어_고른_기간의_합계를_낸다_실행_파일을_비운_에이전트의_기록도_센다() {
    run(async {
        let options = UsageOptions { now: Some(Rc::new(|| local(2026, 11, 27, 12, 0))), ..probe(|_| ready(Ok(None))) };
        let made = make(options, |settings| {
            settings.claude_executable = String::new();
            settings.agy_executable = String::new();
        })
        .await;
        let at = |day: i64| time::iso(local(2026, 11, day, 10, 0));
        let line = |id: &str, day: i64, output: i64| {
            let record = json!({
                "type": "assistant", "requestId": format!("req-{id}"), "timestamp": at(day), "cwd": "/work/app",
                "message": { "id": id, "model": "claude-fable-5-2", "usage": { "input_tokens": 1, "cache_read_input_tokens": 90, "cache_creation_input_tokens": 4, "output_tokens": output } },
            });
            format!("{record}\n")
        };
        let home = made.root.path();
        write(home.join(".claude/projects/-Users-me-app/s1.jsonl"), &[line("m1", 26, 5), line("m1", 26, 5), line("m2", 27, 15), line("m3", 1, 25)].concat());
        let step = json!({ "type": "PLANNER_RESPONSE", "step_index": 1, "created_at": at(27), "model": "gemini-3-pro", "input_tokens": 10, "cache_read_tokens": 20, "output_tokens": 3 });
        write(home.join(".gemini/antigravity-cli/brain/conv-1/.system_generated/logs/transcript.jsonl"), &format!("{step}\n"));

        assert_eq!(made.tokens(UsageRange::Days7).await.total.total, 0);
        made.refreshed(None).await;
        assert_eq!(made.last().plans, []);
        assert_eq!(made.last().scan_error, None);

        let week = made.tokens(UsageRange::Days7).await;
        assert_eq!(shown(&week.total), json!({ "input": 12, "cacheRead": 200, "cacheWrite": 8, "output": 23, "total": 243, "responses": 3 }));
        assert_eq!(week.series.iter().map(|entry| entry.label.as_str()).collect::<Vec<_>>(), ["claude-fable-5-2", "gemini-3-pro"]);
        assert_eq!(week.days[5..].iter().map(|day| day.values.clone()).collect::<Vec<_>>(), [[100, 0], [110, 33]]);
        let models: Vec<_> = week.models.iter().map(|row| (row.label.as_str(), row.detail.as_deref().unwrap(), row.total)).collect();
        assert_eq!(models, [("claude-fable-5-2", "Claude", 210), ("gemini-3-pro", "Antigravity", 33)]);
        let projects: Vec<_> = week.projects.iter().map(|row| (row.label.as_str(), row.detail.as_deref().unwrap())).collect();
        assert_eq!(projects, [("app", "/work/app"), ("폴더 정보 없음", "기록이 폴더를 알리지 않습니다")]);
        assert_eq!(made.tokens(UsageRange::Month).await.total.responses, 4);
        let refused = made.server.call("usage.tokens", Some(json!({ "range": "1y" }))).await.unwrap_err();
        assert!(refused.message().contains("잘못된 인자"), "{}", refused.message());
        made.host.shutdown().await;
    });
}
