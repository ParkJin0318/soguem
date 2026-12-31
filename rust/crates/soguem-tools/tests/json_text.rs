use serde::Deserialize;
use soguem_tools::parse_json;

#[derive(Deserialize)]
struct Case {
    text: String,
    value: Option<String>,
    error: Option<String>,
}

#[test]
fn 읽은_값과_오류_글이_런타임과_같다() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/json_text.json");
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(cases.len() > 1000);
    let different: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let (value, error) = match parse_json(&case.text) {
                Ok(value) => (Some(jskit::json::stringify(&value)), None),
                Err(error) => (None, Some(error.to_string())),
            };
            (value != case.value || error != case.error).then(|| format!("{:?}: {:?} {:?} / {value:?} {error:?}", case.text, case.value, case.error))
        })
        .collect();
    assert!(different.is_empty(), "{}개가 다르다\n{}", different.len(), different.join("\n"));
}
