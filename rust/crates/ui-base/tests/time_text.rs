use shared_base::locales::{UI_CATALOGS, load_catalogs};
use shared_base::{Locale, scoped_locale};
use ui_base::{bare_time_text, day_time_text, elapsed_text, full_day_text, long_day_time_text, relative_time_at, seconds_time_text, time_text};

fn local(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> i64 {
    jskit::time::from_local(year as _, month as _, day as _, hour as _, minute as _, second as _).unwrap()
}

fn korean<T>(run: impl FnOnce() -> T) -> T {
    load_catalogs(&[Locale::Ko], UI_CATALOGS).unwrap();
    let _scope = scoped_locale(Locale::Ko);
    run()
}

#[test]
fn 시각의_꼴_iso_문자열과_epoch_ms_가_같은_글이_된다() {
    korean(|| {
        let at = local(2026, 10, 6, 15, 4, 5);
        assert_eq!(time_text(jskit::time::iso(at)), time_text(at));
        assert_eq!(time_text(at as f64), time_text(at));
    });
}

#[test]
fn 시각의_꼴_꼴마다_한_가지_글() {
    korean(|| {
        let at = local(2026, 10, 6, 15, 4, 5);
        assert_eq!(time_text(at), "오후 3:04");
        assert_eq!(bare_time_text(at), "3:04");
        assert_eq!(day_time_text(at), "10. 6. 오후 3:04");
        assert_eq!(long_day_time_text(at), "10월 6일 오후 3:04");
        assert_eq!(seconds_time_text(at), "15:04:05");
        assert_eq!(full_day_text(at), "10월 6일 화요일");
    });
}

#[test]
fn elapsed_text_1분_미만은_초만_그_이상은_분_초() {
    korean(|| {
        assert_eq!(elapsed_text("2026-10-01T00:00:00Z", "2026-10-01T00:00:59Z"), "59초");
        assert_eq!(elapsed_text("2026-10-01T00:00:00Z", "2026-10-01T00:02:05Z"), "2분 5초");
        assert_eq!(elapsed_text(0, 42_900), "42초");
        assert_eq!(elapsed_text(0, 192_000), "3분 12초");
    });
}

#[test]
fn elapsed_text_끝이_시작보다_앞서면_0초() {
    korean(|| {
        assert_eq!(elapsed_text("2026-10-01T00:00:10Z", "2026-10-01T00:00:00Z"), "0초");
        assert_eq!(elapsed_text(10, 0), "0초");
    });
}

#[test]
fn relative_time_가까우면_상대_시각_한_달이_넘으면_날짜() {
    korean(|| {
        let now = local(2026, 10, 6, 12, 0, 0);
        assert_eq!(relative_time_at(now - 30_000, now), "방금");
        assert_eq!(relative_time_at(now - 3 * 60_000, now), "3분 전");
        assert_eq!(relative_time_at(now - 2 * 3_600_000, now), "2시간 전");
        assert_eq!(relative_time_at(now - 86_400_000, now), "어제");
        assert_eq!(relative_time_at(local(2026, 8, 3, 12, 0, 0), now), "2026년 8월 3일");
    });
}
