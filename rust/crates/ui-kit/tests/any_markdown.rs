mod support;

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use support::korean;
use ui_kit::Markdown;

const ROUNDS: u64 = 1_500;
const PIECES: &str = "가¦힣¦한글 문장¦👩‍👩‍👧‍👦¦🇰🇷¦e\u{301}¦\u{200b}¦\u{a0}¦\u{2028}¦\0¦𝒳¦İ¦a¦Z¦42¦ ¦  ¦\n¦\r\n¦\t¦\n\n¦`¦```¦```ts\n¦~~~¦*¦**¦_¦~¦~~¦[¦]¦(¦)¦](¦\
    [^1]¦[^1]: ¦[^가]¦\n\n[^가]: 각주\n¦|¦|-|-|\n¦| 가 | 나 |\n¦![¦<¦>¦</¦<br>¦<b>¦</b>¦<a href=\"¦<details>¦<style>¦<script>¦<!--¦-->¦&¦&amp;¦&#¦;¦\"¦\\¦/¦//¦\
    http://¦https://¦www.¦www.가나.com¦https://가나.com/다_라¦mailto:¦xmpp:¦ftp://¦@¦a@b.co¦.¦,¦:¦#¦# ¦- ¦1. ¦- [ ] ¦- [x] ¦> ¦---\n¦===¦$¦%ED%95¦~/¦./a/b.rs¦\
    [가]: https://a.b\n¦[가]¦    ";

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % sides as u64) as usize
    }

    fn text(&mut self, pieces: &[&str], most: usize) -> String {
        let count = self.roll(most + 1);
        (0..count).map(|_| pieces[self.roll(pieces.len())]).collect()
    }
}

type Shown = Rc<RefCell<(String, bool)>>;

fn page(shown: Shown) -> Element {
    let (source, fade_in) = shown.borrow().clone();
    rsx! { Markdown { source, fade_in } }
}

fn drawn_in_turn(sources: &[(String, bool)]) {
    let shown: Shown = Rc::default();
    let mut dom = VirtualDom::new_with_props(page, shown.clone());
    dom.rebuild_in_place();
    for source in sources {
        shown.replace(source.clone());
        dom.mark_dirty(ScopeId::APP);
        dom.render_immediate(&mut NoOpMutations);
        assert!(source.0.trim().is_empty() || dioxus_ssr::render(&dom).contains("markdown"));
    }
}

#[test]
fn 아무_마크다운이나_이어_그려도_멎지_않는다() {
    korean();
    let pieces: Vec<&str> = PIECES.split('¦').collect();
    let mut failures = Vec::new();
    for seed in 0..ROUNDS {
        let mut dice = Dice(seed);
        let mut text = String::new();
        let sources: Vec<(String, bool)> = (0..4)
            .map(|_| {
                if dice.roll(3) == 0 {
                    text.clear();
                }
                text.push_str(&dice.text(&pieces, 10));
                (text.clone(), dice.roll(2) == 0)
            })
            .collect();
        if let Err(cause) = catch_unwind(AssertUnwindSafe(|| drawn_in_turn(&sources))) {
            let cause = cause.downcast_ref::<String>().cloned().or_else(|| cause.downcast_ref::<&str>().map(|text| (*text).to_owned()));
            failures.push((seed, cause.unwrap_or_default(), sources));
        }
    }
    assert!(failures.is_empty(), "{} {:#?}", failures.len(), &failures[..failures.len().min(5)]);
}
