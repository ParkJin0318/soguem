use shared_base::LineBuffer;

#[test]
fn 조각마다_끝난_줄만_내고_꼬리는_다음_조각과_잇는다() {
    let mut lines = LineBuffer::default();
    assert!(lines.push_str("가나").is_empty());
    assert_eq!(lines.push_str("다\n라"), ["가나다"]);
    assert_eq!(lines.push_str("\n\n마\n"), ["라", "", "마"]);
    assert_eq!(lines.rest(), "");
}

#[test]
fn 줄바꿈_없이_끝난_꼬리는_rest_가_한_번_낸다() {
    let mut lines = LineBuffer::default();
    assert_eq!(lines.push_str("a\nb"), ["a"]);
    assert_eq!(lines.rest(), "b");
    assert_eq!(lines.rest(), "");
}

#[test]
fn 바이트_조각은_글자_가운데서_잘려도_잇는다() {
    let mut lines = LineBuffer::default();
    let out: Vec<String> = "한글\n끝".bytes().flat_map(|byte| lines.push(&[byte])).collect();
    assert_eq!(out, ["한글"]);
    assert_eq!(lines.rest(), "끝");
}

#[test]
fn 캐리지_리턴은_떼지_않는다() {
    assert_eq!(LineBuffer::default().push_str("a\r\nb\n"), ["a\r", "b"]);
}
