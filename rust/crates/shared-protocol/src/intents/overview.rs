use serde_json::Value;
use zodlite::{boolean, object, shape, string};

use crate::protocol::*;

fn is_date(value: &Value) -> bool {
    value.as_str().is_some_and(|text| jskit::time::parse(text).is_some())
}

intents! {
    "overview.calendar.load" => OverviewCalendarLoad(LoadArgs) -> () = object(shape! { "force": boolean().optional() }).optional();
    "overview.calendar.week" => OverviewCalendarWeek(CalendarWeekArgs) -> CalendarWeekValue = object(shape! {
        "anchor": string().refine(is_date, "Invalid input"),
    });
}
