mod sources;

use sources::{lines, rust, sheets, theme};

const SWITCH: &str = "var(--loop-play-state";

#[test]
fn 이_앱의_끝없는_애니메이션은_스위치를_단다() {
    let endless = jskit::re!(r"animation[^;{}]*\binfinite\b");
    let sheets = sheets();
    assert!(!sheets.is_empty());
    let missing = sheets.iter().flat_map(|path| lines(path, |line| endless.is_match(line).unwrap() && !line.contains(SWITCH))).collect::<Vec<_>>();
    assert_eq!(missing, [""; 0]);
}

#[test]
fn 도는_애니메이션_토큰도_스위치를_단다() {
    let token = jskit::re!(r"^\s*--animate-[\w-]+:.*\binfinite\b");
    let looping = lines(&theme("tokens.css"), |line| token.is_match(line).unwrap());
    assert!(!looping.is_empty());
    assert_eq!(looping.into_iter().filter(|line| !line.contains(SWITCH)).collect::<Vec<_>>(), [""; 0]);
}

#[test]
fn 화면_코드의_클래스로_끝없는_애니메이션을_짓지_않는다() {
    let inline = jskit::re!(r"animate-\[[^\]]*infinite");
    let sources = rust();
    assert!(sources.len() > 50);
    let found = sources.iter().flat_map(|path| lines(path, |line| inline.is_match(line).unwrap())).collect::<Vec<_>>();
    assert_eq!(found, [""; 0]);
}
