use std::io::Read;
use std::path::Path;

use jskit::json::{parse, pretty};
use jskit::{Result, Value, err};
use serde_json::{Map, json};

use crate::workspace::{read_text, write};

pub const USAGE: &str = "<settings.json 경로>";

pub fn command(args: Vec<String>) -> Result<i32> {
    let Some(target) = args.first().filter(|target| !target.is_empty()) else {
        eprintln!("사용법: soguem permissions --format json | cargo xtask merge-permissions {USAGE}");
        return Ok(2);
    };
    let mut given = Vec::new();
    std::io::stdin().read_to_end(&mut given)?;
    let Some(Value::Array(rules)) = parse(&String::from_utf8_lossy(&given)) else {
        eprintln!("표준입력에서 규칙 JSON 배열을 읽지 못했습니다. `soguem permissions --format json | …` 형태로 실행하세요.");
        return Ok(2);
    };
    merge(target, rules)?;
    Ok(0)
}

fn merge(target: &str, rules: Vec<Value>) -> Result<()> {
    let path = Path::new(target);
    let found = path.exists();
    let mut settings = if found { parse(&read_text(path)?).ok_or_else(|| err!("{target} 를 JSON 으로 읽지 못했습니다"))? } else { json!({}) };
    let (kept, added) = add_rules(&mut settings, rules).ok_or_else(|| err!("{target} 의 permissions.allow 가 배열이 아닙니다"))?;
    if found {
        let backup = format!("{target}.bak");
        std::fs::copy(path, &backup)?;
        println!("백업: {backup}");
    }
    write(path, format!("{}\n", pretty(&settings)))?;
    println!("{target}: 규칙 {}개 추가 (기존 {kept}개 유지)", added.len());
    for rule in added {
        println!("  + {}", jskit::json::display(&rule));
    }
    Ok(())
}

pub fn add_rules(settings: &mut Value, rules: Vec<Value>) -> Option<(usize, Vec<Value>)> {
    let permissions = settings.as_object_mut()?.entry("permissions").or_insert(Value::Null);
    if permissions.is_null() {
        *permissions = Value::Object(Map::new());
    }
    let allow = permissions.as_object_mut()?.entry("allow").or_insert(Value::Null);
    if allow.is_null() {
        *allow = json!([]);
    }
    let allow = allow.as_array_mut()?;
    let kept = allow.len();
    let added: Vec<Value> = rules.into_iter().filter(|rule| !allow.contains(rule)).collect();
    allow.extend(added.iter().cloned());
    Some((kept, added))
}
