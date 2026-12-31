mod sources;

use std::collections::BTreeMap;

use indexmap::IndexMap;
use sources::{lines, rust, sheets};

type Tokens = IndexMap<String, String>;

#[derive(Clone, Copy)]
struct Rgba {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

fn read(name: &str) -> String {
    std::fs::read_to_string(sources::theme(name)).expect("스타일시트")
}

fn declarations(body: &str) -> Tokens {
    jskit::re!(r"(--[\w-]+)\s*:\s*([^;]+);")
        .captures_iter(body)
        .map(|found| {
            let found = found.unwrap();
            (found[1].to_owned(), found[2].trim().to_owned())
        })
        .collect()
}

fn theme() -> Tokens {
    let css = read("tokens.css");
    let (_, rest) = css.split_once("@theme static").expect("@theme");
    declarations(rest.split_once("\n}").expect("@theme 끝").0)
}

fn skins() -> IndexMap<String, Tokens> {
    jskit::re!(r#"\[data-skin="([a-z]+)"\]\s*\{([^}]*)\}"#)
        .captures_iter(&read("skins.css"))
        .map(|found| {
            let found = found.unwrap();
            (found[1].to_owned(), declarations(&found[2]))
        })
        .collect()
}

fn skinned() -> Vec<String> {
    let is_skinned = |name: &String| name.starts_with("--color-") || ["--shadow-menu", "--shadow-modal", "--shadow-float"].contains(&name.as_str());
    theme().into_keys().filter(is_skinned).collect()
}

fn hex(value: &str) -> Option<Rgba> {
    let text = value.trim().trim_start_matches('#');
    if !(3..=8).contains(&text.len()) || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let full = if text.len() <= 4 { text.chars().flat_map(|digit| [digit, digit]).collect() } else { text.to_owned() };
    let at = |from: usize| i64::from_str_radix(&full[from..from + 2], 16).unwrap() as f64;
    Some(Rgba { r: at(0), g: at(2), b: at(4), a: if full.len() == 8 { at(6) / 255.0 } else { 1.0 } })
}

fn flatten(over: Rgba, under: Rgba) -> Rgba {
    let mix = |over_channel: f64, under_channel: f64| over_channel * over.a + under_channel * (1.0 - over.a);
    Rgba { r: mix(over.r, under.r), g: mix(over.g, under.g), b: mix(over.b, under.b), a: 1.0 }
}

fn luminance(color: Rgba) -> f64 {
    let channel = |value: f64| {
        let scaled = value / 255.0;
        if scaled <= 0.04045 { scaled / 12.92 } else { ((scaled + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

fn ratio(over: Rgba, under: Rgba) -> f64 {
    let (one, other) = (luminance(flatten(over, under)), luminance(under));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

fn pairs() -> Vec<(String, String, f64)> {
    let surfaces = ["app", "panel", "raised", "raised-hover", "card", "inset", "composer", "menu"];
    let mut pairs: Vec<(String, String, f64)> = Vec::new();
    let mut add = |over: &str, under: &str, least: f64| pairs.push((format!("--color-{over}"), format!("--color-{under}"), least));
    for ink in ["ink", "ink-secondary", "ink-tertiary"] {
        surfaces.iter().for_each(|surface| add(ink, surface, 4.5));
    }
    add("bubble-user-ink", "bubble-user", 4.5);
    for fill in ["accent", "danger", "success", "warning", "info"] {
        add(&format!("{fill}-ink"), fill, 4.5);
    }
    for surface in ["app", "panel", "card"] {
        add("accent-text", surface, 4.5);
    }
    for status in ["danger", "success", "warning", "info"] {
        for surface in ["app", "card", "menu"] {
            add(status, surface, 4.5);
        }
        add(status, &format!("{status}-muted"), 4.5);
    }
    add("hairline", "app", 1.5);
    add("accent", "app", 3.0);
    add("scrollbar", "app", 1.5);
    for surface in ["app", "panel", "card", "inset", "raised", "control"] {
        add("focus", surface, 3.0);
    }
    add("control", "card", 1.06);
    add("control", "panel", 1.06);
    add("control", "app", 1.04);
    add("raised-hover", "card", 1.04);
    add("inset", "card", 1.04);
    add("card", "app", 1.04);
    add("panel", "app", 1.03);
    pairs
}

const UNDER_SELECTED: [&str; 7] = ["--color-app", "--color-panel", "--color-card", "--color-inset", "--color-control", "--color-menu", "--color-composer"];
const UNDER_ROWS: [&str; 5] = ["--color-app", "--color-panel", "--color-card", "--color-menu", "--color-composer"];
const SELECTED_MIN: f64 = 1.15;
const NONE: [&str; 0] = [];

#[test]
fn 기준_skin_둘이_있다() {
    let mut names = skins().into_keys().collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, ["daylight", "midnight"]);
}

#[test]
fn 모든_skin_이_모든_토큰을_적는다() {
    let skins = skins();
    let identities = skins["daylight"].keys().filter(|name| name.starts_with("--identity-")).cloned().collect::<Vec<_>>();
    assert!(skinned().len() > 20 && !identities.is_empty());
    for (id, tokens) in &skins {
        let missing = skinned().into_iter().chain(identities.clone()).filter(|name| !tokens.contains_key(name)).collect::<Vec<_>>();
        assert_eq!(missing, NONE, "{id}");
    }
}

#[test]
fn 글자와_면이_대비를_넘긴다() {
    for (id, tokens) in &skins() {
        let card = hex(&tokens["--color-card"]).unwrap();
        let color = |name: &str| tokens.get(name).and_then(|value| hex(value));
        let failing = pairs().into_iter().filter_map(|(over_name, under_name, least)| {
            let (Some(over), Some(raw)) = (color(&over_name), color(&under_name)) else {
                return Some(format!("{over_name} on {under_name}: 값을 읽지 못했다"));
            };
            let measured = ratio(over, if raw.a == 1.0 { raw } else { flatten(raw, card) });
            (measured + 1e-9 < least).then(|| format!("{over_name} on {under_name}: {measured:.2} < {least}"))
        });
        assert_eq!(failing.collect::<Vec<_>>(), NONE, "{id}");
    }
}

#[test]
fn 고름이_놓이는_모든_면_위에서_보인다() {
    for (id, tokens) in &skins() {
        let color = |name: &str| hex(&tokens[name]).unwrap();
        let failing = UNDER_SELECTED.into_iter().filter_map(|name| {
            let (rest, over) = (ratio(color("--color-raised"), color(name)), ratio(color("--color-raised-hover"), color(name)));
            (rest + 1e-9 < SELECTED_MIN || over <= rest).then(|| format!("{name}: {rest:.2} {over:.2}"))
        });
        assert_eq!(failing.collect::<Vec<_>>(), NONE, "{id}");
    }
}

#[test]
fn 고른_행_위_글자가_행이_놓이는_모든_면_위에서_읽힌다() {
    for (id, tokens) in &skins() {
        let color = |name: &str| hex(&tokens[name]).unwrap();
        let mut failing = Vec::new();
        for surface in UNDER_ROWS {
            for fill_name in ["--color-raised", "--color-raised-hover"] {
                let fill = flatten(color(fill_name), color(surface));
                for ink in ["--color-ink", "--color-ink-secondary", "--color-ink-tertiary"] {
                    let measured = ratio(color(ink), fill);
                    if measured + 1e-9 < 4.5 {
                        failing.push(format!("{ink} on {fill_name} on {surface}: {measured:.2} < 4.5"));
                    }
                }
            }
        }
        assert_eq!(failing, NONE, "{id}");
    }
}

#[test]
fn 갈래_색이_카드_위에서_읽힌다() {
    for (id, tokens) in &skins() {
        let card = hex(&tokens["--color-card"]).unwrap();
        let failing = tokens.iter().filter(|(name, _)| name.starts_with("--identity-")).filter_map(|(name, value)| {
            let measured = ratio(hex(value).unwrap(), card);
            (measured < 3.0).then(|| format!("{name}: {measured:.2}"))
        });
        assert_eq!(failing.collect::<Vec<_>>(), NONE, "{id}");
    }
}

#[test]
fn 글자_단계의_이름이_색_토큰의_이름과_겹치지_않는다() {
    let theme = theme();
    let sizes =
        theme.keys().filter_map(|name| name.strip_prefix("--text-")).filter(|name| name.bytes().all(|byte| byte.is_ascii_lowercase())).collect::<Vec<_>>();
    assert!(!sizes.is_empty());
    assert_eq!(sizes.into_iter().filter(|name| theme.contains_key(&format!("--color-{name}"))).collect::<Vec<_>>(), NONE);
}

#[test]
fn 화면이_ring_inset_을_쓰지_않는다() {
    let used = jskit::re!(r"\bring-inset\b");
    let sources = sheets().into_iter().chain(rust());
    assert_eq!(sources.flat_map(|path| lines(&path, |line| used.is_match(line).unwrap())).collect::<Vec<_>>(), NONE);
}

#[test]
fn 기본값이_daylight_와_같다() {
    let (theme, skins) = (theme(), skins());
    assert_eq!(skinned().into_iter().filter(|name| theme.get(name) != skins["daylight"].get(name)).collect::<Vec<_>>(), NONE);
}

#[test]
fn 번들의_강조색이_skin_의_강조색과_같다() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../soguem-shell/resources/Assets.xcassets/AccentColor.colorset/Contents.json");
    let set: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bundled = set["colors"].as_array().unwrap().iter().map(|entry| {
        let channel = |name: &str| {
            let text = entry["color"]["components"][name].as_str().unwrap();
            text.strip_prefix("0x").map_or_else(|| text.parse().unwrap(), |hex| i64::from_str_radix(hex, 16).unwrap())
        };
        let dark = entry["appearances"].as_array().is_some_and(|all| all.iter().any(|one| one["appearance"] == "luminosity" && one["value"] == "dark"));
        (if dark { "midnight" } else { "daylight" }.to_owned(), format!("#{:02x}{:02x}{:02x}", channel("red"), channel("green"), channel("blue")))
    });
    let accents = skins().into_iter().map(|(id, tokens)| (id, tokens["--color-accent"].clone()));
    assert_eq!(bundled.collect::<BTreeMap<_, _>>(), accents.collect::<BTreeMap<_, _>>());
}
