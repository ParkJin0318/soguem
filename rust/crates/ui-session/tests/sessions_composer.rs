mod support;

use std::cell::Cell;
use std::rc::Rc;

use indexmap::IndexMap;
use serde_json::json;
use shared_protocol::{ComposerInjection, PromptHistoryItem, WireImage, session_composer_topic};
use shared_session::{AttachedFile, AttachedSnippet};
use ui_base::{Core, DaemonClient, Incoming};
use ui_session::attachments::{IMAGE_LIMIT, IncomingData, IncomingFile, sort_incoming};
use ui_session::composer_state::{ComposerMenuKind, ComposerPicker, ComposerState, composer_state, filters_by_draft, retain_composer_injections};
use ui_session::local::{LocalImage, base64_from_bytes};
use ui_session::selection_watch::SelectionWatch;

fn entry(display: &str) -> PromptHistoryItem {
    PromptHistoryItem { display: display.to_owned(), pastes: None }
}

fn remember(composer: &ComposerState, text: &str) {
    composer.remember(text, IndexMap::new());
}

fn file(path: &str, directory: bool) -> AttachedFile {
    AttachedFile { path: path.to_owned(), directory }
}

fn snippet(label: Option<&str>, text: &str) -> AttachedSnippet {
    AttachedSnippet { label: label.map(str::to_owned), text: text.to_owned() }
}

fn draft(text: &str) -> ComposerInjection {
    ComposerInjection { draft: text.to_owned(), ..ComposerInjection::default() }
}

fn paths(composer: &ComposerState) -> Vec<String> {
    composer.snapshot().files.iter().map(|file| file.path.clone()).collect()
}

fn quotes(composer: &ComposerState) -> Vec<String> {
    composer.snapshot().snippets.iter().map(|snippet| snippet.text.clone()).collect()
}

#[test]
fn 입력란이_비었거나_불러온_글_위에서만_위아래로_회상한다() {
    let composer = ComposerState::new();
    assert!(!composer.recall(true));
    remember(&composer, "하나");
    remember(&composer, "");
    remember(&composer, "둘");
    composer.edit("쓰던 글");
    assert!(!composer.recall(true));
    composer.edit("");
    assert!(composer.recall(true));
    assert_eq!(composer.draft(), "둘");
    assert!(composer.recall(true));
    assert_eq!(composer.draft(), "하나");
    assert!(composer.recall(true));
    assert_eq!(composer.draft(), "하나");
    assert!(composer.recall(false));
    assert_eq!(composer.draft(), "둘");
    assert!(composer.recall(false));
    assert_eq!(composer.draft(), "");
}

#[test]
fn 사람이_고치면_회상_위치를_잊는다() {
    let composer = ComposerState::new();
    remember(&composer, "하나");
    composer.recall(true);
    composer.edit("하나 고침");
    assert!(!composer.recall(true));
    assert_eq!(composer.draft(), "하나 고침");
}

#[test]
fn 최근_100개만_기억한다() {
    let composer = ComposerState::new();
    for index in 0..110 {
        remember(&composer, &format!("글 {index}"));
    }
    for _ in 0..120 {
        composer.recall(true);
    }
    assert_eq!(composer.draft(), "글 10");
}

#[test]
fn 입력_이력을_앞에_한_번만_깔고_이_입력란에서_보낸_글은_그_뒤에_둔다() {
    let composer = ComposerState::new();
    remember(&composer, "앱에서 보낸 글");
    composer.seed_history(vec![entry("터미널 1"), entry("터미널 2")]);
    composer.seed_history(vec![entry("터미널 1"), entry("터미널 2")]);
    let recalled: Vec<String> = (0..4)
        .map(|_| {
            composer.recall(true);
            composer.draft()
        })
        .collect();
    assert_eq!(recalled, ["앱에서 보낸 글", "터미널 2", "터미널 1", "터미널 1"]);
}

#[test]
fn 주입은_갈아끼우거나_앞에_붙이고_포커스를_요청한다() {
    let composer = ComposerState::new();
    let notified = Rc::new(Cell::new(0));
    let count = Rc::clone(&notified);
    let _held = composer.subscribe(move || count.set(count.get() + 1));
    composer.inject(draft("제안"));
    assert_eq!(composer.snapshot().draft, "제안");
    assert_eq!(composer.snapshot().focus_request, 1);
    composer.inject(ComposerInjection { prepend: Some(true), ..draft("대기하던 글") });
    assert_eq!(composer.snapshot().draft, "대기하던 글\n제안");
    composer.set_draft("");
    composer.inject(ComposerInjection { prepend: Some(true), ..draft("빈 입력란에") });
    assert_eq!(composer.snapshot().draft, "빈 입력란에");
    assert_eq!(notified.get(), 4);
}

#[test]
fn 첨부_미리보기는_data_url_이다() {
    let bytes = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let base64 = base64_from_bytes(&bytes);
    let picked = LocalImage::new("p".to_owned(), "image/png".to_owned(), bytes.clone());
    assert_eq!(&*picked.data, bytes);
    assert_eq!(&*picked.preview_url, format!("data:image/png;base64,{base64}"));

    let composer = ComposerState::new();
    let image = WireImage { id: "i1".to_owned(), media_type: "image/jpeg".to_owned(), data: base64.clone() };
    composer.inject(ComposerInjection { images: Some(vec![image]), ..draft("") });
    let previews: Vec<String> = composer.snapshot().images.iter().map(|image| image.preview_url.to_string()).collect();
    assert_eq!(previews, [format!("data:image/jpeg;base64,{base64}")]);
    composer.remove_image("i1");
    assert!(composer.snapshot().images.is_empty());
}

#[test]
fn 경로_칩은_같은_경로를_한_번만_그림은_상한까지만_붙고_보관함과_주입이_칩째_옮긴다() {
    let composer = ComposerState::new();
    assert!(composer.is_empty());
    composer.add_files(vec![file("/a/x.pdf", false), file("/a/x.pdf", false), file("/a/dir", true)]);
    composer.add_files(vec![file("/a/dir", true)]);
    assert_eq!(paths(&composer), ["/a/x.pdf", "/a/dir"]);
    composer.add_snippet(snippet(Some("Claude 의 답"), "인용"));
    composer.add_snippet(snippet(None, "  "));
    assert_eq!(quotes(&composer), ["인용"]);
    assert!(!composer.is_empty());

    assert!(composer.toggle_stash());
    assert!(paths(&composer).is_empty() && quotes(&composer).is_empty() && composer.snapshot().stashed);
    assert!(composer.restore_stash());
    assert_eq!(composer.snapshot().files.len(), 2);

    composer.remove_file("/a/x.pdf");
    composer.remove_snippet(&composer.snapshot().snippets[0].id);
    assert_eq!(paths(&composer), ["/a/dir"]);
    composer.inject(ComposerInjection {
        prepend: Some(true),
        files: Some(vec![file("/a/dir", true), file("/b.txt", false)]),
        snippets: Some(vec![snippet(None, "q")]),
        ..draft("꺼낸 글")
    });
    assert_eq!(paths(&composer), ["/a/dir", "/b.txt"]);
    assert_eq!(quotes(&composer), ["q"]);
    composer.set_draft("");
    composer.inject(ComposerInjection { if_empty: Some(true), ..draft("되돌릴 글") });
    assert_eq!(composer.draft(), "");
    composer.clear_attachments();
    assert!(composer.is_empty());

    let image = |index: usize| LocalImage::new(format!("i{index}"), "image/png".to_owned(), Vec::new());
    composer.add_images((0..IMAGE_LIMIT + 3).map(image).collect());
    assert_eq!(composer.snapshot().images.len(), IMAGE_LIMIT);
}

#[derive(Clone, Debug, PartialEq)]
struct Dropped {
    name: &'static str,
    kind: &'static str,
    path: &'static str,
}

impl IncomingData for Dropped {
    fn name(&self) -> String {
        self.name.to_owned()
    }

    fn media_type(&self) -> String {
        self.kind.to_owned()
    }

    fn size(&self) -> f64 {
        4.0
    }
}

#[test]
fn 들어온_파일은_실을_그림과_경로로_가르고_경로가_없으면_까닭을_남긴다() {
    support::korean();
    let dropped = |name, kind, path| Dropped { name, kind, path };
    let png = dropped("a.png", "image/png", "");
    let incoming = [
        (png.clone(), false),
        (dropped("b.heic", "image/heic", "/p/b.heic"), false),
        (dropped("c.svg", "image/svg+xml", ""), false),
        (dropped("d.pdf", "application/pdf", "/p/d.pdf"), false),
        (dropped("e.txt", "text/plain", ""), false),
        (dropped("src", "", "/p/src"), true),
    ];
    let sorted = sort_incoming(incoming.map(|(file, directory)| IncomingFile { file, directory }).into(), |file| file.path.to_owned());
    assert_eq!(sorted.images, [png]);
    assert_eq!(sorted.files, [file("/p/b.heic", false), file("/p/d.pdf", false), file("/p/src", true)]);
    assert_eq!(
        sorted.failures,
        ["PNG·JPEG·GIF·WebP 가 아닌 그림은 붙일 수 없습니다 · c.svg", "디스크 경로가 없는 파일은 붙일 수 없습니다. Finder 에서 끌어 놓으십시오 · e.txt",]
    );
}

#[test]
fn 패널을_열면_막대_메뉴는_닫힌다() {
    let composer = ComposerState::new();
    composer.set_menu(Some(ComposerMenuKind::Model));
    composer.set_picker(Some(ComposerPicker::Resume));
    assert_eq!(composer.snapshot().menu, None);
    assert!(filters_by_draft(&ComposerPicker::Resume));
    assert!(filters_by_draft(&ComposerPicker::HistorySearch));
}

#[test]
fn 같은_세션을_여럿이_봐도_한_번만_주입한다() {
    let client = DaemonClient::new();
    let core = Core::new(client.clone());
    let id = format!("test-{}", shared_base::new_id());
    let first = retain_composer_injections(core, &id);
    let second = retain_composer_injections(core, &id);
    let emit = |draft: &str| {
        client.receive(Incoming::Event { topic: session_composer_topic(&id).to_string(), value: json!({ "draft": draft, "prepend": true }).into() });
    };
    emit("하나");
    assert_eq!(composer_state(&id).draft(), "하나");
    drop(first);
    emit("둘");
    assert_eq!(composer_state(&id).draft(), "둘\n하나");
    drop(second);
    emit("셋");
    assert_eq!(composer_state(&id).draft(), "둘\n하나");
}

#[test]
fn 선택은_달라졌을_때와_초점을_새로_얻었을_때만_알리고_마우스를_누르는_동안은_미룬다() {
    let watch = SelectionWatch::default();
    assert!(watch.moved((0, 0)));
    assert!(!watch.moved((0, 0)));
    assert!(watch.moved((30, 31)));
    watch.press();
    assert!(!watch.moved((5, 5)));
    watch.release();
    assert!(watch.moved((5, 5)));
    assert!(!watch.moved((5, 5)));
    watch.forget();
    assert!(watch.moved((5, 5)));
}
