use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use shared_base::*;

fn golden_folder() -> PathBuf {
    std::env::var_os("GOLDEN_DIR").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden"), PathBuf::from)
}

fn golden(name: &str) -> Value {
    let path = golden_folder().join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn compare(cases: &Value, name: &str, call: impl Fn(&[Value]) -> Value) {
    let cases = cases[name].as_array().unwrap_or_else(|| panic!("no cases {name}"));
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let (expected, arguments) = case.as_array().unwrap().split_last().unwrap();
            let found = call(arguments);
            (!jskit::json::equals(&found, expected)).then(|| format!("{name}{} -> {found}, expected {expected}", Value::from(arguments)))
        })
        .collect();
    assert!(!cases.is_empty());
    assert!(wrong.is_empty(), "{name}: {} of {} differ\n{}", wrong.len(), cases.len(), wrong.iter().take(20).cloned().collect::<Vec<_>>().join("\n"));
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or_else(|| match text(value) {
        "NaN" => f64::NAN,
        "Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        "-0" => -0.0,
        other => panic!("{other}"),
    })
}

fn numeric(value: f64) -> Value {
    if value.is_finite() && !(value == 0.0 && value.is_sign_negative()) {
        json!(value)
    } else if value == 0.0 {
        json!("-0")
    } else {
        json!(jskit::num::to_string(value))
    }
}

fn sign(order: std::cmp::Ordering) -> Value {
    json!(order as i8)
}

#[test]
fn strings_match_the_original() {
    let cases = golden("strings");
    compare(&cases, "characters", |args| json!(characters(text(&args[0]))));
    compare(&cases, "characterCount", |args| json!(character_count(text(&args[0]))));
    compare(&cases, "prefixCharacters", |args| json!(prefix_characters(text(&args[0]), args[1].as_u64().unwrap() as usize)));
    compare(&cases, "trimWhitespaces", |args| json!(trim_whitespaces(text(&args[0]))));
    compare(&cases, "trimWhitespacesAndNewlines", |args| json!(trim_whitespaces_and_newlines(text(&args[0]))));
    compare(&cases, "trimWhitespacesZW", |args| json!(trim_whitespaces_zw(text(&args[0]))));
    compare(&cases, "trimWhitespacesAndNewlinesZW", |args| json!(trim_whitespaces_and_newlines_zw(text(&args[0]))));
    compare(&cases, "leadingSpaces", |args| json!(leading_spaces(text(&args[0]))));
    compare(&cases, "unquote", |args| json!(unquote(text(&args[0]))));
    compare(&cases, "splitLines", |args| json!(split_lines(text(&args[0]), args[1].as_bool().unwrap())));
    compare(&cases, "splitOmittingEmpty", |args| json!(split_omitting_empty(text(&args[0]), text(&args[1]))));
    compare(&cases, "splitOnWhitespace", |args| json!(split_on_whitespace(text(&args[0]))));
    compare(&cases, "swiftSplit", |args| {
        json!(swift_split(text(&args[0]), text(&args[1][0]).chars().next().unwrap(), args[1][1].as_u64().map(|most| most as usize)))
    });
    compare(&cases, "firstLineCodePoints", |args| json!(first_line_code_points(text(&args[0]), args[1].as_u64().unwrap() as usize)));
    compare(&cases, "nfc", |args| json!(nfc(text(&args[0]))));
    compare(&cases, "lastPathComponent", |args| json!(last_path_component(text(&args[0]))));
    compare(&cases, "pathExtension", |args| json!(path_extension(text(&args[0]))));
    compare(&cases, "deletingPathExtension", |args| json!(deleting_path_extension(text(&args[0]))));
    compare(&cases, "tildeExpanded", |args| json!(tilde_expanded(text(&args[0]), "/Users/dev")));
    compare(&cases, "shellQuote", |args| json!(shell_quote(text(&args[0]))));
    compare(&cases, "initialOf", |args| json!(initial_of(text(&args[0]))));
}

#[test]
fn numbers_match_the_original() {
    let cases = golden("strings");
    compare(&cases, "strictInt", |args| {
        strict_int(text(&args[0])).map_or(Value::Null, |value| if value == 0 && text(&args[0]) == "-0" { json!("-0") } else { json!(value) })
    });
    compare(&cases, "strictDouble", |args| strict_double(text(&args[0])).map_or(Value::Null, numeric));
    compare(&cases, "rounded", |args| numeric(rounded(number(&args[0]))));
    compare(&cases, "formatFixed", |args| json!(format_fixed(number(&args[0]), args[1].as_u64().unwrap() as _)));
    compare(&cases, "swiftDoubleDescription", |args| json!(swift_double_description(number(&args[0]))));
}

#[test]
fn orders_match_the_original() {
    let cases = golden("strings");
    compare(&cases, "swiftCompare", |args| sign(swift_compare(text(&args[0]), text(&args[1]))));
    compare(&cases, "compareScalars", |args| sign(compare_scalars(text(&args[0]), text(&args[1]))));
    compare(&cases, "compareCodeUnits", |args| sign(compare_code_units(text(&args[0]), text(&args[1]))));
}

#[test]
fn frontmatter_matches_the_original() {
    compare(&golden("frontmatter"), "frontmatter", |args| {
        let split = split_frontmatter(text(&args[0]));
        let parsed = parse_frontmatter(split.frontmatter_text.as_deref().unwrap_or(text(&args[0])));
        json!({
            "frontmatterText": split.frontmatter_text,
            "body": split.body,
            "fields": parsed.fields,
            "name": frontmatter_name(&parsed),
            "summary": frontmatter_summary(&parsed),
            "model": frontmatter_model(&parsed),
            "permissionMode": frontmatter_permission_mode(&parsed),
            "maxTurns": frontmatter_max_turns(&parsed),
            "tools": frontmatter_tools(&parsed),
            "skills": frontmatter_skills(&parsed),
            "mcpServers": frontmatter_mcp_servers(&parsed),
            "unknown": unknown_fields(&parsed).into_iter().map(|field| field.key).collect::<Vec<_>>(),
        })
    });
}

#[test]
fn trailing_json_matches_the_original() {
    compare(&golden("trailing-json"), "trailingJSON", |args| {
        trailing_json(text(&args[0]), text(&args[1])).map_or(Value::Null, |found| json!({ "object": found.object, "bodyBeforeJSON": found.body_before_json }))
    });
}

#[test]
fn sidebar_matches_the_original() {
    let cases = golden("sidebar");
    let groups = |value: &Value| serde_json::from_value::<Vec<SidebarGroup>>(value.clone()).unwrap();
    let ids = |value: &Value| serde_json::from_value::<Vec<String>>(value.clone()).unwrap();
    compare(&cases, "resolveModules", |args| json!(resolve_modules(&ids(&args[0]))));
    compare(&cases, "normalize", |args| json!(normalize_sidebar(Some(&groups(&args[0])))));
    compare(&cases, "visible", |args| json!(visible_sidebar(&groups(&args[0]), &ids(&args[1]))));
    compare(&cases, "moveSection", |args| json!(move_section(&groups(&args[0]), text(&args[1][0]), text(&args[1][1]), args[1][2].as_str())));
    compare(&cases, "moveGroup", |args| json!(move_group(&groups(&args[0]), text(&args[1][0]), args[1][1].as_str())));
    compare(&cases, "removeGroup", |args| json!(remove_group(&groups(&args[0]), text(&args[1]))));
    compare(&cases, "featureTree", |args| json!(feature_tree(&groups(&args[0]))));
}
