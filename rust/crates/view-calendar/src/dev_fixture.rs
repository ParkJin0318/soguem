use std::cell::Cell;

use futures::FutureExt;
use jskit::{Value, time};
use shared_protocol::protocol::{
    CalendarDayTone, CalendarDayValue, CalendarOccurrenceValue, CalendarState, CalendarValue, CalendarWeekValue, OVERVIEW_INTENTS, OVERVIEW_TOPICS,
};
use ui_base::{DaemonClient, answer_intents, claim_topics, fixture_scene};

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

const DAY_MS: i64 = 86_400_000;

fn occurrence(day: i64, title: &str, time_label: &str) -> CalendarOccurrenceValue {
    CalendarOccurrenceValue {
        key: format!("{day}|{title}"),
        title: title.to_owned(),
        time_label: time_label.to_owned(),
        detail_time_label: format!("2026. 10. {day}. {time_label}"),
        ..Default::default()
    }
}

fn scrum(day: i64) -> CalendarOccurrenceValue {
    CalendarOccurrenceValue {
        is_recurring: true, recurrence_summary: Some("매주 월~금".to_owned()), ..occurrence(day, "팀 데일리 스크럼", "09:30~09:45")
    }
}

fn week() -> CalendarWeekValue {
    let plan = [
        (18, "일", vec![]),
        (19, "월", vec![scrum(19), occurrence(19, "주간 제품 싱크", "14:00~15:00")]),
        (20, "화", vec![scrum(20), CalendarOccurrenceValue { location: "3번 회의실".to_owned(), ..occurrence(20, "알림 설정 정리 미팅", "16:00~17:00") }]),
        (
            21,
            "수",
            vec![scrum(21), occurrence(21, "디자인 리뷰", "13:00~14:00"), CalendarOccurrenceValue { is_private: true, ..occurrence(21, "1:1", "17:30~18:00") }],
        ),
        (22, "목", vec![scrum(22), CalendarOccurrenceValue { is_tentative: true, ..occurrence(22, "QA 킥오프", "11:00~11:30") }]),
        (23, "금", vec![scrum(23)]),
        (24, "토", vec![]),
    ];
    let first = time::parse("2026-10-17T15:00:00.000Z").unwrap_or_default();
    let days = plan.into_iter().map(|(day, weekday, occurrences)| CalendarDayValue {
        date: time::iso(first + (day - 18) * DAY_MS),
        is_today: day == 21,
        day_number: day.to_string(),
        weekday_symbol: weekday.to_owned(),
        tone: match day {
            18 => CalendarDayTone::Red,
            24 => CalendarDayTone::Blue,
            _ => CalendarDayTone::Default,
        },
        holiday_name: None,
        occurrences,
    });
    CalendarWeekValue {
        range_label: "2026.10.18 – 10.24".to_owned(),
        previous_anchor: "2026-10-14T03:00:00.000Z".to_owned(),
        next_anchor: "2026-10-28T03:00:00.000Z".to_owned(),
        has_schedule: true,
        days: days.collect(),
    }
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    fixture_scene("week");
    let loaded = CalendarValue { state: CalendarState::Loaded, message: None, has_schedule: true, revision: 1 };
    claim_topics(client, |topic| topic == OVERVIEW_TOPICS.calendar).state(OVERVIEW_TOPICS.calendar, loaded);
    answer_intents(client, |name, _| {
        let reply = if name == OVERVIEW_INTENTS.calendar_week {
            jskit::json::to_value(week())
        } else if name == OVERVIEW_INTENTS.calendar_load {
            Value::Null
        } else {
            return None;
        };
        Some(async move { Ok(reply) }.boxed_local())
    });
}
