use std::rc::Rc;

use jskit::{Num, Result, re, regex::RegexExt, text};

use crate::app::client::{call_app, reply_of};
use crate::app::protocol::{APP_OPERATIONS, AppCalendarEvent, AppCalendarEvents, AppCalendarState, CalendarEventsArgs};
use crate::core::command::{CommandDef, Ctx, FlagSpec, NamespaceDef};
use crate::core::errors::{usage_error, wt_error};
use crate::core::output::{Renderable, emit, note};

fn event_line(event: &AppCalendarEvent) -> String {
    let marks: Vec<&str> = [(event.is_tentative, "미정"), (event.is_recurring, "반복")].into_iter().filter_map(|(on, mark)| on.then_some(mark)).collect();
    let marks = if marks.is_empty() { String::new() } else { format!(" ({})", marks.join("·")) };
    let location = event.location.as_deref().filter(|location| !location.is_empty()).map(|location| format!(" · {location}")).unwrap_or_default();
    format!("  {} {}{location}{marks}", text::pad_end(&event.time_label, 11, ' '), event.title)
}

fn by_date(events: &[AppCalendarEvent]) -> String {
    if events.is_empty() {
        return "일정이 없습니다.".to_owned();
    }
    let mut lines = Vec::new();
    let mut date = "";
    for event in events {
        if event.date != date {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            date = &event.date;
            lines.push(date.to_owned());
        }
        lines.push(event_line(event));
        if let Some(url) = event.meeting_url.as_ref().filter(|url| !url.is_empty()) {
            lines.push(format!("  {} {url}", " ".repeat(11)));
        }
    }
    lines.join("\n")
}

async fn fetch_events(ctx: &Ctx, args: CalendarEventsArgs) -> Result<()> {
    let data = call_app(APP_OPERATIONS.calendar_events, &args).await?;
    let value: AppCalendarEvents = reply_of(&data)?;
    match value.state {
        AppCalendarState::Unconfigured => return Err(wt_error("앱에 일정 피드가 없습니다.", Some("앱 설정에 캘린더 ICS 주소를 넣으세요."))),
        AppCalendarState::Failed => return Err(wt_error(value.message.as_deref().unwrap_or("일정을 불러오지 못했습니다."), None)),
        AppCalendarState::Loading => note("앱이 아직 일정을 받는 중입니다. 잠시 뒤 다시 실행하세요.", &ctx.out),
        AppCalendarState::Ready => {
            if let Some(message) = value.message.as_ref().filter(|message| !message.is_empty()) {
                note(&format!("{message} 직전에 받은 일정입니다."), &ctx.out);
            }
        }
    }
    emit(Renderable::new("calendar", data, |d: &AppCalendarEvents| by_date(&d.events)).summary(|d| format!("일정 {}개", d.events.len())), &ctx.out)
}

fn today() -> CommandDef {
    CommandDef::new("today", "오늘 일정을 보여 준다", "soguem calendar today", |ctx: Rc<Ctx>| async move {
        fetch_events(&ctx, CalendarEventsArgs { from: None, days: Some(Num::from(1.0)) }).await
    })
    .examples(&["soguem calendar today", "soguem calendar today --format json"])
}

fn list() -> CommandDef {
    CommandDef::new(
        "list",
        "날짜 구간의 일정을 보여 준다 (기본: 오늘부터 7일)",
        "soguem calendar list [--from YYYY-MM-DD] [--days 7]",
        |ctx: Rc<Ctx>| async move {
            let from = ctx.flags.str("from")?;
            if let Some(from) = from.as_ref().filter(|from| !re!(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}$").test(from)) {
                return Err(usage_error(&format!("--from 은 YYYY-MM-DD 입니다: {from}"), None));
            }
            let days = ctx.flags.num("days")?.unwrap_or(7.0);
            if days.fract() != 0.0 || !(1.0..=62.0).contains(&days) {
                return Err(usage_error("--days 는 1~62 의 정수입니다.", None));
            }
            fetch_events(&ctx, CalendarEventsArgs { from, days: Some(Num::from(days)) }).await
        },
    )
    .details("반복 일정은 회차마다 한 줄이다. 비공개 일정은 제목이 「일정있음」으로 나온다.")
    .flags(vec![FlagSpec::string("from", "시작 날짜 YYYY-MM-DD").default_value("오늘"), FlagSpec::number("days", "날수 1~62").default_value("7")])
    .examples(&["soguem calendar list", "soguem calendar list --from 2026-10-20 --days 5"])
}

pub fn calendar_namespace() -> NamespaceDef {
    NamespaceDef {
        name: "calendar".to_owned(), summary: "soguem 앱의 일정 (읽기 전용, 앱이 떠 있어야 한다)".to_owned(), commands: vec![today(), list()]
    }
}
