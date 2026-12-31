use agent_protocol::t;
use serde::{Deserialize, Serialize};

use crate::strings::{leading_spaces, strict_int, trim_whitespaces, unquote};

jskit::string_enum! {
    pub enum PackFrontmatterKey {
        Name = "name", Description = "description", Model = "model", MaxTurns = "maxTurns", PermissionMode = "permissionMode",
        Tools = "tools", Skills = "skills", McpServers = "mcpServers",
    }
}

pub fn frontmatter_key_display_name(key: PackFrontmatterKey) -> String {
    match key {
        PackFrontmatterKey::Name => t!("Name"),
        PackFrontmatterKey::Description => t!("Description"),
        PackFrontmatterKey::Model => t!("Model"),
        PackFrontmatterKey::MaxTurns => t!("Max turns"),
        PackFrontmatterKey::PermissionMode => t!("Permission mode"),
        PackFrontmatterKey::Tools => t!("Tools"),
        PackFrontmatterKey::Skills => t!("Skills"),
        PackFrontmatterKey::McpServers => t!("MCP servers"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum FrontmatterValue {
    Scalar { value: String },
    List { items: Vec<String> },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrontmatterField {
    pub key: String,
    pub value: FrontmatterValue,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackFrontmatter {
    pub fields: Vec<FrontmatterField>,
}

pub fn frontmatter_name(frontmatter: &PackFrontmatter) -> Option<&str> {
    scalar(frontmatter, PackFrontmatterKey::Name)
}

pub fn frontmatter_summary(frontmatter: &PackFrontmatter) -> Option<&str> {
    scalar(frontmatter, PackFrontmatterKey::Description)
}

pub fn frontmatter_model(frontmatter: &PackFrontmatter) -> Option<&str> {
    scalar(frontmatter, PackFrontmatterKey::Model)
}

pub fn frontmatter_permission_mode(frontmatter: &PackFrontmatter) -> Option<&str> {
    scalar(frontmatter, PackFrontmatterKey::PermissionMode)
}

pub fn frontmatter_max_turns(frontmatter: &PackFrontmatter) -> Option<i64> {
    scalar(frontmatter, PackFrontmatterKey::MaxTurns).and_then(strict_int)
}

pub fn frontmatter_tools(frontmatter: &PackFrontmatter) -> Vec<String> {
    list(frontmatter, PackFrontmatterKey::Tools)
}

pub fn frontmatter_skills(frontmatter: &PackFrontmatter) -> Vec<String> {
    list(frontmatter, PackFrontmatterKey::Skills)
}

pub fn frontmatter_mcp_servers(frontmatter: &PackFrontmatter) -> Vec<String> {
    list(frontmatter, PackFrontmatterKey::McpServers)
}

pub fn unknown_fields(frontmatter: &PackFrontmatter) -> Vec<FrontmatterField> {
    frontmatter.fields.iter().filter(|field| PackFrontmatterKey::parse(&field.key).is_none()).cloned().collect()
}

fn value(frontmatter: &PackFrontmatter, key: PackFrontmatterKey) -> Option<&FrontmatterValue> {
    frontmatter.fields.iter().find(|field| field.key == key.as_str()).map(|field| &field.value)
}

fn scalar(frontmatter: &PackFrontmatter, key: PackFrontmatterKey) -> Option<&str> {
    match value(frontmatter, key)? {
        FrontmatterValue::Scalar { value } => Some(value),
        FrontmatterValue::List { .. } => None,
    }
}

fn list(frontmatter: &PackFrontmatter, key: PackFrontmatterKey) -> Vec<String> {
    match value(frontmatter, key) {
        Some(FrontmatterValue::List { items }) => items.clone(),
        Some(FrontmatterValue::Scalar { value }) if !value.is_empty() => vec![value.clone()],
        _ => Vec::new(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitFrontmatter {
    pub frontmatter_text: Option<String>,
    pub body: String,
}

pub fn split_frontmatter(markdown: &str) -> SplitFrontmatter {
    let whole = || SplitFrontmatter { frontmatter_text: None, body: markdown.to_owned() };
    let lines: Vec<&str> = markdown.split('\n').collect();
    if trim_whitespaces(lines[0]) != "---" {
        return whole();
    }
    let Some(close) = lines.iter().skip(1).position(|line| trim_whitespaces(line) == "---").map(|index| index + 1) else {
        return whole();
    };
    SplitFrontmatter { frontmatter_text: Some(lines[1..close].join("\n")), body: lines[close + 1..].join("\n") }
}

pub fn parse_frontmatter(text: &str) -> PackFrontmatter {
    let mut fields = Vec::new();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = trim_whitespaces(line);
        i += 1;
        if trimmed.is_empty() || trimmed.starts_with('#') || line.starts_with(' ') {
            continue;
        }
        let Some((key, rest)) = trimmed.split_once(':') else { continue };

        let mut continuation = Vec::new();
        while let Some(&next) = lines.get(i) {
            if trim_whitespaces(next).is_empty() {
                if !lines.get(i + 1).is_some_and(|after| after.starts_with(' ')) {
                    break;
                }
                continuation.push("");
            } else if next.starts_with(' ') {
                continuation.push(next);
            } else {
                break;
            }
            i += 1;
        }
        fields.push(FrontmatterField { key: trim_whitespaces(key).to_owned(), value: parse_value(trim_whitespaces(rest), &continuation) });
    }
    PackFrontmatter { fields }
}

fn parse_value(rest: &str, continuation: &[&str]) -> FrontmatterValue {
    let trimmed_items = || continuation.iter().map(|line| trim_whitespaces(line));
    let folded = || FrontmatterValue::Scalar { value: trimmed_items().filter(|item| !item.is_empty()).collect::<Vec<_>>().join(" ") };
    match rest {
        ">" | ">-" | ">+" => folded(),
        "|" | "|-" | "|+" => FrontmatterValue::Scalar { value: literal_block(continuation) },
        "" => {
            let items: Vec<String> = trimmed_items()
                .filter_map(|item| if item == "-" { Some("") } else { item.strip_prefix("- ") })
                .map(|item| unquote(trim_whitespaces(item)).to_owned())
                .collect();
            if items.is_empty() { folded() } else { FrontmatterValue::List { items } }
        }
        _ => {
            if rest.starts_with('[') && rest.ends_with(']') {
                let inside = rest.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')).unwrap_or("");
                let items = inside.split(',').map(|item| unquote(trim_whitespaces(item)).to_owned()).filter(|item| !item.is_empty()).collect();
                return FrontmatterValue::List { items };
            }
            FrontmatterValue::Scalar { value: unquote(rest).to_owned() }
        }
    }
}

fn literal_block(continuation: &[&str]) -> String {
    let indent = continuation.iter().filter(|line| !trim_whitespaces(line).is_empty()).map(|line| leading_spaces(line)).min().unwrap_or(0);
    continuation.iter().map(|line| jskit::text::slice_from(line, indent as i64)).collect::<Vec<_>>().join("\n")
}
