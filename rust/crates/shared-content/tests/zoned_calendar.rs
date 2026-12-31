use shared_content::*;

fn at(iso: &str) -> i64 {
    jskit::time::parse(iso).unwrap()
}

#[test]
fn utc로는_어제여도_그_시간대의_날짜로_적는다() {
    let date = at("2026-11-17T15:30:00Z");
    assert_eq!(day_stamp(date, "Asia/Seoul"), "2026-11-18");
    assert_eq!(day_stamp(date, "UTC"), "2026-11-17");
    assert_eq!(day_stamp(date, "America/Los_Angeles"), "2026-11-17");
}

#[test]
fn 한_자리_월_일을_두_자리로_채운다() {
    assert_eq!(day_stamp(at("2026-03-04T03:00:00Z"), "Asia/Seoul"), "2026-03-04");
}

#[test]
fn 자정은_그날이다() {
    assert_eq!(day_stamp(at("2026-11-17T15:00:00Z"), "Asia/Seoul"), "2026-11-18");
    assert_eq!(wall_clock(at("2026-11-17T15:00:00Z"), "Asia/Seoul").hour, 0);
}

#[test]
fn 서머타임이_자정에_시작해_자정이_없는_날은_그날의_첫_순간이다() {
    let start = date_from(WallClockInput { year: 2018, month: 11, day: 4, ..Default::default() }, "America/Sao_Paulo");
    assert_eq!(jskit::time::iso(start), "2018-11-04T03:00:00.000Z");
    assert_eq!(day_stamp(start, "America/Sao_Paulo"), "2018-11-04");
    assert_eq!(day_stamp(start - 1000, "America/Sao_Paulo"), "2018-11-03");
}

#[test]
fn 서머타임이_낮에_바뀌는_날의_자정은_바뀌기_전_오프셋이다() {
    assert_eq!(start_of_day(at("2026-03-08T20:00:00Z"), "America/Los_Angeles"), at("2026-03-08T08:00:00Z"));
    assert_eq!(start_of_day(at("2026-03-09T20:00:00Z"), "America/Los_Angeles"), at("2026-03-09T07:00:00Z"));
}
