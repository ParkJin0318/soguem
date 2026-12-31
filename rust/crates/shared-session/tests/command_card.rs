mod support;

use serde_json::json;
use shared_session::*;
use support::*;

#[test]
fn 머리와_묶음과_막대와_줄을_차례대로_적는다() {
    let card: CommandCard = read(&json!({
        "command": "/usage", "title": "사용량", "sections": [
            { "heading": "요금제 한도", "meters": [{ "label": "주간 · 전체 모델", "fraction": 0.41, "value": "41% 사용", "detail": "12월 3일 00:00 초기화" }] },
            { "heading": "이 세션", "rows": [{ "label": "비용", "value": "$1.20" }], "note": "안내" },
        ],
    }));
    assert_eq!(card_text(&card), "사용량\n\n요금제 한도\n주간 · 전체 모델: 41% 사용 (12월 3일 00:00 초기화)\n\n이 세션\n비용: $1.20\n안내");
}

#[test]
fn 앱이_스스로_돌린_세션의_이름을_적는다() {
    korean();
    assert_eq!(origin_display_name(ClaudeSessionOrigin::AppHeadless), "앱 자동 실행");
}
