use jskit::Result;
use server_host::pick_by_id;

const IDS: [&str; 4] = ["1A2B3C4D-0000-4000-8000-000000000001", "1A2B9999-0000-4000-8000-000000000002", "gh-ABC-12", "gh-ABC-123"];

fn pick(input: &str) -> Result<&'static str> {
    pick_by_id(&IDS, input, |id| id, "할일").copied()
}

#[track_caller]
fn throws<T: std::fmt::Debug>(picked: Result<T>, text: &str) {
    let error = picked.unwrap_err().message();
    assert!(error.contains(text), "{error}");
}

#[test]
fn 전체_id_가_맞으면_앞부분이_겹치는_것이_있어도_그것이다() {
    assert_eq!(pick("gh-ABC-12").unwrap(), "gh-ABC-12");
}

#[test]
fn 앞부분은_대소문자를_무시하고_하나만_맞을_때_받는다() {
    assert_eq!(pick("1a2b3c4d").unwrap(), IDS[0]);
    assert_eq!(pick(" 1A2B9 ").unwrap(), IDS[1]);
}

#[test]
fn 여럿_맞으면_맞은_것을_보이고_더_길게_적으라고_한다() {
    throws(pick("1A2B"), &format!("할일 id 가 2개 맞습니다: {}, {} — 더 길게 적어 주십시오", IDS[0], IDS[1]));
}

#[test]
fn _4자보다_짧은_앞부분은_하나만_맞아도_받지_않는다() {
    throws(pick("jir"), "없는 할일 id 입니다: jir");
    throws(pick_by_id(&["ABCDEF"], "AB", |id| id, "미팅"), "없는 미팅 id 입니다: AB");
}

#[test]
fn 맞는_것이_없으면_없는_id_라고_한다() {
    throws(pick("FFFFFFFF"), "없는 할일 id 입니다: FFFFFFFF");
}
