use jskit::regex::RegexExt;
use jskit::{Value, json, re};
use soguem_tools::registry::version;

#[test]
fn plugin_json이_package_json과_같은_버전을_쓴다() {
    let plugin = json::parse(include_str!("../../../../server/packs/soguem/.claude-plugin/plugin.json")).unwrap();
    assert_eq!(plugin.get("version").and_then(Value::as_str), Some(version().as_str()));
}

#[test]
fn semver_형태다() {
    assert!(re!(r"^\d+\.\d+\.\d+$").test(&version()));
}
