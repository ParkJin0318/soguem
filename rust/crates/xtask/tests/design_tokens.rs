use std::collections::BTreeSet;

use jskit::re;
use xtask::design_tokens::{design_skill, grouped_tokens, render_css, render_markdown, tokens_css, tokens_md};
use xtask::workspace::{read_text, rust_folder};

#[test]
fn 소스에서_지은_것과_같다_다르면_다시_짓는다() {
    assert_eq!(read_text(&tokens_md()).unwrap(), render_markdown().unwrap());
    assert_eq!(read_text(&tokens_css()).unwrap(), render_css().unwrap());
}

#[test]
fn 모든_토큰이_묶음에_든다() {
    let rest: Vec<String> =
        grouped_tokens().unwrap().into_iter().filter(|group| group.spec.is_none()).flat_map(|group| group.tokens).map(|token| token.name).collect();
    assert_eq!(rest, Vec::<String>::new());
}

#[test]
fn 이식용_css_의_모든_var_가_그_파일_안에서_풀린다() {
    let css = read_text(&tokens_css()).unwrap();
    let declared: BTreeSet<String> = re!(r"(--[A-Za-z0-9_-]+)\s*:").captures_iter(&css).map(|found| found.unwrap()[1].to_owned()).collect();
    let missing: BTreeSet<String> = re!(r"var\((--[A-Za-z0-9_-]+)(\s*,)?")
        .captures_iter(&css)
        .map(|found| found.unwrap())
        .filter(|found| found.get(2).is_none() && !declared.contains(&found[1]))
        .map(|found| found[1].to_owned())
        .collect();
    assert_eq!(missing, BTreeSet::new());
}

#[test]
fn skill_md_가_가리키는_팩_안의_파일이_있다() {
    let skill = read_text(&design_skill().join("SKILL.md")).unwrap();
    let named: Vec<String> =
        re!(r"`((?:references|assets|scripts|evals)/[A-Za-z0-9_.-]+)`").captures_iter(&skill).map(|found| found.unwrap()[1].to_owned()).collect();
    assert!(named.len() > 5);
    let missing: Vec<&String> = named.iter().filter(|path| !design_skill().join(path).exists()).collect();
    assert_eq!(missing, Vec::<&String>::new());
}

#[test]
fn evals_는_읽히는_json_이고_기대가_있다() {
    let evals = jskit::json::parse(&read_text(&design_skill().join("evals/evals.json")).unwrap()).unwrap();
    let evals = evals["evals"].as_array().unwrap();
    assert!(evals.len() >= 5);
    for item in evals {
        assert!(!item["expectations"].as_array().unwrap().is_empty(), "{}", item["id"]);
    }
}

#[test]
fn 부품_표의_자리는_그_부품의_pub_fn_줄이다() {
    let text = read_text(&design_skill().join("references/components.md")).unwrap();
    let crates = rust_folder().join("crates");
    let mut wrong = Vec::new();
    let mut checked = 0;
    for row in text.lines().filter(|line| line.starts_with('|')) {
        let mut file = None;
        for found in re!(r"`(?:([A-Za-z0-9_/-]+\.rs))?:([0-9]+)`").captures_iter(row) {
            let found = found.unwrap();
            file = found.get(1).map(|path| path.as_str().to_owned()).or(file);
            let Some(file) = &file else { continue };
            let source = read_text(&crates.join(file)).unwrap();
            let line = source.lines().nth(found[2].parse::<usize>().unwrap() - 1).unwrap_or_default();
            checked += 1;
            if !line.starts_with("pub fn ") {
                wrong.push(format!("{file}:{} — {}", &found[2], line.trim()));
            }
        }
    }
    assert!(checked > 80);
    assert_eq!(wrong, Vec::<String>::new());
}
