use ui_base::prelude::*;
use ui_kit::CopyButton;
use ui_session::highlighted;

fn line_numbers(content: &str) -> String {
    let lines = content.split('\n').count() - usize::from(content.ends_with('\n'));
    (1..=lines.max(1)).map(|line| line.to_string()).collect::<Vec<_>>().join("\n")
}

#[component]
pub fn WikiTextView(content: String, language: String) -> Element {
    let numbers = line_numbers(&content);
    let name = if language == "text" { t!("Text") } else { language.clone() };
    rsx! {
        div { class: "wiki-text",
            div { class: "wiki-text-head",
                span { "{name}" }
                span { class: "spacer" }
                CopyButton { text: content.clone() }
            }
            div { class: "wiki-text-body",
                pre { class: "wiki-text-gutter", "aria-hidden": "true", "{numbers}" }
                pre { class: "wiki-text-code selectable",
                    code {
                        {highlighted(&content, Some(&language))}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 줄_번호는_끝_줄바꿈을_세지_않는다() {
        assert_eq!(line_numbers(""), "1");
        assert_eq!(line_numbers("a"), "1");
        assert_eq!(line_numbers("a\n"), "1");
        assert_eq!(line_numbers("a\nb"), "1\n2");
        assert_eq!(line_numbers("a\n\n"), "1\n2");
    }
}
