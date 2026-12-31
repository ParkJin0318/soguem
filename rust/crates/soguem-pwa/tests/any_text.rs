use std::panic::{AssertUnwindSafe, catch_unwind};

use indexmap::IndexMap;
use serde_json::json;
use shared_base::{frontmatter, strings};
use shared_content::{calendar_event_text, ics_parser, link};
use shared_session::{
    Ansi, AttachedFile, AttachedSnippet, CodeHighlighter, CommandCatalog, LiveSessionChoices, SessionChangesParser, StreamingMarkdown, ToolCatalog, ToolDiff,
    ToolPresentation, attachments, conversation_export, file_reference, generated_ui, keybindings, preview,
};
use soguem_pwa::list_core::{ListCore, Order, Place};
use soguem_pwa::markdown::rendered_markdown;
use ui_session::vim::{VimBuffer, VimMode, VimOptions, new_vim_state, vim_key};
use ui_session::{local, pastes, text_pacer};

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

fn listed(text: &str) -> Vec<&str> {
    text.split('¦').collect()
}

const PIECES: &str = "가¦힣¦ㅎ¦한글 문장¦👩‍👩‍👧‍👦¦🇰🇷¦😀¦e\u{301}¦\u{200b}¦\u{feff}¦\u{a0}¦\u{85}¦\u{2028}¦\0¦𝒳¦İ¦ß¦ﬁ¦a¦Z¦0¦42¦ ¦  ¦\n¦\r\n¦\r¦\t¦\n\n¦`¦``¦```¦\
    ```ts\n¦~~~¦*¦**¦_¦__¦~¦~~¦[¦]¦(¦)¦](¦[^¦[^1]: ¦[[¦]]¦|¦|-|-|\n¦!¦![¦<¦>¦</¦<br>¦<b>¦<a href=\"¦<style>¦</style>¦<script>¦<!--¦\
    -->¦&¦&amp;¦&#¦;¦\"¦'¦\\¦/¦//¦http://¦https://¦www.¦mailto:¦@¦a@b.co¦.ts¦.html¦:¦:12¦:3:4¦#¦##¦# ¦- ¦1. ¦- [ ] ¦> ¦---\n¦---¦===¦\
    +¦-¦=¦{¦}¦{\"¦\":¦\"a\"¦,¦\\u¦\\ud83d¦\\n¦\u{1b}[¦\u{1b}[31m¦\u{1b}[38;5;¦m¦%¦%ED%95¦%20¦$¦$1¦?¦^¦~/¦../¦./a/b.rs¦/Users/x/가.md¦\
    diff --git a/가 b/가\n¦@@ -1,2 +3 @@¦+++ b/x\n¦--- a/x\n¦\"\\354\\230¦BEGIN:VEVENT\n¦DTSTART;VALUE=DATE:¦DTSTART:20260101T¦\
    RRULE:FREQ=WEEKLY;BYDAY=¦END:VEVENT\n¦fn ¦let x = ¦/*¦*/¦'''¦\"\"\"¦[Pasted text #1¦[Pasted text #1 +2 lines]¦</attached-files>¦\
    <attached-files>¦/model ¦/¦ctrl+¦shift+";

fn everything(text: &str, dice: &mut Dice) {
    let units = jskit::text::len(text);
    let at = dice.roll(units + 3);
    rendered_markdown(text, &|_| false);

    Ansi::lines(text);
    Ansi::strip(text);
    for language in [None, Some("ts"), Some("rust"), Some("python"), Some("html"), Some("sh"), Some("json"), Some("css"), Some(text)] {
        CodeHighlighter::tokens(text, language);
    }
    attachments::split_attachments(text);
    let file = AttachedFile { path: text.to_owned(), directory: at.is_multiple_of(2) };
    attachments::attached_file_name(&file);
    attachments::attached_file_label(&file);
    attachments::attached_file_target(&file, Some("/Users/x"));
    attachments::split_attachments(&attachments::compose_attachments(
        text,
        &[file],
        &[AttachedSnippet { label: Some(text.to_owned()), text: text.to_owned() }],
    ));
    file_reference::file_reference(text);
    file_reference::file_link_target(text);
    file_reference::link_file_references(text);
    generated_ui::partial_object_fields(text);
    generated_ui::partial_object_fields(&format!("{{\"html\": \"{text}"));
    generated_ui::preview_body(text);
    generated_ui::preview_styles(text);
    let _ = preview::parse_launch_file(text);
    preview::is_local_url(text);
    for section in SessionChangesParser::sections(text) {
        SessionChangesParser::lines(&section.raw, 50);
    }
    SessionChangesParser::lines(text, 3);
    SessionChangesParser::lines_of_new_file(text, 3);
    SessionChangesParser::unquote(text);
    StreamingMarkdown::split(text);
    StreamingMarkdown::fenced_code(text);
    StreamingMarkdown::auto_close(text);
    keybindings::normalize_sequence(text);
    CommandCatalog::command_name(text);
    CommandCatalog::native(text);
    CommandCatalog::completions(text, &[]);
    ToolCatalog::is_read_only_shell(text);
    LiveSessionChoices::model_label(text);
    LiveSessionChoices::effort_label(text, None);
    conversation_export::export_file_name(text, 0);
    ToolPresentation::title(text);
    ToolPresentation::one_line("Bash", &json!({ "command": text, "file_path": text, "url": text }), None);
    ToolPresentation::output(text, 3);
    ToolPresentation::output_tail(text, 3);
    let half = jskit::text::slice(text, 0, at as i64).to_owned();
    ToolPresentation::diff(Some(&[ToolDiff { path: text.to_owned(), old_text: Some(half), new_text: text.to_owned() }]), 20);

    link::slug(text);
    link::normalize(text, "a/b.md");
    link::code_segments(text);
    link::destinations(text);
    link::wikilink_targets(text);
    link::href_target(text, "a/b.md");
    link::target_from_rendered(text);
    link::rewrite_destination(text, "a/b.md");
    ics_parser::parse_ics(text, "Asia/Seoul");
    ics_parser::parse_ics(&format!("BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:1\nDTSTART:{text}\nDESCRIPTION:{text}\nEND:VEVENT\nEND:VCALENDAR"), "Asia/Seoul");
    calendar_event_text::split_meeting(text);

    frontmatter::parse_frontmatter(frontmatter::split_frontmatter(text).frontmatter_text.as_deref().unwrap_or(text));
    strings::unquote(text);
    strings::swift_split(text, ',', Some(1));
    strings::path_extension(text);
    strings::deleting_path_extension(text);
    strings::first_line_code_points(text, at);
    strings::initial_of(text);
    strings::strict_int(text);
    strings::strict_double(text);

    local::active_mention_query(text);
    local::mention_at(text, at as i64);
    local::first_line(text);
    local::tilde_path(text);
    local::file_name(text);
    local::language_for_path(Some(text));
    let step = text_pacer::pace_step(text, at);
    assert!(step.end <= units, "{} > {units}", step.end);
    let kept = IndexMap::from([(1, text.to_owned())]);
    pastes::normalize_paste(text);
    let _ = pastes::expand_pastes(text, &kept);
    pastes::referenced_pastes(text, &kept);
    pastes::renumber_pastes(text, &kept, || 7);
}

fn failure(work: impl FnOnce()) -> Option<String> {
    let cause = catch_unwind(AssertUnwindSafe(work)).err()?;
    Some(cause.downcast_ref::<String>().cloned().or_else(|| cause.downcast_ref::<&str>().map(|text| (*text).to_owned())).unwrap_or_default())
}

#[test]
fn 아무_글이나_넣어도_멎지_않는다() {
    let mut failures = IndexMap::<String, String>::new();
    let pieces = listed(PIECES);
    for seed in 0..ROUNDS {
        let mut dice = Dice(seed);
        let text = dice.text(&pieces, 14);
        if let Some(cause) = failure(|| everything(&text, &mut dice)) {
            failures.entry(cause).or_insert(text);
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

const KEYS: &str = "escape¦enter¦h¦j¦k¦l¦w¦b¦e¦W¦B¦E¦0¦$¦^¦g¦G¦i¦a¦I¦A¦o¦O¦x¦X¦D¦C¦Y¦J¦d¦c¦y¦p¦P¦u¦.¦~¦>¦<¦f¦F¦t¦T¦;¦,¦v¦V¦r¦s¦S¦1¦3¦9¦\"¦'¦(¦)¦{¦}¦/¦\
    ?¦가¦\u{d}¦ ";

#[test]
fn 빔_글쇠를_아무렇게나_눌러도_멎지_않는다() {
    let mut failures = IndexMap::<String, String>::new();
    let pieces = listed(PIECES);
    let keys = listed(KEYS);
    for seed in 0..ROUNDS {
        let mut dice = Dice(seed);
        let text = dice.text(&pieces, 10);
        let mut pressed = Vec::new();
        let cause = failure(|| {
            let mut buffer = VimBuffer { cursor: dice.roll(jskit::text::len(&text) + 1) as i64, text: text.clone() };
            let mut state = new_vim_state(VimMode::Normal);
            for _ in 0..40 {
                let key = keys[dice.roll(keys.len())];
                pressed.push(key);
                let result = vim_key(&state, &buffer, key, VimOptions::default());
                state = result.state;
                buffer = result.buffer.unwrap_or(buffer);
                let units = jskit::text::len(&buffer.text) as i64;
                assert!((0..=units).contains(&buffer.cursor), "the cursor left the text");
            }
        });
        if let Some(cause) = cause {
            failures.entry(cause).or_insert_with(|| format!("{text:?} {}", pressed.join(" ")));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn 목록은_줄과_높이가_어떻게_바뀌어도_멎지_않는다() {
    let mut failures = IndexMap::<String, u64>::new();
    for seed in 0..ROUNDS {
        let mut dice = Dice(seed);
        let cause = failure(|| {
            let mut list = ListCore::new(dice.roll(2) == 0);
            for _ in 0..60 {
                let size = dice.roll(900) as f64 - 50.0;
                let place = Place { top: size, viewport: dice.roll(700) as f64, height: dice.roll(4_000) as f64 };
                match dice.roll(9) {
                    0 | 1 => list.set_count(dice.roll(30), dice.roll(2) == 0),
                    2 | 3 => drop(list.measured(place, &[(dice.roll(30), size), (dice.roll(30), size)])),
                    4 => list.resized(dice.roll(90) as f64, dice.roll(200) as f64, size),
                    5 => list.scrolled(place),
                    6 => drop(list.aim(place, size, dice.roll(2) == 0)),
                    7 => list.to_bottom(dice.roll(2) == 0),
                    _ => {
                        while let Some(order) = list.next_order() {
                            if let Order::Wait(wait, _) = order
                                && dice.roll(2) == 0
                            {
                                list.due(wait);
                            }
                        }
                    }
                }
                let drawn = list.drawn();
                assert!(drawn.rows.start <= drawn.rows.end);
            }
        });
        if let Some(cause) = cause {
            failures.entry(cause).or_insert(seed);
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

const ROUNDS: u64 = 3_000;
