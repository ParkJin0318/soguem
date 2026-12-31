mod workspace;

use jskit::time;
use server_session::{PromptActivity, activity_stats};
use shared_session::{CardMeter, CardRow, CardSection, CommandCard, ConversationContent, ConversationItem, card_text, last_reply_text, new_conversation_item};
use workspace::korean;

fn at(year: i64, month: i64, day: i64, hour: i64) -> i64 {
    time::from_local(year, month, day, hour, 0, 0).unwrap()
}

fn now() -> i64 {
    at(2026, 11, 26, 15)
}

fn row(label: &str, value: &str) -> CardRow {
    CardRow { label: label.into(), value: value.into(), ..Default::default() }
}

#[test]
fn 활동은_26주를_일요일부터_오늘까지_날마다_세고_농도를_다섯_단계로_나눈다() {
    korean();
    let sent = |timestamp: i64, project: &str, session_id: Option<&str>| PromptActivity {
        timestamp,
        project: Some(project.into()),
        session_id: session_id.map(str::to_owned),
    };
    let entries = [
        sent(at(2026, 11, 26, 9), "/w/alpha", Some("a")),
        sent(at(2026, 11, 26, 10), "/w/alpha", Some("a")),
        sent(at(2026, 11, 26, 11), "/w/beta", Some("b")),
        sent(at(2026, 11, 26, 12), "/w/beta", Some("b")),
        sent(at(2026, 11, 25, 12), "/w/alpha", Some("c")),
        sent(at(2026, 5, 1, 12), "/w/old", None),
        sent(at(2026, 11, 27, 12), "/w/future", None),
    ];
    let stats = activity_stats(&entries, now());
    let days = &stats.heatmap.days;
    let date: Vec<i64> = days[0].date.split('-').map(|part| part.parse().unwrap()).collect();
    assert_eq!(time::here(at(date[0], date[1], date[2], 12)).weekday().to_sunday_zero_offset(), 0);
    assert_eq!(days.last().unwrap().date, "2026-11-26");
    assert_eq!(days.len(), 25 * 7 + 5);
    let latest: Vec<_> = days.iter().rev().take(3).map(|day| (day.level, day.label.as_str())).collect();
    assert_eq!(latest, [(4, "11월 26일 · 보낸 글 4개"), (1, "11월 25일 · 보낸 글 1개"), (0, "11월 24일 · 활동 없음")]);
    assert_eq!(stats.heatmap.summary, "지난 26주 · 활동한 날 2일 · 가장 활발했던 날 11월 26일");
    let rows = [
        row("보낸 글", "5개"),
        row("활동한 날", &format!("2일 / {}일", days.len())),
        row("가장 활발했던 날", "11월 26일 · 4개"),
        row("세션", "3개"),
        row("폴더", "2곳"),
    ];
    assert_eq!(stats.rows, rows);
}

#[test]
fn 활동이_없으면_줄_없이_그_한_줄만_남는다() {
    korean();
    let stats = activity_stats(&[], now());
    assert!(stats.rows.is_empty());
    assert_eq!(stats.heatmap.summary, "지난 26주 동안 활동이 없습니다.");
    assert!(stats.heatmap.days.iter().all(|day| day.level == 0));
}

#[test]
fn 카드의_글은_머리와_묶음과_막대와_줄을_차례대로_적는다() {
    korean();
    let meter = CardMeter {
        label: "주간 · 전체 모델".into(), fraction: 0.41.into(), value: "41% 사용".into(), detail: Some("12월 3일 00:00 초기화".into())
    };
    let sections = vec![
        CardSection { heading: Some("요금제 한도".into()), meters: Some(vec![meter]), ..Default::default() },
        CardSection { heading: Some("이 세션".into()), rows: Some(vec![row("비용", "$1.20")]), note: Some("안내".into()), ..Default::default() },
    ];
    let card = CommandCard { command: "/usage".into(), title: "사용량".into(), sections, ..Default::default() };
    assert_eq!(card_text(&card), "사용량\n\n요금제 한도\n주간 · 전체 모델: 41% 사용 (12월 3일 00:00 초기화)\n\n이 세션\n비용: $1.20\n안내");
}

#[test]
fn 뒤에서_n번째_답_덩어리는_사람_줄이_가른다() {
    let user = |id: &str, text: &str| new_conversation_item(id, ConversationContent::User { text: text.into() });
    let answer = |id: &str, text: &str| new_conversation_item(id, ConversationContent::Assistant { text: text.into(), is_streaming: false });
    let items = [
        user("u1", "첫 질문"),
        answer("a1", "첫 답"),
        user("u2", "둘째 질문"),
        answer("a2", "둘째 답 앞"),
        answer("a3", "둘째 답 뒤"),
        user("u3", "아직 답이 없는 질문"),
    ];
    assert_eq!(last_reply_text(&items, 1).as_deref(), Some("둘째 답 앞\n\n둘째 답 뒤"));
    assert_eq!(last_reply_text(&items, 2).as_deref(), Some("첫 답"));
    assert_eq!(last_reply_text(&items, 3), None);
    assert_eq!(last_reply_text::<ConversationItem>(&[], 1), None);
}
