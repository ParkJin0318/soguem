use serde_json::Value;
use shared_protocol::AppModuleValue;
use soguem_ui::panes::{PaneLayout, SavedPanes, clamp_ratio, close_pane, cycle_focus, focus_pane, normalize_panes, open_section, start_panes, swap_panes};
use soguem_ui::settings::pickers::toggled;

fn golden() -> Value {
    serde_json::from_str(include_str!("golden/layout.json")).unwrap()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn layout(value: &Value) -> PaneLayout {
    let sections = text(&value[0]).chars().map(String::from).collect();
    PaneLayout { sections, focus: value[1].as_u64().unwrap() as usize, ratio: value[2].as_f64().unwrap() }
}

fn layouts(value: &Value) -> Vec<PaneLayout> {
    list(value).iter().map(layout).collect()
}

fn names(value: &Value) -> Vec<String> {
    text(value).split(',').filter(|name| !name.is_empty()).map(str::to_owned).collect()
}

#[test]
fn 칸_배치의_모든_동작이_원본과_같다() {
    let golden = golden();
    for case in list(&golden["cases"]) {
        let from = layout(&case["layout"]);
        let opened: Vec<_> = ["a", "b", "c", "d"].iter().flat_map(|section| [false, true].map(|beside| open_section(&from, section, beside))).collect();
        assert_eq!(opened, layouts(&case["open"]), "{from:?}");
        assert_eq!([0, 1, 2].map(|index| close_pane(&from, index)).to_vec(), layouts(&case["close"]), "{from:?}");
        assert_eq!([0, 1, 2].map(|index| focus_pane(&from, index)).to_vec(), layouts(&case["focus"]), "{from:?}");
        assert_eq!(swap_panes(&from), layout(&case["swap"]), "{from:?}");
        assert_eq!([1, -1].map(|step| cycle_focus(&from, step)).to_vec(), layouts(&case["cycle"]), "{from:?}");
        let normal = ["", "a", "b", "ab", "abc"].map(|shown| normalize_panes(&from, |id| shown.contains(id), "h"));
        assert_eq!(normal.to_vec(), layouts(&case["normalize"]), "{from:?}");
        let saved = SavedPanes { sections: from.sections.clone(), ratio: from.ratio };
        let started = [None, Some("a"), Some("b"), Some("d")].map(|hashed| start_panes(Some(&saved), hashed, "b"));
        assert_eq!(started.to_vec(), layouts(&case["start"]), "{from:?}");
    }
}

#[test]
fn 나눔_비율을_원본과_같은_값으로_묶는다() {
    let golden = golden();
    for row in list(&golden["ratios"]) {
        let number = |at: usize| row[at].as_f64().unwrap();
        assert_eq!(clamp_ratio(number(1), number(0)).to_bits(), number(2).to_bits(), "{row}");
    }
}

#[test]
fn 기능을_켜고_끌_때_따라_바뀌는_기능이_원본과_같다() {
    let golden = golden();
    let module = |module: &Value| AppModuleValue {
        id: text(&module["id"]).to_owned(),
        requires: list(&module["requires"]).iter().map(|id| text(id).to_owned()).collect(),
        ..AppModuleValue::default()
    };
    for group in list(&golden["toggles"]) {
        let modules: Vec<AppModuleValue> = list(&group["modules"]).iter().map(module).collect();
        for row in list(&group["rows"]) {
            let next = toggled(&modules, &names(&row[0]), text(&row[1]), row[2].as_bool().unwrap());
            assert_eq!(next, names(&row[3]), "{row}");
        }
    }
}
