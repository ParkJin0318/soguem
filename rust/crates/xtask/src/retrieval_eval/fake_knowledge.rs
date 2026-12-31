use std::io::{Read, Write};

use httpkit::{FetchRequest, fetch};
use jskit::{Num, Result, bail, err, json, num};
use serde_json::json;

pub const STEP: &str = "fake-knowledge";
pub const URL_ENV: &str = "KNOWLEDGE_EVAL_URL";
const GATE_ENV: &str = "SOGUEM_SESSION_GATE";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub code: i32,
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let url = std::env::var(URL_ENV).ok();
    let key = std::env::var(GATE_ENV).unwrap_or_default();
    let Some(reply) = answer(&args, url.as_deref(), &key, || {
        let mut payload = String::new();
        std::io::stdin().read_to_string(&mut payload)?;
        Ok(payload)
    })
    .await?
    else {
        eprintln!("이 평가의 soguem 는 knowledge search·get 만 받습니다.");
        return Ok(2);
    };
    writeln!(std::io::stdout(), "{}", reply.text)?;
    Ok(reply.code)
}

/// `None` is a command this stand-in for the CLI does not know.
pub async fn answer(args: &[String], url: Option<&str>, key: &str, payload: impl FnOnce() -> Result<String>) -> Result<Option<Reply>> {
    let part = |at: usize| args.get(at).map(String::as_str);
    let Some(url) = url else { return Ok(None) };
    let body = match (part(0), part(1)) {
        (Some("session"), Some("hook")) => {
            let Some(payload) = json::parse(&payload()?) else { bail!("관문에 온 입력이 JSON 이 아닙니다") };
            let answered = post(url, json!({ "op": "gate", "key": key, "payload": payload })).await?;
            return Ok(Some(Reply { code: 0, ..answered }));
        }
        (Some("knowledge"), Some("search")) => search_body(&args[2..]),
        (Some("knowledge"), Some("get")) => document_body(&args[2..]),
        _ => return Ok(None),
    };
    post(url, body).await.map(Some)
}

#[derive(Default)]
struct Asked {
    words: Vec<String>,
    sources: Option<Vec<String>>,
    k: Option<Num>,
    offset: Option<Num>,
}

fn asked(args: &[String]) -> Asked {
    let mut asked = Asked::default();
    let mut rest = args.iter();
    while let Some(token) = rest.next() {
        let mut number = || Some(Num(rest.next().map_or(f64::NAN, |value| num::parse(value))));
        match token.as_str() {
            "-n" | "--limit" => asked.k = number(),
            "--offset" => asked.offset = number(),
            "--source" => {
                let names = rest.next().map(String::as_str).unwrap_or_default();
                asked.sources = Some(names.split(',').filter(|name| !name.is_empty()).map(str::to_owned).collect());
            }
            flag if flag.starts_with('-') => {}
            _ => asked.words.push(token.clone()),
        }
    }
    asked
}

fn search_body(args: &[String]) -> jskit::Value {
    let Asked { words, sources, k, .. } = asked(args);
    let mut body = json!({ "op": "search", "query": words.join(" ") });
    if let Some(sources) = sources {
        body["sources"] = json!(sources);
    }
    if let Some(k) = k {
        body["k"] = json!(k);
    }
    body
}

fn document_body(args: &[String]) -> jskit::Value {
    let Asked { words, offset, .. } = asked(args);
    let mut body = json!({ "op": "get", "id": words.first().map(String::as_str).unwrap_or_default() });
    if let Some(offset) = offset {
        body["offset"] = json!(offset);
    }
    body
}

async fn post(url: &str, body: jskit::Value) -> Result<Reply> {
    let response = fetch(FetchRequest::post(format!("{url}/")).body(json::stringify(&body))).await.map_err(|error| err!("{}", error.message()))?;
    let code = i32::from(!response.ok());
    Ok(Reply { text: response.text().await?, code })
}
