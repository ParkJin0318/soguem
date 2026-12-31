use std::cell::Cell;
use std::cmp::Reverse;

use futures::FutureExt;
use jiff::ToSpan;
use jiff::civil::{Date, date};
use jskit::{Num, Value, num, time};
use shared_base::pad2;
use shared_protocol::{
    USAGE_INTENTS, USAGE_TOPIC, UsageActivityValue, UsageBreakdownValue, UsageDayValue, UsagePlanState, UsagePlanValue, UsageRange, UsageSeriesValue,
    UsageStateValue, UsageTokenCount, UsageTokensArgs, UsageTokensValue,
};
use shared_session::{CardHeatmap, CardHeatmapDay, CardMeter, CardRow};
use ui_base::{DaemonClient, answer_intents, claim_topics, fixture_scene, later};

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

const TODAY: Date = date(2026, 11, 27);
const WEEKDAYS: [&str; 7] = ["일", "월", "화", "수", "목", "금", "토"];

fn random(seed: i32) -> impl FnMut() -> f64 {
    let shifted = |value: i32, by: u32| ((value as u32) >> by) as i32;
    let mut state = seed;
    move || {
        state = state.wrapping_add(0x6d2b_79f5);
        let mut mixed = (state ^ shifted(state, 15)).wrapping_mul(1 | state);
        mixed = mixed.wrapping_add((mixed ^ shifted(mixed, 7)).wrapping_mul(61 | mixed)) ^ mixed;
        f64::from((mixed ^ shifted(mixed, 14)) as u32) / 4_294_967_296.0
    }
}

fn weekday(at: Date) -> usize {
    at.weekday().to_sunday_zero_offset() as usize
}

fn is_weekend(at: Date) -> bool {
    matches!(weekday(at), 0 | 6)
}

fn stamp(at: Date) -> String {
    format!("{}-{}-{}", at.year(), pad2(at.month()), pad2(at.day()))
}

fn month_day(at: Date) -> String {
    format!("{}월 {}일", at.month(), at.day())
}

fn day_label(at: Date) -> String {
    format!("{} ({})", month_day(at), WEEKDAYS[weekday(at)])
}

struct Model {
    id: &'static str,
    label: &'static str,
    slot: i64,
    agent: &'static str,
    scale: f64,
}

const MODELS: [Model; 5] = [
    Model { id: "claude:claude-fable-5-2", label: "claude-fable-5-2", slot: 1, agent: "Claude Code", scale: 62_000_000.0 },
    Model { id: "claude:claude-opus-5-5", label: "claude-opus-5-5", slot: 2, agent: "Claude Code", scale: 21_000_000.0 },
    Model { id: "claude:claude-haiku-5-5", label: "claude-haiku-5-5", slot: 3, agent: "Claude Code", scale: 6_000_000.0 },
    Model { id: "agy:gemini-3-pro", label: "gemini-3-pro", slot: 4, agent: "Antigravity", scale: 4_500_000.0 },
    Model { id: "agy:gemini-3-flash", label: "gemini-3-flash", slot: 0, agent: "Antigravity", scale: 900_000.0 },
];

const PROJECTS: [(&str, Option<&str>, f64); 9] = [
    ("soguem", Some("~/Documents/GitHub/soguem"), 0.46),
    ("notes", Some("~/Documents/GitHub/notes"), 0.2),
    ("mobile-app", Some("~/Documents/GitHub/mobile-app"), 0.12),
    ("dotfiles", Some("~/Documents/GitHub/dotfiles"), 0.07),
    ("blog", Some("~/Documents/GitHub/blog"), 0.05),
    ("임시 폴더", Some("평가·임시 실행"), 0.04),
    ("폴더 정보 없음", Some("기록이 폴더를 알리지 않습니다"), 0.03),
    ("playground", Some("~/Documents/GitHub/playground"), 0.02),
    ("그 밖 4곳", None, 0.01),
];

fn share_of(total: i64, share: f64) -> i64 {
    num::round(total as f64 * share) as i64
}

fn responses_of(total: f64) -> i64 {
    num::round(total / 320_000.0) as i64
}

fn split(total: i64, responses: i64) -> UsageTokenCount {
    let cache_read = share_of(total, 0.9);
    let cache_write = share_of(total, 0.06);
    let output = share_of(total, 0.012);
    UsageTokenCount { input: total - cache_read - cache_write - output, cache_read, cache_write, output, total, responses }
}

fn breakdown(count: UsageTokenCount, id: &str, label: &str, detail: Option<&str>, slot: Option<i64>, share: f64) -> UsageBreakdownValue {
    UsageBreakdownValue {
        input: count.input,
        cache_read: count.cache_read,
        cache_write: count.cache_write,
        output: count.output,
        total: count.total,
        responses: count.responses,
        id: id.to_owned(),
        label: label.to_owned(),
        detail: detail.map(str::to_owned),
        slot,
        share: Num(share),
    }
}

fn tokens(range: UsageRange, scene: &str) -> UsageTokensValue {
    let count = match range {
        UsageRange::Days7 => 7,
        UsageRange::Days30 => 30,
        UsageRange::Month => i64::from(TODAY.day()),
    };
    let dates: Vec<Date> = (0..count).map(|index| TODAY - (count - 1 - index).days()).collect();
    let range_label = format!("{} ~ {}", month_day(dates[0]), month_day(TODAY));
    if scene == "empty" {
        let days = dates.iter().map(|at| UsageDayValue { date: stamp(*at), label: day_label(*at), total: 0, values: Vec::new() }).collect();
        return UsageTokensValue { range, range_label, total: split(0, 0), series: Vec::new(), days, models: Vec::new(), projects: Vec::new() };
    }
    let models = if scene == "single" { &MODELS[..1] } else { &MODELS[..] };
    let has_others = models.iter().any(|model| model.slot == 0);
    let mut series: Vec<UsageSeriesValue> = models
        .iter()
        .filter(|model| model.slot > 0)
        .map(|model| UsageSeriesValue { id: model.id.to_owned(), label: model.label.to_owned(), slot: model.slot })
        .collect();
    if has_others {
        series.push(UsageSeriesValue { id: "(other)".to_owned(), label: "그 밖".to_owned(), slot: 0 });
    }
    let mut per_model = vec![0i64; models.len()];
    let days: Vec<UsageDayValue> = dates
        .iter()
        .map(|at| {
            let mut next = random(i32::from(at.year()) * 10_000 + (i32::from(at.month()) - 1) * 100 + i32::from(at.day()));
            let weekend = is_weekend(*at);
            let mut values = Vec::new();
            let mut others = 0;
            for (model, sum) in models.iter().zip(&mut per_model) {
                let idle = next() < if weekend { 0.45 } else { 0.08 };
                let value = if idle { 0 } else { num::round(model.scale * (0.25 + next() * if weekend { 0.5 } else { 1.0 })) as i64 };
                *sum += value;
                if model.slot > 0 { values.push(value) } else { others += value }
            }
            if has_others {
                values.push(others);
            }
            UsageDayValue { date: stamp(*at), label: day_label(*at), total: values.iter().sum(), values }
        })
        .collect();
    let sum: i64 = days.iter().map(|day| day.total).sum();
    let mut rows: Vec<UsageBreakdownValue> = models
        .iter()
        .zip(&per_model)
        .map(|(model, total)| {
            let share = if sum == 0 { 0.0 } else { *total as f64 / sum as f64 };
            breakdown(split(*total, responses_of(*total as f64)), model.id, model.label, Some(model.agent), Some(model.slot), share)
        })
        .collect();
    rows.sort_by_key(|row| Reverse(row.total));
    let projects = PROJECTS
        .iter()
        .map(|(label, detail, share)| breakdown(split(share_of(sum, *share), responses_of(sum as f64 * share)), label, label, *detail, None, *share))
        .collect();
    UsageTokensValue { range, range_label, total: split(sum, responses_of(sum as f64)), series, days, models: rows, projects }
}

fn row(label: &str, value: impl Into<String>) -> CardRow {
    CardRow { label: label.to_owned(), value: value.into(), copy: None }
}

fn activity() -> UsageActivityValue {
    let mut next = random(20_261_127);
    let start = TODAY - (weekday(TODAY) as i64 + 25 * 7).days();
    let mut active = 0;
    let days: Vec<CardHeatmapDay> = start
        .series(1.day())
        .take_while(|at| *at <= TODAY)
        .map(|at| {
            let idle = next() < if is_weekend(at) { 0.6 } else { 0.15 };
            let count = if idle { 0 } else { (next() * 48.0).ceil() as i64 };
            if count == 0 {
                return CardHeatmapDay { date: stamp(at), level: 0, label: format!("{} · 활동 없음", month_day(at)) };
            }
            active += 1;
            CardHeatmapDay { date: stamp(at), level: ((count + 11) / 12).min(4), label: format!("{} · 보낸 글 {count}개", month_day(at)) }
        })
        .collect();
    let rows = vec![
        row("보낸 글", "3,412개"),
        row("활동한 날", format!("{active}일 / {}일", days.len())),
        row("가장 활발했던 날", "11월 18일 · 48개"),
        row("세션", "286개"),
        row("폴더", "9곳"),
    ];
    UsageActivityValue {
        heatmap: CardHeatmap { summary: format!("지난 26주 · 활동한 날 {active}일 · 가장 활발했던 날 11월 18일"), days, first_weekday: 0 },
        rows,
    }
}

fn meter(label: &str, fraction: f64, value: &str, detail: &str) -> CardMeter {
    CardMeter { label: label.to_owned(), fraction: Num(fraction), value: value.to_owned(), detail: Some(detail.to_owned()) }
}

fn plan(agent: &str, label: &str, state: UsagePlanState, meters: Vec<CardMeter>) -> UsagePlanValue {
    UsagePlanValue { agent: agent.to_owned(), label: label.to_owned(), state, subscription: None, meters, note: None, fetched_at: None }
}

const SCANNED_AT: &str = "2026-11-27T02:10:00.000Z";

fn state_of(scene: &str) -> UsageStateValue {
    if scene == "loading" {
        return UsageStateValue {
            plans: vec![plan("claude", "Claude Code", UsagePlanState::Loading, Vec::new()), plan("agy", "Antigravity", UsagePlanState::Loading, Vec::new())],
            scanning: true,
            scanned_at: None,
            scan_error: None,
            activity: None,
        };
    }
    if scene == "empty" {
        let failed = UsagePlanValue {
            note: Some("요금제 한도를 가져오지 못했습니다 · 요금제 한도 조회 시간이 지났습니다.".to_owned()),
            ..plan("claude", "Claude Code", UsagePlanState::Failed, Vec::new())
        };
        return UsageStateValue {
            plans: vec![failed],
            scanning: false,
            scanned_at: Some(SCANNED_AT.to_owned()),
            scan_error: Some("기록 1개를 읽지 못했습니다 · EACCES: permission denied".to_owned()),
            activity: None,
        };
    }
    let fetched_at = Some(time::iso(time::now_ms() - 40_000));
    let claude = vec![
        meter("5시간 한도", 0.41, "41% 사용", "11월 27일 15:00 초기화"),
        meter("주간 · 전체 모델", 0.78, "78% 사용", "12월 2일 07:59 초기화"),
        meter("주간 · Opus", 0.93, "93% 사용", "12월 2일 07:59 초기화"),
    ];
    let agy = vec![
        meter("5시간 한도 · Gemini Models", 0.12, "12% 사용", "11월 27일 16:20 초기화"),
        meter("주간 · Gemini Models", 0.3, "30% 사용", "12월 1일 09:00 초기화"),
    ];
    UsageStateValue {
        plans: vec![
            UsagePlanValue {
                subscription: Some("Claude Max".to_owned()),
                fetched_at: fetched_at.clone(),
                ..plan("claude", "Claude Code", UsagePlanState::Ready, claude)
            },
            UsagePlanValue { fetched_at, ..plan("agy", "Antigravity", UsagePlanState::Ready, agy) },
        ],
        scanning: false,
        scanned_at: Some(SCANNED_AT.to_owned()),
        scan_error: None,
        activity: Some(activity()),
    }
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    let scene = fixture_scene("overview");
    claim_topics(client, |topic| topic == USAGE_TOPIC).state(USAGE_TOPIC, state_of(&scene));
    answer_intents(client, move |name, args| {
        if name == USAGE_INTENTS.refresh {
            return Some(later(Ok(Value::Null), 300).boxed_local());
        }
        if name == USAGE_INTENTS.tokens {
            let range = serde_json::from_value::<UsageTokensArgs>(args.clone()).map_or(UsageRange::Days7, |args| args.range);
            return Some(later(Ok(jskit::json::to_value(tokens(range, &scene))), 120).boxed_local());
        }
        None
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &str = include_str!("../tests/golden/fixture.json");

    #[test]
    fn 고정_화면의_값이_원본과_같다() {
        let golden: Value = serde_json::from_str(GOLDEN).unwrap();
        for (key, expected) in golden["tokens"].as_object().unwrap() {
            let (range, scene) = key.split_once(' ').unwrap();
            let range = shared_protocol::USAGE_RANGES.iter().find(|known| known.as_str() == range).unwrap();
            assert!(jskit::json::equals(&jskit::json::to_value(tokens(*range, scene)), expected), "{key}");
        }
        for (scene, expected) in golden["states"].as_object().unwrap() {
            let mut state = state_of(scene);
            for plan in &mut state.plans {
                plan.fetched_at = plan.fetched_at.take().map(|_| "now".to_owned());
            }
            assert!(jskit::json::equals(&jskit::json::to_value(state), expected), "{scene}");
        }
    }
}
