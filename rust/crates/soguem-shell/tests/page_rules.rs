use std::borrow::Cow;
use std::path::Path;

use soguem_shell::{Navigation, asset_file, event_script, hash_script, judge_navigation, judge_new_window, page_url, readable_drag_regions};
use tauri::Url;

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

#[test]
fn 화면은_제_주소나_개발_주소에서_열고_위젯은_해시로_가른다() {
    assert_eq!(page_url(None, None).unwrap().as_str(), "tauri://localhost/");
    assert_eq!(page_url(None, Some("widget")).unwrap().as_str(), "tauri://localhost/#/widget");
    assert_eq!(page_url(Some("http://localhost:5173"), Some("widget")).unwrap().as_str(), "http://localhost:5173/#/widget");
    assert!(page_url(Some("5173"), None).is_err());
}

#[test]
fn 화면_안의_해시만_바뀌고_바깥_주소는_브라우저로_연다() {
    let page = url("tauri://localhost/");
    assert_eq!(judge_navigation(&page, &url("tauri://localhost/#/sessions/1")), Navigation::Allow);
    assert_eq!(judge_navigation(&page, &url("https://example.com/")), Navigation::OpenExternally);
    assert_eq!(judge_navigation(&page, &url("file:///etc/passwd")), Navigation::Refuse);
    assert_eq!(judge_navigation(&page, &url("tauri://localhost/other")), Navigation::Refuse);
    let development = url("http://localhost:5173/");
    assert_eq!(judge_navigation(&development, &url("http://localhost:5173/#/widget")), Navigation::Allow);
}

#[test]
fn 새_창은_열지_않고_웹과_메일_주소만_밖으로_보낸다() {
    assert_eq!(judge_new_window(&url("https://example.com/")), Navigation::OpenExternally);
    assert_eq!(judge_new_window(&url("mailto:a@example.com")), Navigation::OpenExternally);
    assert_eq!(judge_new_window(&url("file:///etc/passwd")), Navigation::Refuse);
    assert_eq!(judge_new_window(&url("javascript:alert(1)")), Navigation::Refuse);
}

#[test]
fn 화면에_보내는_말은_글자_그대로_들어간다() {
    assert_eq!(event_script("core-up", &serde_json::json!({ "token": "a\"b" })), r#"window.__soguemShellEmit?.("core-up", {"token":"a\"b"})"#);
    assert_eq!(hash_script("#/설정\""), r##"location.hash = "#/설정\"""##);
}

#[test]
fn 화면_폴더_밖의_파일은_주지_않는다() {
    let folder = Path::new("/ui");
    assert_eq!(asset_file(folder, "/assets/app.js").as_deref(), Some(Path::new("/ui/assets/app.js")));
    assert_eq!(asset_file(folder, "/../secret"), None);
    assert_eq!(asset_file(folder, "assets/../../secret"), None);
}

#[test]
fn 창을_끄는_자리는_화면이_읽을_수_있는_이름으로_바꾼다() {
    let css = Cow::Borrowed(b".bar{-webkit-app-region:drag}".as_slice());
    assert_eq!(&*readable_drag_regions("/assets/app.css", css.clone()), b".bar{--app-region:drag}");
    assert_eq!(&*readable_drag_regions("/assets/app.js", css.clone()), &*css);
}
