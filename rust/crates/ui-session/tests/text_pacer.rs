use jskit::text;
use ui_session::text_pacer::{PACE, PaceStep, pace_step};

fn words(count: usize) -> String {
    (0..count).map(|index| format!("낱말{index}")).collect::<Vec<_>>().join(" ")
}

#[test]
fn 스물두_자_남짓을_낱말_경계에서_끊고_밀린_글이_550ms_안에_나오게_간격을_고른다() {
    let full = words(40);
    let step = pace_step(&full, 0);
    assert!(step.end >= PACE.step_chars);
    assert_eq!(text::unit(&full, step.end), Some(0x20));
    assert!((step.wait - PACE.target_lag_ms * PACE.step_chars as f64 / text::len(&full) as f64).abs() < 0.000_005);
}

#[test]
fn 간격은_25에서_150ms_사이다() {
    assert_eq!(pace_step("짧은 글", 0).wait, PACE.max_step_ms);
    assert_eq!(pace_step(&words(400), 0).wait, PACE.min_step_ms);
}

#[test]
fn 가장_짧은_간격으로도_못_따라가면_한_걸음을_키운다() {
    let full = words(400);
    assert!(pace_step(&full, 0).end as f64 >= (text::len(&full) as f64 * PACE.min_step_ms / PACE.target_lag_ms).ceil());
}

#[test]
fn 아직_덜_온_낱말은_앞_낱말_끝까지만_낸다_긴_덩어리는_가운데서_끊는다() {
    let done = "가나다라마바사아자차카타파하 가나다라마바사아자차카타파하 다음";
    assert_eq!(pace_step(done, 0).end, text::units_at(done, done.rfind(' ').unwrap()));
    let partial = "가나다 라마바사아자차카타파하가나다라마바사아자";
    assert_eq!(pace_step(partial, 0).end, 4);
    let token = "a".repeat(120);
    assert_eq!(pace_step(&token, 0).end, PACE.step_chars);
}

#[test]
fn 남은_것이_없으면_그대로_이모지의_앞_반쪽에서_끊지_않는다() {
    assert_eq!(pace_step("끝", 1), PaceStep { end: 1, wait: 0.0 });
    let emoji = format!("{}😀{}", "a".repeat(PACE.step_chars - 1), "b".repeat(100));
    assert_eq!(pace_step(&emoji, 0).end, PACE.step_chars + 1);
}
