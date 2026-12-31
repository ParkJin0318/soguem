use std::cell::RefCell;
use std::rc::Rc;

use indexmap::IndexMap;
use shared_session::{AnsiColor, CodeHighlighter, DiffLine, DiffLineKind, ReviewSide, ToolPresentation};
use ui_base::prelude::*;
use ui_kit::ui::{self, CodeBlockSize, CodeBlockToken, CodePiece, Length, paint};
use ui_kit::{Button, ButtonVariant, Size};

const CACHE_LIMIT: usize = 300;

thread_local! {
    static CACHE: RefCell<IndexMap<String, Rc<Vec<CodeBlockToken>>>> = RefCell::default();
}

fn tokens_for(code: &str, language: Option<&str>) -> Rc<Vec<CodeBlockToken>> {
    let key = format!("{}\n{code}", language.unwrap_or_default());
    if let Some(hit) = CACHE.with_borrow(|cache| cache.get(&key).cloned()) {
        return hit;
    }
    let tokens = CodeHighlighter::tokens(code, language).into_iter();
    let tokens: Rc<Vec<CodeBlockToken>> = Rc::new(
        tokens
            .map(|token| CodeBlockToken { r#type: token.kind.as_str().to_owned(), start: token.range.location, end: token.range.location + token.range.length })
            .collect(),
    );
    CACHE.with_borrow_mut(|cache| {
        if cache.len() >= CACHE_LIMIT {
            cache.shift_remove_index(0);
        }
        cache.insert(key, Rc::clone(&tokens));
    });
    tokens
}

pub fn highlighted(code: &str, language: Option<&str>) -> Element {
    let pieces = paint(code, &tokens_for(code, language));
    rsx! {
        for CodePiece { token, text } in pieces {
            if let Some(token) = token {
                span { class: "tok-{token}", "{text}" }
            } else {
                "{text}"
            }
        }
    }
}

fn use_block_tokens() -> Callback<(String, String), Vec<CodeBlockToken>> {
    use_callback(|(code, language): (String, String)| tokens_for(&code, Some(language.as_str()).filter(|language| !language.is_empty())).to_vec())
}

#[component]
pub fn CodeBlock(code: String, language: Option<String>) -> Element {
    let tokenizer = use_block_tokens();
    rsx! {
        ui::CodeBlock {
            class: "ss-code-block selectable", code, language: CodeHighlighter::normalized(language.as_deref()), tokenizer,
            size: CodeBlockSize::Sm, has_language_label: false, has_copy_button: true, is_wrapped: true, max_height: Length::Px(560.0),
        }
    }
}

#[component]
pub fn CodeText(text: String, #[props(default = "json".to_owned())] language: String, #[props(default = 240.0)] max_height: f64) -> Element {
    let tokenizer = use_block_tokens();
    rsx! {
        ui::CodeBlock {
            class: "ss-code-block selectable", code: text, language, tokenizer,
            size: CodeBlockSize::Sm, has_language_label: false, has_copy_button: false, max_height: Length::Px(max_height),
        }
    }
}

struct DiffLook {
    numbered: bool,
    mark: Option<String>,
    picked: Option<bool>,
    wrap: bool,
    side: Option<ReviewSide>,
}

fn line_number(number: Option<i64>) -> Element {
    rsx! {
        span { class: "ss-diff-num", if let Some(number) = number { "{number}" } }
    }
}

fn diff_line(line: &DiffLine, look: DiffLook, on_click: Option<EventHandler<()>>) -> Element {
    let mark = look.mark.unwrap_or_else(|| {
        let mark = match line.kind {
            DiffLineKind::Added => "+",
            DiffLineKind::Removed => "−",
            DiffLineKind::Gap => "⋯",
            DiffLineKind::Context => " ",
        };
        mark.to_owned()
    });
    let click: Vec<Attribute> = on_click.map(|on_click| onclick(move |_| on_click.call(()))).into_iter().collect();
    let text = if line.text.is_empty() { " " } else { &line.text };
    rsx! {
        div {
            class: if look.wrap { "ss-diff-line ss-review-line" } else { "ss-diff-line" }, "data-kind": line.kind.as_str(),
            "data-picked": look.picked.map(|picked| picked.to_string()), ..click,
            if look.numbered && look.side != Some(ReviewSide::New) {
                {line_number(line.old_number)}
            }
            if look.numbered && look.side != Some(ReviewSide::Old) {
                {line_number(line.new_number)}
            }
            span { class: "ss-diff-mark", "{mark}" }
            span { class: "ss-diff-text", "{text}" }
        }
    }
}

#[component]
pub fn DiffLineRow(
    line: DiffLine,
    #[props(default = true)] numbered: bool,
    mark: Option<String>,
    picked: Option<bool>,
    #[props(default)] wrap: bool,
    on_click: Option<EventHandler<()>>,
    side: Option<ReviewSide>,
) -> Element {
    diff_line(&line, DiffLook { numbered, mark, picked, wrap, side }, on_click)
}

#[component]
pub fn DiffView(lines: Vec<DiffLine>) -> Element {
    let numbered = lines.iter().any(|line| line.old_number.is_some() || line.new_number.is_some());
    rsx! {
        div { class: "code-surface ss-diff selectable", style: "max-height:420px",
            div { class: "ss-diff-body",
                for line in lines.iter() {
                    Fragment { key: "{line.id}", {diff_line(line, DiffLook { numbered, mark: None, picked: None, wrap: false, side: None }, None)} }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct OutputPiece {
    text: String,
    ink: Option<(Option<AnsiColor>, Option<bool>)>,
}

fn output_pieces(text: &str, tail_lines: Option<usize>, show_all: bool) -> (Vec<OutputPiece>, usize) {
    let output = match tail_lines {
        Some(tail_lines) => ToolPresentation::output_tail(text, tail_lines),
        None => ToolPresentation::output(text, if show_all { usize::MAX } else { ToolPresentation::OUTPUT_LINES }),
    };
    let mut pieces: Vec<OutputPiece> = Vec::new();
    let plain = |pieces: &mut Vec<OutputPiece>, text: &str| match pieces.last_mut() {
        Some(OutputPiece { text: known, ink: None }) => known.push_str(text),
        _ => pieces.push(OutputPiece { text: text.to_owned(), ink: None }),
    };
    if output.lines.is_empty() {
        plain(&mut pieces, " ");
    }
    for (index, line) in output.lines.into_iter().enumerate() {
        if index > 0 {
            plain(&mut pieces, "\n");
        }
        for span in line {
            if span.color.is_none() && span.bold != Some(true) {
                plain(&mut pieces, &span.text);
            } else {
                pieces.push(OutputPiece { text: span.text, ink: Some((span.color, span.bold)) });
            }
        }
    }
    (pieces, output.omitted)
}

#[component]
pub fn OutputLines(text: String, is_error: bool, tail_lines: Option<usize>) -> Element {
    let mut show_all = use_signal(|| false);
    let output = use_memo(use_reactive((&text, &tail_lines), move |(text, tail_lines)| output_pieces(&text, tail_lines, show_all())));
    let output = output.read();
    let (pieces, omitted) = &*output;
    rsx! {
        div { class: "vstack", style: "gap:4px",
            pre { class: "code-surface ss-output selectable", "data-error": is_error.to_string(),
                for OutputPiece { text, ink } in pieces.iter() {
                    if let Some((color, bold)) = ink {
                        span { "data-ansi": color.map(AnsiColor::as_str), "data-bold": bold.map(|bold| bold.to_string()), "{text}" }
                    } else {
                        "{text}"
                    }
                }
            }
            if tail_lines.is_none() && *omitted > 0 {
                Button { variant: ButtonVariant::Link, size: Size::Sm, on_click: move |_| show_all.set(true),
                    {t!("Show {omitted, plural, one {# more line} other {# more lines}}", omitted = *omitted as i64)}
                }
            }
        }
    }
}
