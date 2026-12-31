use soguem_ui::panes::{
    PaneLayout, RatioBounds, SavedPanes, clamp_ratio, close_pane, cycle_focus, focused_section, normalize_panes, open_section, ratio_bounds, single_pane,
    start_panes,
};

fn panes(sections: &[&str], focus: usize, ratio: f64) -> PaneLayout {
    PaneLayout { sections: sections.iter().map(|&section| section.to_owned()).collect(), focus, ratio }
}

fn split(left: &str, right: &str, focus: usize) -> PaneLayout {
    panes(&[left, right], focus, 0.5)
}

fn saved(sections: &[&str], ratio: f64) -> SavedPanes {
    SavedPanes { sections: sections.iter().map(|&section| section.to_owned()).collect(), ratio }
}

#[test]
fn 켜면_첫_화면_세션_이_앞에_선다_남긴_탭이_다른_것이어도() {
    assert_eq!(start_panes(None, None, "session"), single_pane("session"));
    assert_eq!(start_panes(Some(&saved(&["wiki"], 0.3)), None, "session"), panes(&["session"], 0, 0.3));
    assert_eq!(start_panes(Some(&saved(&["wiki", "git"], 0.3)), None, "session"), panes(&["session"], 0, 0.3));
}

#[test]
fn 남긴_분할에_첫_화면이_있으면_그_배치_그대로_그_칸이_포커스를_받는다() {
    assert_eq!(start_panes(Some(&saved(&["wiki", "session"], 0.4)), None, "session"), panes(&["wiki", "session"], 1, 0.4));
    assert_eq!(start_panes(Some(&saved(&["session", "git"], 0.6)), None, "session"), panes(&["session", "git"], 0, 0.6));
}

#[test]
fn 주소의_탭이_있으면_그_탭이_첫_화면을_대신한다() {
    assert_eq!(start_panes(None, Some("git"), "session"), single_pane("git"));
    assert_eq!(start_panes(Some(&saved(&["session", "git"], 0.5)), Some("git"), "session"), panes(&["session", "git"], 1, 0.5));
    assert_eq!(start_panes(Some(&saved(&["session", "wiki"], 0.5)), Some("git"), "session"), panes(&["git"], 0, 0.5));
}

#[test]
fn 그냥_열면_포커스_칸의_탭을_바꾼다() {
    assert_eq!(open_section(&single_pane("git"), "session", false), single_pane("session"));
    assert_eq!(open_section(&split("git", "session", 1), "meetings", false), split("git", "meetings", 1));
}

#[test]
fn 옆에_열면_다른_칸에_열고_그_칸이_포커스를_받는다() {
    assert_eq!(open_section(&single_pane("git"), "session", true), split("git", "session", 1));
    assert_eq!(open_section(&split("git", "session", 0), "meetings", true), split("git", "meetings", 1));
    assert_eq!(open_section(&split("git", "session", 1), "meetings", true), split("meetings", "session", 0));
}

#[test]
fn 이미_어느_칸에_열린_탭이면_바꾸지_않고_그_칸으로_포커스만_옮긴다() {
    assert_eq!(open_section(&split("git", "session", 0), "session", false), split("git", "session", 1));
    assert_eq!(open_section(&split("git", "session", 0), "session", true), split("git", "session", 1));
    let single = single_pane("git");
    assert_eq!(open_section(&single, "git", true), single);
}

#[test]
fn 칸을_빼면_남은_칸이_주_칸이_되고_포커스를_받는다() {
    assert_eq!(close_pane(&split("git", "session", 1), 0), single_pane("session"));
    assert_eq!(close_pane(&split("git", "session", 1), 1), single_pane("git"));
    let single = single_pane("git");
    assert_eq!(close_pane(&single, 0), single);
}

#[test]
fn 포커스는_끝에서_처음으로_돈다() {
    assert_eq!(cycle_focus(&split("git", "session", 1), 1).focus, 0);
    assert_eq!(cycle_focus(&split("git", "session", 0), -1).focus, 1);
    assert_eq!(focused_section(&split("git", "session", 1)), "session");
}

#[test]
fn 켜지_않은_탭을_빼고_포커스는_남은_탭을_따라간다() {
    let shows = |id: &str| id != "git";
    assert_eq!(normalize_panes(&split("git", "session", 1), shows, "settings"), single_pane("session"));
    assert_eq!(normalize_panes(&single_pane("git"), shows, "settings"), single_pane("settings"));
}

#[test]
fn 겹친_탭은_하나로_접는다() {
    assert_eq!(normalize_panes(&split("session", "session", 1), |_| true, "settings"), single_pane("session"));
}

#[test]
fn 두_칸이_모두_320px_이상이고_영점15_영점85_안이다() {
    assert_eq!(ratio_bounds(600.0), None);
    assert_eq!(ratio_bounds(1000.0), Some(RatioBounds { min: 0.32, max: 1.0 - 0.32 }));
    assert_eq!(ratio_bounds(4000.0), Some(RatioBounds { min: 0.15, max: 0.85 }));
    assert_eq!(clamp_ratio(0.05, 1000.0), 0.32);
    assert_eq!(clamp_ratio(0.95, 4000.0), 0.85);
    assert_eq!(clamp_ratio(f64::NAN, 1000.0), 0.5);
}
