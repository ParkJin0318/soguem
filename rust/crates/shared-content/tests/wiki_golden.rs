mod common;

use common::*;
use serde_json::{Value, json};
use shared_content::*;

fn strings(value: &Value) -> Vec<&str> {
    value.as_array().unwrap().iter().map(text).collect()
}

fn forces_out(forces: WikiForces) -> Value {
    json!([forces.center_strength, forces.repel_strength, forces.link_strength, forces.link_distance].map(shown))
}

#[test]
fn wiki_links_match_the_original() {
    let cases = golden("wiki");
    compare(&cases, "normalize", |a| json!(normalize(text(&a[0]), text(&a[1]))));
    compare(&cases, "normalizeFromRoot", |a| json!(normalize_from_root(text(&a[0]))));
    compare(&cases, "ancestorDirectories", |a| json!(ancestor_directories(text(&a[0]))));
    compare(&cases, "slug", |a| json!(slug(text(&a[0]))));
    compare(&cases, "slugsForHeadings", |a| json!(slugs_for_headings(&strings(&a[0]))));
    compare(&cases, "codeSegments", |a| json!(code_segments(text(&a[0]))));
    compare(&cases, "destinations", |a| json!(destinations(text(&a[0]))));
    compare(&cases, "wikilinkTargets", |a| json!(wikilink_targets(text(&a[0]))));
    compare(&cases, "wikilinkTarget", |a| json!(wikilink_target(text(&a[0]))));
    compare(&cases, "stemKey", |a| json!(stem_key(text(&a[0]))));
    compare(&cases, "rewriteDestination", |a| json!(rewrite_destination(text(&a[0]), text(&a[1]))));
    compare(&cases, "localTarget", |a| json!(local_target(text(&a[0]), text(&a[1]))));
    compare(&cases, "hrefTarget", |a| json!(href_target(text(&a[0]), text(&a[1]))));
    compare(&cases, "renderedURLString", |a| json!(rendered_url_string(text(&a[0]), a[1].as_str())));
    compare(&cases, "targetFromRendered", |a| json!(target_from_rendered(text(&a[0]))));
    compare(&cases, "fileKind", |a| {
        let path = text(&a[0]);
        json!([
            wiki_document_format(path).map(|format| format.as_str()),
            wiki_file_kind(path).map(|kind| kind.as_str()),
            text_language(path),
            image_media_type(path)
        ])
    });
    compare(&cases, "history", |a| {
        let mut state = new_wiki_history();
        let mut seen = Vec::new();
        for step in strings(&a[0]) {
            match step {
                "<" => go_back(&mut state),
                ">" => go_forward(&mut state),
                page => open_page(&mut state, page),
            }
            seen.push(json!([state.current, state.back, state.forward, can_go_back(&state), can_go_forward(&state)]));
        }
        json!(seen)
    });
}

#[test]
fn graph_view_matches_the_original() {
    let cases = golden("graph-view");
    compare(&cases, "settings", |a| {
        let settings = serde_json::to_value(parse_wiki_graph_settings(&a[0])).unwrap();
        settings.as_object().unwrap().iter().map(|(key, value)| (key.clone(), value.as_f64().map_or(value.clone(), |number| json!(shown(number))))).collect()
    });
    compare(&cases, "forcesOf", |a| forces_out(forces_of(&parse_wiki_graph_settings(&a[0]))));
    compare(&cases, "nodeSize", |a| json!(shown(node_size(float(&a[0]), float(&a[1])))));
    compare(&cases, "nodeScaleAt", |a| json!(shown(node_scale_at(float(&a[0])))));
    compare(&cases, "textAlphaAt", |a| json!(shown(text_alpha_at(float(&a[0]), float(&a[1])))));
    compare(&cases, "arrowAlphaAt", |a| json!(shown(arrow_alpha_at(float(&a[0])))));
    compare(&cases, "labelFontSize", |a| json!(shown(label_font_size(float(&a[0])))));
    compare(&cases, "ease", |a| json!(shown(ease(float(&a[0]), float(&a[1]), EASE_KEEP))));
    compare(&cases, "easeKeep", |a| json!(shown(ease(float(&a[0]), float(&a[1]), ZOOM_KEEP))));
    compare(&cases, "clampScale", |a| json!(shown(clamp_scale(float(&a[0])))));
    for case in cases["wheelZoomFactor"].as_array().unwrap() {
        let (found, expected) = (wheel_zoom_factor(float(&case[0]), float(&case[1]) as u32), float(&case[2]));
        assert!(found.to_bits().abs_diff(expected.to_bits()) <= 1, "wheelZoomFactor{case} -> {found}");
    }
    compare(&cases, "nodeWeights", |a| {
        let edges: Vec<WikiGraphEdge> = serde_json::from_value(a[1].clone()).unwrap();
        json!(node_weights(int(&a[0]) as usize, &edges))
    });
    compare(&cases, "snapshot", |a| json!(wiki_graph_snapshot_schema().accepts(&a[0])));
}

fn point(value: &Value) -> Vec2 {
    Vec2 { x: float(&value[0]), y: float(&value[1]) }
}

fn seen(layout: &WikiForceLayout) -> Value {
    let points: Vec<String> = layout.positions().iter().map(|point| format!("{},{}", shown(point.x), shown(point.y))).collect();
    json!([shown(layout.alpha()), layout.is_settled(), points])
}

#[test]
fn force_layout_matches_the_original() {
    compare(&golden("force-layout"), "layout", |a| {
        let count = int(&a[0]) as usize;
        let edges: Vec<WikiGraphEdge> = serde_json::from_value(a[1].clone()).unwrap();
        let forces = a[2].as_array().map(|forces| WikiForces {
            center_strength: float(&forces[0]),
            repel_strength: float(&forces[1]),
            link_strength: float(&forces[2]),
            link_distance: float(&forces[3]),
        });
        let options = WikiForceLayoutOptions {
            seed: a[3].as_str().map(|seed| seed.parse::<u128>().unwrap() as u64),
            forces,
            positions: a[5].as_array().map(|points| points.iter().map(|each| (!each.is_null()).then(|| point(each))).collect()),
            alpha: (!a[4].is_null()).then(|| float(&a[4])),
        };
        let mut layout = WikiForceLayout::new(count, &edges, options);
        let first = seen(&layout);
        if count > 1 {
            layout.fix(1, Vec2 { x: 12.5, y: -7.0 });
        }
        for _ in 0..3 {
            layout.tick();
        }
        let early = seen(&layout);
        layout.unfix(1);
        layout.set_alpha_target(0.1);
        for _ in 0..int(&a[6]) {
            layout.tick();
        }
        layout.set_alpha_target(0.0);
        layout.set_forces(WikiForces { center_strength: 0.2, repel_strength: 500.0, link_strength: 0.5, link_distance: 100.0 });
        layout.reheat(REHEAT_ALPHA);
        for _ in 0..5 {
            layout.tick();
        }
        json!([first, early, seen(&layout)])
    });
}

#[test]
fn vault_rules_match_the_original() {
    let parsed = |text: &str| parse_vault_rules(text).map_or_else(|error| json!({ "error": error }), |rules| json!({ "rules": rules }));
    compare(&golden("vault-rules"), "texts", |a| parsed(a[0].as_str().unwrap()));
    compare(&golden("vault-rules"), "patterns", |a| {
        let mut rules = golden("vault-rules")["parseVaultRules"][0][0].clone();
        rules["wiki"]["slug"] = a[0].clone();
        parsed(&rules.to_string())
    });
    compare(&golden("vault-rules"), "parseVaultRules", |a| match parse_vault_rules(&a[0].to_string()) {
        Ok(rules) => json!({ "rules": rules, "frame": vault_frame(&rules) }),
        Err(error) => json!({ "error": error }),
    });
}
