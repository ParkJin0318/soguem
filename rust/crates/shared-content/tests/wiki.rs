use shared_content::*;

fn edges(pairs: &[(i64, i64)]) -> Vec<WikiGraphEdge> {
    pairs.iter().map(|&(source, target)| WikiGraphEdge { source, target, mutual: None }).collect()
}

fn distance(a: Vec2, b: Vec2) -> f64 {
    let (dx, dy) = (a.x - b.x, a.y - b.y);
    (dx * dx + dy * dy).sqrt()
}

fn settle(layout: &mut WikiForceLayout) -> Vec<Vec2> {
    while layout.tick() {}
    layout.positions()
}

fn layout(count: usize, pairs: &[(i64, i64)]) -> WikiForceLayout {
    WikiForceLayout::new(count, &edges(pairs), WikiForceLayoutOptions::default())
}

#[test]
fn korean_heading_with_removed_chars() {
    assert_eq!(slug("디자인 시안 2026-06-25 반팝업 전환 · 연락처 등록 화면"), "디자인-시안-2026-06-25-반팝업-전환--연락처-등록-화면");
}

#[test]
fn lowercases_and_keeps_underscore() {
    assert_eq!(slug("API Spec_v2"), "api-spec_v2");
}

#[test]
fn duplicate_headings_get_suffix() {
    assert_eq!(slugs_for_headings(&["개요", "개요", "개요"]), ["개요", "개요-1", "개요-2"]);
}

#[test]
fn open_clears_forward() {
    let mut nav = new_wiki_history();
    open_page(&mut nav, "a");
    open_page(&mut nav, "b");
    go_back(&mut nav);
    assert!(can_go_forward(&nav));
    open_page(&mut nav, "c");
    assert!(!can_go_forward(&nav));
    assert_eq!(nav.current.as_deref(), Some("c"));
}

#[test]
fn back_forward_round_trip() {
    let mut nav = new_wiki_history();
    open_page(&mut nav, "a");
    open_page(&mut nav, "b");
    go_back(&mut nav);
    assert_eq!(nav.current.as_deref(), Some("a"));
    go_forward(&mut nav);
    assert_eq!(nav.current.as_deref(), Some("b"));
}

#[test]
fn boundaries_and_same_page_no_op() {
    let mut nav = new_wiki_history();
    assert!(!can_go_back(&nav) && !can_go_forward(&nav));
    go_back(&mut nav);
    go_forward(&mut nav);
    assert_eq!(nav.current, None);
    open_page(&mut nav, "a");
    open_page(&mut nav, "a");
    assert!(!can_go_back(&nav));
}

#[test]
fn expands_all_ancestors() {
    assert_eq!(ancestor_directories("wiki/specs/foo/spec.md"), ["wiki", "wiki/specs", "wiki/specs/foo"]);
    assert_eq!(ancestor_directories("wiki/index.md"), ["wiki"]);
    assert_eq!(ancestor_directories("index.md"), [""; 0]);
}

#[test]
fn linked_pair_settles_near_link_distance() {
    let positions = settle(&mut layout(2, &[(0, 1)]));
    let length = distance(positions[0], positions[1]);
    assert!(length > 200.0 && length < 300.0, "{length}");
}

#[test]
fn 링크_거리를_줄이면_링크가_짧아지고_반발을_키우면_늘어난다() {
    let base = WikiForces { center_strength: 0.1, repel_strength: 1000.0, link_strength: 1.0, link_distance: 250.0 };
    let length = |forces: WikiForces, edges: &[WikiGraphEdge]| {
        let positions = settle(&mut WikiForceLayout::new(2, edges, WikiForceLayoutOptions { forces: Some(forces), ..Default::default() }));
        distance(positions[0], positions[1])
    };
    let one = edges(&[(0, 1)]);
    assert!(length(WikiForces { link_distance: 150.0, ..base }, &one) < length(base, &one) - 50.0);
    assert!(length(WikiForces { repel_strength: 8000.0, ..base }, &one) > 250.0);
    assert!((length(base, &[WikiGraphEdge { source: 0, target: 1, mutual: Some(true) }]) - length(base, &one)).abs() < 0.5);
}

#[test]
fn collision_keeps_nodes_apart() {
    let pairs: Vec<(i64, i64)> = (0..12).flat_map(|i| (i + 1..12).map(move |j| (i, j))).collect();
    let forces = WikiForces { center_strength: 1.0, repel_strength: 1.0, link_strength: 1.0, link_distance: 30.0 };
    let positions = settle(&mut WikiForceLayout::new(12, &edges(&pairs), WikiForceLayoutOptions { forces: Some(forces), ..Default::default() }));
    let closest = pairs.iter().map(|&(i, j)| distance(positions[i as usize], positions[j as usize])).fold(f64::INFINITY, f64::min);
    assert!(closest > 90.0, "{closest}");
}

#[test]
fn same_input_produces_identical_positions() {
    let pairs = [(0, 1), (1, 2), (2, 3), (4, 5)];
    let (mut first, mut second) = (layout(8, &pairs), layout(8, &pairs));
    assert_eq!(first.positions(), second.positions());
    for _ in 0..120 {
        first.tick();
        second.tick();
    }
    assert_eq!(first.positions(), second.positions());
}

#[test]
fn settles_within_budget_and_stays_finite() {
    let mut layout = layout(5, &[(0, 1), (1, 2)]);
    let mut ticks = 0;
    while layout.tick() {
        ticks += 1;
        if ticks > 400 {
            break;
        }
    }
    assert!(layout.is_settled());
    assert!(ticks <= 400);
    assert!(layout.positions().iter().all(|point| point.x.is_finite() && point.y.is_finite()));
}

#[test]
fn fixed_node_does_not_move() {
    let mut layout = layout(4, &[(0, 1)]);
    let pinned = Vec2 { x: 120.0, y: -40.0 };
    layout.fix(0, pinned);
    assert_eq!(layout.positions()[0], pinned);
    for _ in 0..100 {
        layout.tick();
    }
    assert_eq!(layout.positions()[0], pinned);
    layout.unfix(0);
    layout.reheat(REHEAT_ALPHA);
    layout.tick();
    assert_ne!(layout.positions()[0], pinned);
}

#[test]
fn alpha_target_keeps_simulation_warm() {
    let mut layout = layout(3, &[(0, 1)]);
    layout.set_alpha_target(0.3);
    for _ in 0..1000 {
        assert!(layout.tick());
    }
    assert!((layout.alpha() - 0.3).abs() < 0.005);
    layout.set_alpha_target(0.0);
    settle(&mut layout);
    assert!(layout.is_settled());
}

#[test]
fn carried_positions_survive_and_new_nodes_seed_near_neighbours() {
    let anchor = Vec2 { x: 5000.0, y: -3000.0 };
    let options = WikiForceLayoutOptions { positions: Some(vec![Some(anchor), None, None]), alpha: Some(0.3), ..Default::default() };
    let layout = WikiForceLayout::new(3, &edges(&[(0, 1)]), options);
    let positions = layout.positions();
    let (kept, linked, loose) = (positions[0], positions[1], positions[2]);
    assert_eq!(kept, anchor);
    let side = (3600.0f64 * 2.0).sqrt();
    assert!((linked.x - anchor.x).abs() <= side / 2.0);
    assert!((linked.y - anchor.y).abs() <= side / 2.0);
    assert!(loose.x.hypot(loose.y) >= anchor.x.hypot(anchor.y));
    assert_eq!(layout.alpha(), 0.3);
}

#[test]
fn keeps_path_shape_for_ladder() {
    assert_eq!(wikilink_target("insights/foo").as_deref(), Some("insights/foo"));
    assert_eq!(wikilink_target("insights/foo.md").as_deref(), Some("insights/foo"));
    assert_eq!(wikilink_target("  spec  ").as_deref(), Some("spec"));
    assert_eq!(wikilink_target("diagram.pdf"), None);
    assert_eq!(wikilink_target(""), None);
    assert_eq!(stem_key("insights/Foo"), "foo");
}

#[test]
fn 확장자로_종류를_가르고_대소문자와_무관하며_모르는_것은_없다() {
    assert_eq!(wiki_file_kind("raw/a_imgs/p001.jpg"), Some(WikiFileKind::Image));
    assert_eq!(wiki_file_kind("raw/그림 (1).PNG"), Some(WikiFileKind::Image));
    assert_eq!(wiki_file_kind("raw/logo.svg"), Some(WikiFileKind::Image));
    assert_eq!(wiki_file_kind("raw/슬라이드.html"), None);
    assert_eq!(wiki_file_kind("wiki/a.md"), None);
    assert_eq!(wiki_file_kind("raw/data.json"), Some(WikiFileKind::Text));
    assert_eq!(wiki_file_kind("eval/run.PY"), Some(WikiFileKind::Text));
    assert_eq!(text_language("eval/run.PY"), Some("python"));
    assert_eq!(text_language("raw/a.png"), None);
    assert_eq!(wiki_file_kind("raw/report.pdf"), None);
    assert_eq!(wiki_file_kind("raw/png"), None);
}

#[test]
fn 문서_형식은_마크다운과_html이고_대소문자와_무관하다() {
    assert_eq!(wiki_document_format("wiki/a.md"), Some(WikiDocumentFormat::Markdown));
    assert_eq!(wiki_document_format("wiki/a.MD"), Some(WikiDocumentFormat::Markdown));
    assert_eq!(wiki_document_format("raw/슬라이드.html"), Some(WikiDocumentFormat::Html));
    assert_eq!(wiki_document_format("raw/page.HTM"), Some(WikiDocumentFormat::Html));
    assert_eq!(wiki_document_format("raw/a.png"), None);
    assert_eq!(wiki_document_format("raw/md"), None);
}

#[test]
fn 그림의_미디어_타입() {
    assert_eq!(image_media_type("a.jpg"), Some("image/jpeg"));
    assert_eq!(image_media_type("a.JPEG"), Some("image/jpeg"));
    assert_eq!(image_media_type("a.webp"), Some("image/webp"));
    assert_eq!(image_media_type("a.svg"), Some("image/svg+xml"));
    assert_eq!(image_media_type("a.html"), None);
}
