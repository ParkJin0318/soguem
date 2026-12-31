use serde_json::{Value, json};
use shared_content::*;

fn wiki() -> Value {
    json!({
        "stylesheet": "kb.css", "types": { "source": "sources" }, "typeLabels": { "source": "원본" }, "slug": "^[a-z0-9-]+\\.html$",
        "meta": { "type": "kb:type", "created": "kb:created", "updated": "kb:updated", "raw": "kb:raw" }, "requiredMeta": ["description"], "sourceType": "source", "rels": [],
        "html": { "globalAttributes": ["id"], "tags": { "p": [] }, "codeClass": "^language-", "svg": { "tags": {}, "paintAttributes": ["fill"], "paint": "^none$", "classes": [] } },
    })
}

fn with(key: &str, value: Value) -> String {
    let mut wiki = wiki();
    wiki[key] = value;
    json!({ "wiki": wiki }).to_string()
}

#[test]
fn 빠진_키는_기본값으로_채우고_틀_자리가_없으면_내지_않는다() {
    let rules = parse_vault_rules(&json!({ "wiki": wiki() }).to_string()).unwrap();
    assert_eq!(rules.wiki.dir, "wiki");
    assert_eq!(rules.wiki.index, "index.html");
    assert_eq!(serde_json::to_value(&rules.wiki.lint).unwrap(), json!({ "duplicate": 0.94, "near": 0.8, "mentionTypes": [] }));
    assert_eq!(rules.raw, None);
    assert_eq!(vault_frame(&rules), None);
}

#[test]
fn 틀_자리는_지식_검색_인자의_꼴로_낸다() {
    let rules = parse_vault_rules(&with("frame", json!({ "headTypes": ["source"] }))).unwrap();
    assert_eq!(serde_json::to_value(vault_frame(&rules)).unwrap(), json!({ "frameHeadTypes": ["source"] }));
}

#[test]
fn 틀리면_어느_키가_왜_틀렸는지_알린다() {
    assert!(parse_vault_rules("{").unwrap_err().contains("JSON 이 아닙니다"));
    assert!(parse_vault_rules(&with("slug", json!("(["))).unwrap_err().contains("wiki.slug"));
    assert!(parse_vault_rules("{}").unwrap_err().contains("wiki"));
}
