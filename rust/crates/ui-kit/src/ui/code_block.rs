use jskit::text;
use ui_base::prelude::*;
use wasm_bindgen_futures::JsFuture;

use super::button::{ButtonSize, IconButton};
use super::layout::Length;
use crate::icons::{Check, Copy};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeBlockToken {
    pub r#type: String,
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodePiece {
    pub token: Option<String>,
    pub text: String,
}

pub fn paint(code: &str, tokens: &[CodeBlockToken]) -> Vec<CodePiece> {
    let length = text::len(code) as i64;
    let mut sorted: Vec<&CodeBlockToken> = tokens.iter().collect();
    sorted.sort_by_key(|token| token.start);
    let mut out = Vec::new();
    let mut cursor = 0;
    let mut rest = code;
    let mut take = |mut units: i64| {
        let passed = |(_, c): &(usize, char)| {
            units -= c.len_utf16() as i64;
            units < 0
        };
        let (taken, left) = rest.split_at(rest.char_indices().find(passed).map_or(rest.len(), |(at, _)| at));
        rest = left;
        taken.to_owned()
    };
    for token in sorted {
        let start = token.start.max(cursor);
        let end = token.end.min(length);
        if end <= start {
            continue;
        }
        if start > cursor {
            out.push(CodePiece { token: None, text: take(start - cursor) });
        }
        out.push(CodePiece { token: Some(token.r#type.clone()), text: take(end - start) });
        cursor = end;
    }
    if cursor < length {
        out.push(CodePiece { token: None, text: take(length - cursor) });
    }
    out
}

async fn copy_text(text: &str) -> bool {
    let Some(window) = web_sys::window() else { return false };
    let navigator = window.navigator();
    if !js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|clipboard| clipboard.is_object()) {
        return false;
    }
    JsFuture::from(navigator.clipboard().write_text(text)).await.is_ok()
}

jskit::string_enum! {
    pub enum CodeBlockSize { Sm = "sm", Md = "md" }
}

#[component]
pub fn CodeBlock(
    code: String,
    #[props(default = "plaintext".to_owned())] language: String,
    tokenizer: Option<Callback<(String, String), Vec<CodeBlockToken>>>,
    #[props(default = CodeBlockSize::Sm)] size: CodeBlockSize,
    #[props(default = true)] has_language_label: bool,
    #[props(default = true)] has_copy_button: bool,
    #[props(default = false)] is_wrapped: bool,
    max_height: Option<Length>,
    class: Option<String>,
) -> Element {
    let content = use_memo(use_reactive((&code, &language, &tokenizer), |(code, language, tokenizer)| match tokenizer {
        None => vec![CodePiece { token: None, text: code }],
        Some(tokenizer) => paint(&code, &tokenizer.call((code.clone(), language))),
    }));
    let shows_label = has_language_label && language != "plaintext" && !language.is_empty();

    let viewport = use_element();
    let mut overflows = use_signal(|| false);
    let mut measure = move || {
        let Some(element) = viewport.get() else { return };
        let over = element.scroll_height() > element.client_height() + 1 || element.scroll_width() > element.client_width() + 1;
        if *overflows.peek() != over {
            overflows.set(over);
        }
    };
    use_layout((code.clone(), language.clone(), is_wrapped, max_height.clone()), move || measure());
    use_resize(viewport, move |_, _| measure());

    let mut copied = use_signal(|| false);
    let timer = use_timer();
    let copy = move |_| {
        let code = code.clone();
        spawn(async move {
            if copy_text(&code).await {
                copied.set(true);
                timer.set(1500, move || copied.set(false));
            }
        });
    };
    let copy_icon = if copied() {
        rsx! { Check { size: 14 } }
    } else {
        rsx! { Copy { size: 14 } }
    };

    rsx! {
        div { class: classes!("group/code relative min-w-0 rounded-lg border border-line bg-syntax-background text-ink", class),
            if shows_label {
                div { class: "px-3 pt-2 text-meta text-ink-tertiary", "{language}" }
            }
            pre {
                onmounted: viewport.mount(),
                tabindex: overflows().then_some(0),
                role: overflows().then_some("group"),
                "aria-label": overflows().then(|| if shows_label { language.clone() } else { t!("Code") }),
                class: classes!(
                    "m-0 overflow-auto px-3 py-2 font-mono tracking-normal",
                    if size == CodeBlockSize::Sm { "text-code" } else { "text-body" },
                    if is_wrapped { "break-words whitespace-pre-wrap" } else { "whitespace-pre" },
                    "focus-visible:-outline-offset-2",
                ),
                max_height: max_height.as_ref().map(Length::css),
                code { class: "font-[inherit]",
                    for (index , piece) in content().into_iter().enumerate() {
                        CodeText { key: "{index}", token: piece.token, text: piece.text }
                    }
                }
            }
            if has_copy_button {
                div {
                    class: classes!(
                        "pointer-events-none absolute end-1.5 top-1.5 rounded-full bg-syntax-background opacity-0 transition-opacity duration-(--duration-hover) motion-reduce:transition-none",
                        "group-focus-within/code:pointer-events-auto group-focus-within/code:opacity-100 group-hover/code:pointer-events-auto group-hover/code:opacity-100",
                        "pointer-coarse:pointer-events-auto pointer-coarse:opacity-100",
                        copied().then_some("pointer-events-auto opacity-100"),
                    ),
                    IconButton {
                        size: ButtonSize::Xs,
                        label: if copied() { t!("Copied") } else { t!("Copy code") },
                        icon: copy_icon,
                        on_click: copy,
                    }
                }
            }
            span { role: "status", class: "sr-only", if copied() { {t!("Copied")} } }
        }
    }
}

#[component]
fn CodeText(token: Option<String>, text: String) -> Element {
    match token {
        Some(token) => rsx! {
            span { class: "tok-{token}", "{text}" }
        },
        None => rsx! { "{text}" },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(code: &str, tokens: &[(&str, i64, i64)]) -> Vec<(Option<String>, String)> {
        let tokens: Vec<CodeBlockToken> =
            tokens.iter().map(|(kind, start, end)| CodeBlockToken { r#type: (*kind).to_owned(), start: *start, end: *end }).collect();
        paint(code, &tokens).into_iter().map(|piece| (piece.token, piece.text)).collect()
    }

    fn piece(token: Option<&str>, text: &str) -> (Option<String>, String) {
        (token.map(str::to_owned), text.to_owned())
    }

    #[test]
    fn 토큰_사이의_글을_그대로_남긴다() {
        assert_eq!(
            painted("let a = 1", &[("number", 8, 9), ("keyword", 0, 3)]),
            [piece(Some("keyword"), "let"), piece(None, " a = "), piece(Some("number"), "1")]
        );
        assert_eq!(painted("abc", &[]), [piece(None, "abc")]);
        assert_eq!(painted("", &[("x", 0, 3)]), []);
    }

    #[test]
    fn 겹치거나_넘친_토큰은_남은_만큼만_칠한다() {
        assert_eq!(painted("abcdef", &[("a", 0, 4), ("b", 2, 3), ("c", 2, 9)]), [piece(Some("a"), "abcd"), piece(Some("c"), "ef")]);
    }

    #[test]
    fn 자리는_자바스크립트_글자_단위로_센다() {
        assert_eq!(painted("\"😀b\";", &[("string", 0, 5)]), [piece(Some("string"), "\"😀b\""), piece(None, ";")]);
    }
}
