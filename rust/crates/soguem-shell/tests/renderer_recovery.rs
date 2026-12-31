use soguem_shell::RendererRecovery;

#[test]
fn 화면이_내려가면_일_분_안에_세_번까지_다시_싣는다() {
    let recovery = RendererRecovery::new("앱");
    for now in [0, 1_000, 2_000] {
        let gone = recovery.renderer_gone(now, "crashed");
        assert!(gone.reload);
        assert_eq!(gone.log, "앱 화면의 렌더러가 내려가 다시 싣습니다(crashed)");
    }
    let gone = recovery.renderer_gone(3_000, "crashed");
    assert!(!gone.reload);
    assert_eq!(gone.log, "앱 화면이 60초 안에 3번 넘게 내려가 다시 싣지 않습니다(crashed)");
}

#[test]
fn 일_분이_지난_실패는_세지_않는다() {
    let recovery = RendererRecovery::new("위젯");
    for now in [0, 1_000, 2_000] {
        assert!(recovery.renderer_gone(now, "crashed").reload);
    }
    assert!(!recovery.renderer_gone(60_000, "crashed").reload);
    assert!(recovery.renderer_gone(60_001, "crashed").reload);
    assert!(!recovery.renderer_gone(60_002, "crashed").reload);
}
