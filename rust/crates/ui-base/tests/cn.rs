use std::fs;
use std::path::Path;

use ui_base::{classes, cn};

#[test]
fn tailwind_merge_와_같은_답을_낸다() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/cn.json");
    let cases: Vec<(String, String)> = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    assert!(cases.len() > 1000);
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(input, expected)| {
            let got = cn(&[input]);
            (got != *expected).then(|| format!("{input}\n  want {expected}\n  got  {got}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{} of {} differ\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

#[test]
fn 조건에_맞는_클래스만_모은다() {
    let (on, off, given) = (true, false, Some("px-4".to_owned()));
    assert_eq!(classes!("px-2 flex", "text-primary" => on, "hidden" => off, given), "flex text-primary px-4");
    assert_eq!(classes!("px-2", None::<String>), "px-2");
}
