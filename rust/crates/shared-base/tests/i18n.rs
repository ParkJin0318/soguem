use std::collections::HashMap;

use jskit::intl::{DateOptions, Style};
use shared_base::i18n::format;
use shared_base::*;

fn register() {
    let texts = [
        ("i18n-test|Open", "열기(시험)"),
        ("i18n-test|Save {name}", "{name} 저장(시험)"),
        ("i18n-test|{from} to {until}", "{from} 부터 {until} 까지(시험)"),
        ("i18n-test|{count, plural, one {# file} other {# files}}", "파일 {count}개(시험)"),
    ];
    register_catalog(Locale::Ko, texts.iter().map(|(key, text)| (key.to_string(), text.to_string())).collect::<HashMap<_, _>>());
}

fn with<T>(locale: Locale, call: impl FnOnce() -> T) -> T {
    register();
    let _scope = scoped_locale(locale);
    call()
}

#[test]
fn 영어는_원문_그대로_한국어는_카탈로그_글을_내고_intl_태그도_따라간다() {
    with(Locale::En, || {
        assert_eq!(tc!("i18n-test", "Open"), "Open");
        assert_eq!(intl_locale(), "en-US");
    });
    with(Locale::Ko, || {
        assert_eq!(tc!("i18n-test", "Open"), "열기(시험)");
        assert_eq!(intl_locale(), "ko-KR");
    });
}

#[test]
fn 카탈로그에_없는_글은_영어_원문으로_돌아간다() {
    assert_eq!(with(Locale::Ko, || t!("A sentence no catalog has {n}", n = 3)), "A sentence no catalog has 3");
}

#[test]
fn 문맥은_같은_영어를_다른_열쇠로_가른다() {
    assert_eq!(message_key(None, "Open"), "Open");
    assert_eq!(message_key(Some("i18n-test"), "Open"), "i18n-test|Open");
}

#[test]
fn 자리표시자는_언어마다_다른_자리에_들어간다() {
    let save = || tc!("i18n-test", "Save {name}", name = "a.txt");
    assert_eq!(with(Locale::En, save), "Save a.txt");
    assert_eq!(with(Locale::Ko, save), "a.txt 저장(시험)");
}

#[test]
fn 복수형은_언어의_규칙으로_고르고_한국어는_한_꼴이다() {
    let files = |count: i64| tc!("i18n-test", "{count, plural, one {# file} other {# files}}", count = count);
    assert_eq!(with(Locale::En, || files(1)), "1 file");
    assert_eq!(with(Locale::En, || files(3)), "3 files");
    assert_eq!(with(Locale::Ko, || files(1)), "파일 1개(시험)");
}

#[test]
fn 서수와_정확한_값_선택은_영어_규칙을_따른다() {
    let ordinal = |n: i64| format("{n, selectordinal, =1 {first} one {#st} two {#nd} few {#rd} other {#th}}", &[("n", n.into())], "en-US");
    assert_eq!(ordinal(1), "first");
    assert_eq!(ordinal(21), "21st");
    assert_eq!(ordinal(22), "22nd");
    assert_eq!(ordinal(13), "13th");
}

#[test]
fn 모르는_자리표시자와_짝이_맞지_않는_중괄호는_글자_그대로_둔다() {
    assert_eq!(format("{known} {unknown}", &[("known", "a".into())], "en-US"), "a {unknown}");
    assert_eq!(format("{ not a placeholder }", &[], "en-US"), "{ not a placeholder }");
    assert_eq!(format("{n, plural, one {#", &[("n", 1.into())], "en-US"), "{n, plural, one {#");
}

#[test]
fn t_parts_는_번역_글을_자리마다_잘라_글자가_아닌_값을_사이에_끼운다() {
    let message = Message { message: "{from} to {until}", context: Some("i18n-test") };
    let parts = || t_parts(message, &[("from", 1), ("until", 2)]);
    let text = |text: &str| MessagePart::Text(text.to_owned());
    assert_eq!(with(Locale::En, parts), [MessagePart::Slot(1), text(" to "), MessagePart::Slot(2)]);
    assert_eq!(with(Locale::Ko, parts), [MessagePart::Slot(1), text(" 부터 "), MessagePart::Slot(2), text(" 까지(시험)")]);
}

#[test]
fn 날짜_서식은_지금_언어의_intl_로_만든다() {
    let options = DateOptions { month: Some(Style::Short), day: Some(Style::Numeric), time_zone: Some(jiff::tz::TimeZone::UTC), ..DateOptions::default() };
    let day = jskit::time::parse("2026-03-05T00:00:00Z").unwrap();
    assert_eq!(with(Locale::En, || date_formatter(&options, day)), "Mar 5");
    assert_eq!(with(Locale::Ko, || date_formatter(&options, day)), "3월 5일");
}

#[test]
fn 모르는_값은_언어가_아니다() {
    assert!(is_locale("en"));
    assert!(is_locale("ko"));
    assert!(!is_locale("ja"));
}

#[test]
fn 같은_명세가_언어를_바꾸면_다른_이름을_낸다() {
    load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
    let sessions = find_module("sessions").unwrap();
    let groups = || SECTION_GROUPS.iter().map(|group| group.title()).collect::<Vec<_>>();
    with(Locale::En, || {
        assert_eq!(sessions.title(), "Sessions");
        assert_eq!(groups(), ["Development", "Tools"]);
    });
    with(Locale::Ko, || {
        assert_eq!(sessions.title(), "세션");
        assert_eq!(groups(), ["개발", "도구"]);
    });
}

#[test]
fn 전역_언어는_모든_스레드가_보고_한정_언어는_그_자리에서만_앞선다() {
    register();
    set_locale(Locale::Ko);
    assert_eq!(std::thread::spawn(|| tc!("i18n-test", "Open")).join().unwrap(), "열기(시험)");
    {
        let _outer = scoped_locale(Locale::En);
        assert_eq!(current_locale(), Locale::En);
        {
            let _inner = scoped_locale(Locale::Ko);
            assert_eq!(current_locale(), Locale::Ko);
        }
        assert_eq!(current_locale(), Locale::En);
    }
    assert_eq!(current_locale(), Locale::Ko);
    set_locale(DEFAULT_LOCALE);
}
