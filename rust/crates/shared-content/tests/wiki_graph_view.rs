use std::f64::consts::FRAC_1_SQRT_2;

use jskit::num::Num;
use serde_json::{Value, json};
use shared_content::*;

fn close(found: f64, expected: f64, digits: i32) {
    assert!((found - expected).abs() < 10f64.powi(-digits) / 2.0, "{found} is not close to {expected}");
}

#[test]
fn 기본값은_옵시디언의_graph_json_기본값과_같다() {
    let settings = &*DEFAULT_WIKI_GRAPH_SETTINGS;
    close(settings.center_strength.0, 0.518_713_248_970_312, 12);
    let expected = json!({
        "search": "", "hideUnresolved": false, "showOrphans": true,
        "showArrow": false, "textFadeMultiplier": 0, "nodeSizeMultiplier": 1, "lineSizeMultiplier": 1,
        "centerStrength": settings.center_strength, "repelStrength": 10, "linkStrength": 1, "linkDistance": 250,
    });
    assert_eq!(serde_json::to_value(settings).unwrap(), expected);
}

#[test]
fn 슬라이더_값에서_힘으로_중심_링크는_지수_곡선_반발은_세제곱_거리는_그대로() {
    let forces = forces_of(&DEFAULT_WIKI_GRAPH_SETTINGS);
    close(forces.center_strength, 0.1, 12);
    assert_eq!((forces.repel_strength, forces.link_strength, forces.link_distance), (1000.0, 1.0, 250.0));
    let edges = forces_of(&WikiGraphSettings {
        center_strength: Num(0.0),
        repel_strength: Num(20.0),
        link_strength: Num(0.5),
        link_distance: Num(30.0),
        ..WikiGraphSettings::default()
    });
    assert_eq!(edges.center_strength, 0.0);
    assert_eq!(edges.repel_strength, 8000.0);
    close(edges.link_strength, (0.1 - 0.01) / 0.99, 12);
}

#[test]
fn 저장된_값은_범위를_넘으면_자르고_깨진_값은_기본으로_모르는_키는_버린다() {
    let parsed =
        parse_wiki_graph_settings(&json!({ "repelStrength": 99, "linkDistance": "x", "textFadeMultiplier": -9, "search": 3, "showArrow": true, "legacy": 1 }));
    let expected = WikiGraphSettings { repel_strength: Num(20.0), text_fade_multiplier: Num(-3.0), show_arrow: true, ..WikiGraphSettings::default() };
    assert_eq!(parsed, expected);
    assert_eq!(parse_wiki_graph_settings(&Value::Null), *DEFAULT_WIKI_GRAPH_SETTINGS);
    assert_eq!(parse_wiki_graph_settings(&json!("깨진 값")), *DEFAULT_WIKI_GRAPH_SETTINGS);
}

#[test]
fn 노드_무게는_나가는_링크와_들어오는_링크의_합이고_서로_건_쌍은_양쪽에_2() {
    let edge = |source, target, mutual| WikiGraphEdge { source, target, mutual };
    assert_eq!(node_weights(3, &[edge(0, 1, Some(true)), edge(2, 0, None)]), [3.0, 2.0, 1.0]);
    assert_eq!(node_weights(1, &[edge(0, 5, None)]), [0.0]);
}

#[test]
fn 노드_크기는_무게의_제곱근을_8에서_30으로_자르고_배수를_곱한다() {
    assert_eq!(node_size(0.0, 1.0), 8.0);
    assert_eq!(node_size(6.0, 1.0), 8.0);
    assert_eq!(node_size(15.0, 1.0), 12.0);
    assert_eq!(node_size(99.0, 1.0), 30.0);
    assert_eq!(node_size(10_000.0, 1.0), 30.0);
    assert_eq!(node_size(15.0, 2.5), 30.0);
}

#[test]
fn 노드와_글자는_배율의_제곱근으로만_커진다() {
    assert_eq!(node_scale_at(1.0), 1.0);
    assert_eq!(node_scale_at(4.0), 0.5);
    assert_eq!(8.0 * node_scale_at(4.0) * 4.0, 16.0);
    assert_eq!(label_font_size(8.0), 16.0);
    assert_eq!(label_font_size(30.0), 21.5);
}

#[test]
fn 라벨은_배율_절반_아래에서_사라지고_1에서_다_보인다() {
    assert_eq!(text_alpha_at(0.5, 0.0), 0.0);
    assert_eq!(text_alpha_at(0.25, 0.0), 0.0);
    assert_eq!(text_alpha_at(1.0, 0.0), 1.0);
    assert_eq!(text_alpha_at(8.0, 0.0), 1.0);
    close(text_alpha_at(FRAC_1_SQRT_2, 0.0), 0.5, 12);
    assert_eq!(text_alpha_at(1.0, 1.0), 0.0);
    assert_eq!(text_alpha_at(2.0, 1.0), 1.0);
    assert_eq!(text_alpha_at(0.25, -3.0), 1.0);
}

#[test]
fn 화살표는_배율_0_3_아래에서_그리지_않는다() {
    assert_eq!(arrow_alpha_at(0.3), 0.0);
    close(arrow_alpha_at(0.55), 0.5, 12);
    assert_eq!(arrow_alpha_at(0.8), 1.0);
}

#[test]
fn 값은_프레임마다_목표로_10퍼센트_다가가고_줌은_15퍼센트() {
    close(ease(0.0, 1.0, EASE_KEEP), 0.1, 12);
    close(ease(1.0, 0.2, EASE_KEEP), 0.92, 12);
    close(ease(1.0, 2.0, 0.85), 1.15, 12);
}

#[test]
fn 휠_한_칸에_1_5배이고_배율은_128분의_1에서_8() {
    close(wheel_zoom_factor(-120.0, 0), 1.5, 12);
    close(wheel_zoom_factor(120.0, 0), 1.0 / 1.5, 12);
    close(wheel_zoom_factor(-3.0, 1), 1.5, 12);
    assert_eq!(clamp_scale(100.0), MAX_SCALE);
    assert_eq!(clamp_scale(0.0), MIN_SCALE);
    assert_eq!(MAX_SCALE, 8.0);
    assert_eq!(MIN_SCALE, 1.0 / 128.0);
}
