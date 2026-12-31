mod support;

use feature_usage::{AgentBucket, LedgerBucket, TokenSummaryInput, range_days, series_slots, token_summary};
use jskit::json;
use jskit::time::here;
use serde::Deserialize;
use serde_json::Value;
use shared_protocol::{UsageBreakdownValue, UsageRange, UsageTokenCount, UsageTokensValue};
use support::{korean, local};

const HOME: &str = "/Users/me";

fn now() -> i64 {
    local(2026, 11, 27, 15, 30)
}

fn bucket(day: &str, model: &str, total: i64) -> AgentBucket {
    AgentBucket {
        agent: "claude".to_owned(),
        bucket: LedgerBucket {
            day: day.to_owned(),
            model: model.to_owned(),
            project: format!("{HOME}/app"),
            input: 1,
            cache_read: total - 4,
            cache_write: 2,
            output: 1,
            responses: 1,
        },
    }
}

fn agy(bucket: AgentBucket) -> AgentBucket {
    AgentBucket { agent: "agy".to_owned(), ..bucket }
}

fn at(project: &str, bucket: AgentBucket) -> AgentBucket {
    AgentBucket { bucket: LedgerBucket { project: project.to_owned(), ..bucket.bucket }, ..bucket }
}

fn summary_of(buckets: &[AgentBucket], range: UsageRange) -> UsageTokensValue {
    korean();
    let agent_label = |agent: &str| if agent == "claude" { "Claude" } else { "Antigravity" }.to_owned();
    token_summary(&TokenSummaryInput { buckets, range, now: now(), home: HOME, agent_label: &agent_label })
}

fn summary(buckets: &[AgentBucket]) -> UsageTokensValue {
    summary_of(buckets, UsageRange::Days7)
}

fn labels(rows: &[UsageBreakdownValue]) -> Vec<&str> {
    rows.iter().map(|row| row.label.as_str()).collect()
}

#[test]
fn 오늘까지_7일_30일_이번_달은_1일부터_오래된_날부터() {
    let stamps = |range, now| -> Vec<String> { range_days(range, now).into_iter().map(here).map(|day| format!("{}/{}", day.month(), day.day())).collect() };
    assert_eq!(stamps(UsageRange::Days7, now()), ["11/21", "11/22", "11/23", "11/24", "11/25", "11/26", "11/27"]);
    let month = stamps(UsageRange::Days30, now());
    assert_eq!((month.len(), month[0].as_str()), (30, "10/29"));
    let month = stamps(UsageRange::Month, now());
    assert_eq!((month.len(), month[0].as_str()), (27, "11/1"));
    assert_eq!(stamps(UsageRange::Month, local(2026, 12, 1, 0, 5)).len(), 1);
}

#[test]
fn 기간_밖의_날은_세지_않고_쓰지_않은_날도_0_으로_선다() {
    let value = summary(&[bucket("2026-11-20", "fable", 500), bucket("2026-11-21", "fable", 100), bucket("2026-11-27", "fable", 300)]);
    assert_eq!(value.range_label, "11월 21일 ~ 11월 27일");
    assert_eq!(value.total, UsageTokenCount { input: 2, cache_read: 392, cache_write: 4, output: 2, total: 400, responses: 2 });
    assert_eq!(value.days.iter().map(|day| day.total).collect::<Vec<_>>(), [100, 0, 0, 0, 0, 0, 300]);
    assert_eq!((value.days[0].date.as_str(), value.days[0].label.as_str()), ("2026-11-21", "11월 21일 (토)"));
    assert_eq!(value.days[6].label, "11월 27일 (금)");
    assert_eq!(summary_of(&[bucket("2026-11-20", "fable", 500)], UsageRange::Days30).total.total, 500);
}

#[test]
fn 센_것이_없으면_계열과_표가_비고_날은_그대로_선다() {
    let value = summary(&[]);
    assert_eq!(value.total.total, 0);
    assert!(value.series.is_empty());
    assert_eq!(value.days.len(), 7);
    assert!(value.days.iter().all(|day| day.total == 0 && day.values.is_empty()));
    assert!(value.models.is_empty());
    assert!(value.projects.is_empty());
}

fn series_buckets() -> Vec<AgentBucket> {
    vec![
        bucket("2026-10-01", "fable", 9000),
        bucket("2026-10-01", "opus", 8000),
        bucket("2026-10-01", "haiku", 7000),
        agy(bucket("2026-10-01", "gemini", 6000)),
        agy(bucket("2026-10-01", "flash", 5000)),
        bucket("2026-10-01", "mini", 4000),
        bucket("2026-11-25", "haiku", 900),
        bucket("2026-11-25", "fable", 100),
        agy(bucket("2026-11-26", "flash", 50)),
        bucket("2026-11-26", "mini", 30),
    ]
}

#[test]
fn 색_자리는_센_기록_전체에서_많이_쓴_넷이다_같은_모델이_에이전트가_다르면_다른_계열이다() {
    let slots = |buckets: &[AgentBucket]| series_slots(buckets).into_iter().collect::<Vec<_>>();
    let named = |rows: &[(&str, i64)]| rows.iter().map(|(id, slot)| ((*id).to_owned(), *slot)).collect::<Vec<_>>();
    assert_eq!(slots(&series_buckets()), named(&[("claude:fable", 1), ("claude:opus", 2), ("claude:haiku", 3), ("agy:gemini", 4)]));
    let same = [bucket("2026-11-01", "same", 10), agy(bucket("2026-11-01", "same", 10))];
    assert_eq!(slots(&same), named(&[("agy:same", 1), ("claude:same", 2)]));
}

#[test]
fn 기간에_쓴_모델만_자리_차례로_서고_자리가_없는_모델은_맨_뒤의_그_밖으로_모인다() {
    let value = summary(&series_buckets());
    let series: Vec<(&str, &str, i64)> = value.series.iter().map(|entry| (entry.id.as_str(), entry.label.as_str(), entry.slot)).collect();
    assert_eq!(series, [("claude:fable", "fable", 1), ("claude:haiku", "haiku", 3), ("(other)", "그 밖", 0)]);
    let day = |date: &str| value.days.iter().find(|day| day.date == date).unwrap();
    assert_eq!(day("2026-11-25").values, [100, 900, 0]);
    assert_eq!(day("2026-11-26").values, [0, 0, 80]);
    assert_eq!(day("2026-11-26").total, 80);
    let rows: Vec<_> = value.models.iter().map(|row| (row.label.as_str(), row.detail.as_deref().unwrap(), row.slot.unwrap(), row.total)).collect();
    assert_eq!(rows, [("haiku", "Claude", 3, 900), ("fable", "Claude", 1, 100), ("flash", "Antigravity", 0, 50), ("mini", "Claude", 0, 30)]);
    assert!((value.models[0].share.0 - 900.0 / 1080.0).abs() < 0.005);
}

#[test]
fn worktree_는_레포로_평가_임시_폴더는_한_줄로_모으고_홈은_물결로_줄인다() {
    let fable = |total: i64| bucket("2026-11-27", "fable", total);
    let value = summary(&[
        fable(100),
        at(&format!("{HOME}/app/.claude/worktrees/fix-login"), fable(200)),
        at(&format!("{HOME}/app/.claude/worktrees/fix-login/server"), fable(50)),
        at("/private/var/folders/ab/cd/T/eval-1", fable(40)),
        at("/var/folders/ab/cd/T/eval-2", fable(30)),
        at("", agy(bucket("2026-11-27", "gemini", 20))),
        at("/opt/tool", fable(10)),
    ]);
    let rows: Vec<_> = value.projects.iter().map(|row| (row.label.as_str(), row.detail.as_deref().unwrap(), row.total)).collect();
    assert_eq!(
        rows,
        [("app", "~/app", 350), ("임시 폴더", "평가·임시 실행", 70), ("폴더 정보 없음", "기록이 폴더를 알리지 않습니다", 20), ("tool", "/opt/tool", 10),]
    );
}

#[test]
fn 폴더가_많으면_여덟_줄_뒤를_그_밖_한_줄로_접는다_한_줄만_넘치면_접지_않는다() {
    let folders =
        |count: i64| -> Vec<AgentBucket> { (0..count).map(|index| at(&format!("/work/p{index}"), bucket("2026-11-27", "fable", 1000 - index))).collect() };
    assert_eq!(labels(&summary(&folders(9)).projects), ["p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8"]);
    let folded = summary(&folders(11)).projects;
    assert_eq!(labels(&folded), ["p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "그 밖 3곳"]);
    let last = folded.last().unwrap();
    assert_eq!((last.id.as_str(), last.total, last.responses), ("(other)", 992 + 991 + 990, 3));
    assert!((folded.iter().map(|row| row.share.0).sum::<f64>() - 1.0).abs() < 0.005);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenBucket {
    agent: String,
    #[serde(flatten)]
    bucket: LedgerBucket,
}

#[derive(Deserialize)]
struct GoldenCase {
    range: UsageRange,
    now: String,
    value: Value,
}

#[derive(Deserialize)]
struct Golden {
    buckets: Vec<GoldenBucket>,
    cases: Vec<GoldenCase>,
}

#[test]
fn 합계가_원본과_글자까지_같다() {
    korean();
    let Golden { buckets, cases } = serde_json::from_str(include_str!("golden/tokens.json")).unwrap();
    let buckets: Vec<AgentBucket> = buckets.into_iter().map(|row| AgentBucket { agent: row.agent, bucket: row.bucket }).collect();
    assert!(!cases.is_empty());
    for GoldenCase { range, now, value } in cases {
        let wall: Vec<i64> = now.split(' ').map(|part| part.parse().unwrap()).collect();
        let now = local(wall[0], wall[1], wall[2], wall[3], wall[4]);
        let made = token_summary(&TokenSummaryInput { buckets: &buckets, range, now, home: HOME, agent_label: &|agent| format!("<{agent}>") });
        assert_eq!(json::parse(&json::stringify(&made)).unwrap(), value, "{range:?} {wall:?}");
    }
}
