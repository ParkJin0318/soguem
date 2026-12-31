use indexmap::IndexMap;
use shared_protocol::{ComposerInjection, PromptHistoryItem};
use shared_session::{CommandCatalog, NativeCommand};
use ui_session::composer_state::ComposerState;
use ui_session::local::{MentionRange, mention_at};
use ui_session::pastes::{expand_pastes, normalize_paste, paste_placeholder, referenced_pastes, renumber_pastes, should_collapse};
use ui_session::vim::{VimBuffer, VimEffect, VimMode, VimOptions, VimResult, VimState, new_vim_state, vim_key};

fn bodies<const N: usize>(entries: [(i64, &str); N]) -> IndexMap<i64, String> {
    entries.into_iter().map(|(id, body)| (id, body.to_owned())).collect()
}

fn injection(draft: &str) -> ComposerInjection {
    ComposerInjection { draft: draft.to_owned(), if_empty: Some(true), ..ComposerInjection::default() }
}

#[test]
fn 붙여넣기는_800자를_넘거나_줄바꿈이_셋_이상이면_접는다() {
    assert_eq!(normalize_paste("a\r\nb\rc\td"), "a\nb\nc    d");
    assert!(!should_collapse("a\nb\nc"));
    assert!(should_collapse("a\nb\nc\nd"));
    assert!(should_collapse(&"x".repeat(801)));
    assert_eq!(paste_placeholder(3, "한 줄"), "[Pasted text #3]");
    assert_eq!(paste_placeholder(4, "a\nb\nc"), "[Pasted text #4 +2 lines]");
}

#[test]
fn 보낼_때_펼치고_잃은_붙여넣기가_있으면_그_번호를_돌려준다() {
    let pastes = bodies([(1, "본문\n둘째")]);
    assert_eq!(expand_pastes("이것 [Pasted text #1 +1 lines] 봐", &pastes), Ok("이것 본문\n둘째 봐".to_owned()));
    assert_eq!(expand_pastes("[Pasted text #2]", &pastes), Err(2));
    assert_eq!(referenced_pastes("[Pasted text #1 +1 lines]", &bodies([(1, "a"), (2, "b")])), bodies([(1, "a")]));
}

#[test]
fn 이력의_붙여넣기는_이_세션의_번호로_다시_매긴다() {
    let mut next = 7;
    let renumbered = renumber_pastes("[Pasted text #1 +1 lines] 와 [Pasted text #1 +1 lines]", &bodies([(1, "a\nb")]), || {
        next += 1;
        next - 1
    });
    assert_eq!(renumbered.display, "[Pasted text #7 +1 lines] 와 [Pasted text #7 +1 lines]");
    assert_eq!(renumbered.pastes, bodies([(7, "a\nb")]));
}

#[test]
fn 캐럿_앞의_골뱅이_조각은_글_중간에서도_찾고_단어_한가운데는_아니다() {
    let mention = |start, end, query: &str| Some(MentionRange { start, end, query: query.to_owned() });
    assert_eq!(mention_at("@src/a 그리고", 6), mention(0, 6, "src/a"));
    assert_eq!(mention_at("메일 a@b", 6), None);
    assert_eq!(mention_at("@srcx", 3), None);
    assert_eq!(mention_at("끝에 @", 4), mention(3, 4, ""));
}

#[test]
fn 보관함은_넣으면_비우고_빈_입력란에서_다시_누르면_꺼낸다() {
    let composer = ComposerState::new();
    composer.edit("쓰던 글");
    assert!(composer.toggle_stash());
    assert_eq!(composer.draft(), "");
    assert!(composer.snapshot().stashed);
    composer.edit("급한 질문");
    composer.edit("");
    assert!(!composer.toggle_stash());
    assert_eq!(composer.draft(), "쓰던 글");
    assert!(!composer.restore_stash());
}

#[test]
fn 이력의_붙여넣기는_본문과_함께_오르고_가장_새_것_아래로_내려오면_쓰던_글이_돌아온다() {
    let composer = ComposerState::new();
    composer.seed_history(vec![PromptHistoryItem { display: "보낸 [Pasted text #1 +1 lines]".to_owned(), pastes: Some(bodies([(1, "a\nb")])) }]);
    composer.recall(true);
    assert_eq!(composer.draft(), "보낸 [Pasted text #1 +1 lines]");
    assert_eq!(expand_pastes(&composer.draft(), &composer.pastes()), Ok("보낸 a\nb".to_owned()));
    composer.recall(false);
    assert_eq!(composer.draft(), "");
}

#[test]
fn 비었을_때만_넣는_주입은_쓰던_글을_덮지_않는다() {
    let composer = ComposerState::new();
    composer.edit("새로 쓰는 중");
    composer.inject(injection("멈춘 프롬프트"));
    assert_eq!(composer.draft(), "새로 쓰는 중");
    composer.edit("");
    composer.inject(injection("멈춘 프롬프트"));
    assert_eq!(composer.draft(), "멈춘 프롬프트");
}

#[test]
fn 되돌린_접은_붙여넣기는_본문을_이_입력란의_번호로_받고_느낌표를_붙이면_셸_명령이_된다() {
    let body = "gh pr create \\\n  --base a \\\n  --head b \\\n  --title \"t\"";
    let composer = ComposerState::new();
    composer.set_paste(1, "이 입력란이 먼저 쥔 다른 글");
    composer.inject(ComposerInjection { pastes: Some(bodies([(1, body)])), ..injection("[Pasted text #1 +3 lines]") });
    assert_eq!(composer.draft(), "[Pasted text #2 +3 lines]");
    composer.edit(format!("!{}", composer.draft()));
    let expanded = expand_pastes(&composer.draft(), &composer.pastes());
    assert_eq!(expanded, Ok(format!("!{body}")));
    assert_eq!(CommandCatalog::native(&expanded.unwrap()), Some(NativeCommand::Shell { command: body.to_owned() }));
}

#[test]
fn 여러_줄_셸_명령은_줄바꿈과_들여쓰기를_지운_채_명령으로_읽지_않는다() {
    assert_eq!(
        CommandCatalog::native("! gh pr create \\\n  --base a \\\n  --head b\n"),
        Some(NativeCommand::Shell { command: "gh pr create \\\n  --base a \\\n  --head b".to_owned() })
    );
}

struct Typed {
    text: String,
    cursor: i64,
    state: VimState,
    last: VimResult,
}

fn typed(text: &str, cursor: i64, keys: &[&str]) -> Typed {
    let mut buffer = VimBuffer { text: text.to_owned(), cursor };
    let mut last = VimResult { state: new_vim_state(VimMode::Normal), buffer: None, selection: None, effect: None, handled: true };
    for key in keys {
        last = vim_key(&last.state, &buffer, key, VimOptions::default());
        if let Some(next) = &last.buffer {
            buffer = next.clone();
        } else if !last.handled && last.state.mode == VimMode::Insert && jskit::text::len(key) == 1 {
            let (before, after) = (jskit::text::slice(&buffer.text, 0, buffer.cursor), jskit::text::slice_from(&buffer.text, buffer.cursor));
            buffer = VimBuffer { text: format!("{before}{key}{after}"), cursor: buffer.cursor + 1 };
        }
    }
    Typed { text: buffer.text, cursor: buffer.cursor, state: last.state.clone(), last }
}

fn cursor(text: &str, at: i64, keys: &[&str]) -> i64 {
    typed(text, at, keys).cursor
}

fn text(start: &str, at: i64, keys: &[&str]) -> String {
    typed(start, at, keys).text
}

#[test]
fn 이동은_낱말과_줄_끝과_첫_글자와_찾기와_그_반복이다() {
    assert_eq!(cursor("foo bar.baz qux", 0, &["w"]), 4);
    assert_eq!(cursor("foo bar.baz qux", 4, &["W"]), 12);
    assert_eq!(cursor("foo bar.baz qux", 4, &["w"]), 7);
    assert_eq!(cursor("foo bar", 6, &["b"]), 4);
    assert_eq!(cursor("foo bar", 0, &["e"]), 2);
    assert_eq!(cursor("  foo bar", 7, &["^"]), 2);
    assert_eq!(cursor("foo bar", 0, &["$"]), 6);
    assert_eq!(cursor("a-b-c-d", 0, &["f", "-", ";", ";"]), 5);
    assert_eq!(cursor("a\nbb\nccc", 0, &["G"]), 5);
    assert_eq!(cursor("a\nbb\nccc", 6, &["g", "g"]), 0);
}

#[test]
fn 연산자는_수와_텍스트_객체를_받는다() {
    assert_eq!(text("foo bar baz", 0, &["d", "w"]), "bar baz");
    assert_eq!(text("foo bar baz", 0, &["2", "d", "w"]), "baz");
    assert_eq!(text("foo bar", 0, &["c", "w", "x", "y", "escape"]), "xy bar");
    assert_eq!(text("one\ntwo\nthree", 5, &["d", "d"]), "one\nthree");
    assert_eq!(text("say(\"hi there\")", 7, &["d", "i", "\""]), "say(\"\")");
    assert_eq!(text("f(a, b)", 3, &["d", "a", "("]), "f");
    assert_eq!(text("foo bar", 4, &["D"]), "foo ");
}

#[test]
fn 붙여_넣고_되돌리고_되풀이하고_대소문자를_바꾸고_잇는다() {
    assert_eq!(text("one\ntwo", 0, &["y", "y", "j", "p"]), "one\ntwo\none");
    assert_eq!(text("abc", 0, &["x", "u"]), "abc");
    assert_eq!(text("a b c", 0, &["x", "w", "."]), "  c");
    assert_eq!(text("abc", 0, &["~", "~"]), "ABc");
    assert_eq!(text("one\n  two", 0, &["J"]), "one two");
    assert_eq!(text("abc", 1, &["r", "z"]), "azc");
}

#[test]
fn 삽입_모드로_들어가고_나온다() {
    let opened = typed("one", 0, &["o", "x", "escape"]);
    assert_eq!(opened.text, "one\nx");
    assert_eq!(opened.state.mode, VimMode::Normal);

    let remaps: IndexMap<String, String> = [("jk".to_owned(), "<Esc>".to_owned())].into();
    let at = |now| VimOptions { remaps: Some(&remaps), now: Some(now) };
    let buffer = VimBuffer { text: "abj".to_owned(), cursor: 3 };
    let state = vim_key(&new_vim_state(VimMode::Insert), &buffer, "j", at(1_000)).state;
    let left = vim_key(&state, &buffer, "k", at(1_500));
    assert_eq!(left.state.mode, VimMode::Normal);
    assert_eq!(left.buffer.unwrap().text, "ab");
    let state = vim_key(&new_vim_state(VimMode::Insert), &buffer, "j", at(1_000)).state;
    assert!(!vim_key(&state, &buffer, "k", at(2_500)).handled);
}

#[test]
fn 고른_범위를_지우고_줄_단위로_들여_쓴다() {
    assert_eq!(text("hello world", 0, &["v", "e", "d"]), " world");
    assert_eq!(text("a\nb\nc", 0, &["V", "j", "d"]), "c");
    assert_eq!(text("a\nb", 0, &["V", "j", ">"]), "  a\n  b");
}

#[test]
fn 첫_줄과_끝_줄의_이동은_이력이고_빗금은_이력_찾기고_엔터는_보내기다() {
    let effect = |text: &str, at, key| typed(text, at, &[key]).last.effect;
    assert_eq!(effect("a\nb", 0, "k"), Some(VimEffect::HistoryPrevious));
    assert_eq!(effect("a\nb", 2, "j"), Some(VimEffect::HistoryNext));
    assert_eq!(effect("a", 0, "/"), Some(VimEffect::HistorySearch));
    assert_eq!(effect("a", 0, "enter"), Some(VimEffect::Submit));
}
