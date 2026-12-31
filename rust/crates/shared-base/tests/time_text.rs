use serde_json::json;
use shared_base::*;

fn local() -> i64 {
    jskit::time::from_local(2026, 10, 5, 9, 7, 30).unwrap()
}

#[test]
fn 두_자리_채우기와_시각() {
    assert_eq!(pad2(7), "07");
    assert_eq!(pad2(12), "12");
    assert_eq!(hour_minute(9, 7), "09:07");
}

#[test]
fn 날짜_분_스탬프와_몇_월_며칠() {
    load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
    let _scope = scoped_locale(Locale::Ko);
    assert_eq!(local_day_stamp(local()), "2026-10-05");
    assert_eq!(local_minute_stamp(local()), "2026-10-05 09:07");
    assert_eq!(local_day_time(local()), "10월 5일 09:07");
}

#[test]
fn 한_시간_미만은_분초_넘으면_시분초() {
    assert_eq!(timer_text(0.0), "00:00");
    assert_eq!(timer_text(187.9), "03:07");
    assert_eq!(timer_text(3787.0), "1:03:07");
    assert_eq!(timer_text(-5.0), "00:00");
    assert_eq!(timer_text(f64::NAN), "00:00");
}

#[test]
fn 시계_꼴은_분을_채우지_않고_한_시간부터_시를_붙인다() {
    assert_eq!(clock_text(0.0), "0:00");
    assert_eq!(clock_text(187.9), "3:07");
    assert_eq!(clock_text(754.0), "12:34");
    assert_eq!(clock_text(3787.0), "1:03:07");
    assert_eq!(clock_text(-5.0), "0:00");
}

#[test]
fn 한_시간을_넘겨도_분으로_센다() {
    assert_eq!(minute_second(187.9), "03:07");
    assert_eq!(minute_second(3776.0), "62:56");
    assert_eq!(minute_second(-1.0), "00:00");
}

fn seconds(text: &str) -> Option<String> {
    parse_iso_seconds(&json!(text))
}

#[test]
fn z_와_오프셋_표기_셋을_utc_초_단위로_맞춘다() {
    for text in ["2026-08-01T03:00:00Z", "2026-08-01T12:00:00+09:00", "2026-08-01T12:00:00+0900", "2026-08-01T12:00:00+09", "2026-07-31T22:30:00-04:30"] {
        assert_eq!(seconds(text).as_deref(), Some("2026-08-01T03:00:00Z"));
    }
}

#[test]
fn 스물네_시는_다음_날_영시_없는_날짜는_다음_달로_넘어간다() {
    assert_eq!(seconds("2026-08-01T24:00:00Z").as_deref(), Some("2026-08-02T00:00:00Z"));
    assert_eq!(seconds("2026-02-31T00:00:00Z").as_deref(), Some("2026-03-03T00:00:00Z"));
}

#[test]
fn 앞의_공백과_뒤에_붙은_글자는_무시한다() {
    assert_eq!(seconds("  2026-08-01T03:00:00Z (edited)").as_deref(), Some("2026-08-01T03:00:00Z"));
}

#[test]
fn 소수_초_시간대_없는_값_범위_밖_문자열이_아닌_값은_없다() {
    for text in ["2026-08-01T03:00:00.123Z", "2026-08-01T03:00:00", "2026-13-01T03:00:00Z", "2026-08-01T03:60:00Z", "9999-12-31T23:59:59-01:00"] {
        assert_eq!(seconds(text), None, "{text}");
    }
    assert_eq!(parse_iso_seconds(&json!(1_786_000_000)), None);
    assert_eq!(parse_iso_seconds(&json!(null)), None);
}
