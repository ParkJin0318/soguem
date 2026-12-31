mod support;

use serde_json::{Value, json};
use shared_session::*;
use support::*;

fn file(path: &str) -> AttachedFile {
    AttachedFile { path: path.to_owned(), directory: false }
}

fn folder(path: &str) -> AttachedFile {
    AttachedFile { path: path.to_owned(), directory: true }
}

fn snippet(text: &str) -> AttachedSnippet {
    AttachedSnippet { label: None, text: text.to_owned() }
}

fn labelled(label: &str, text: &str) -> AttachedSnippet {
    AttachedSnippet { label: Some(label.to_owned()), text: text.to_owned() }
}

fn split(text: &str, files: Vec<AttachedFile>, snippets: Vec<AttachedSnippet>) -> SplitAttachments {
    SplitAttachments { text: text.to_owned(), files, snippets }
}

#[test]
fn 파일은_멘션을_공백으로_이어_한_줄_폴더는_빗금으로_끝난다() {
    korean();
    assert_eq!(file_mention(&file("/a/b c.pdf")), r#"@"/a/b c.pdf""#);
    assert_eq!(file_mention(&folder("/a/dir/")), r#"@"/a/dir/""#);
    assert_eq!(file_mention(&file(r#"/a/"q".txt"#)), r#"@"/a/q.txt""#);
    assert_eq!(compose_attachments("봐 줘", &[file("/a/x.ts"), folder("/b")], &[]), "@\"/a/x.ts\" @\"/b/\"\n봐 줘");
    assert_eq!(compose_attachments("그대로", &[], &[]), "그대로");
}

#[test]
fn 인용은_attach_다음_꺾쇠_줄_이름의_줄바꿈과_닫는_꼬리표와_세로줄은_지운다() {
    korean();
    assert_eq!(snippet_block(&labelled("Claude 의 답", "하나\n\n셋")), "<!-- attach: Claude 의 답 -->\n> 하나\n> \n> 셋");
    assert_eq!(snippet_block(&labelled("a-->b|c\nd", "x")), "<!-- attach: abc d -->\n> x");
    assert_eq!(snippet_block(&snippet("x")), "<!-- attach -->\n> x");
    assert_eq!(compose_attachments("본문", &[file("/f")], &[snippet("인용")]), "@\"/f\"\n<!-- attach -->\n> 인용\n\n본문");
    assert_eq!(compose_attachments("", &[], &[snippet("a"), snippet("b")]), "<!-- attach -->\n> a\n\n<!-- attach -->\n> b");
}

#[test]
fn 뗄_때는_지은_모양으로_되돌린다_본문_한가운데의_멘션과_첨부_없는_글은_건드리지_않는다() {
    korean();
    let files = vec![file("/a/b c.pdf"), folder("/dir")];
    let snippets = vec![labelled("보낸 메시지", "첫 줄\n\n> 인용 속 인용"), snippet("둘")];
    for body in ["본문\n> 본문의 인용", ""] {
        assert_eq!(split_attachments(&compose_attachments(body, &files, &snippets)), split(body, files.clone(), snippets.clone()));
    }
    assert_eq!(split_attachments("@src/a.ts 이거 봐"), split("@src/a.ts 이거 봐", vec![], vec![]));
    assert_eq!(split_attachments(r#"이거 @"/a/b.ts" 봐"#), split(r#"이거 @"/a/b.ts" 봐"#, vec![], vec![]));
    assert_eq!(split_attachments(r#"@"/only.txt""#), split("", vec![file("/only.txt")], vec![]));
}

#[test]
fn 이름_꼬리표_여는_곳_한_줄_요약() {
    korean();
    let panel = AttachedFileTarget::Panel { path: "src/a.ts".to_owned() };
    assert_eq!(attached_file_name(&file("/a/b/report.final.PDF")), "report.final.PDF");
    assert_eq!(attached_file_label(&file("/a/b/report.final.PDF")), "PDF");
    assert_eq!(attached_file_label(&file("/a/Makefile")), "");
    assert_eq!(attached_file_label(&file("/a/.env")), "");
    assert_eq!(attached_file_label(&folder("/a/src")), "폴더");
    assert_eq!(attached_file_target(&file("/repo/src/a.ts"), Some("/repo/")), panel);
    assert_eq!(attached_file_target(&file("/repository/a.ts"), Some("/repo")), AttachedFileTarget::Reveal);
    assert_eq!(attached_file_target(&folder("/repo/src"), Some("/repo")), AttachedFileTarget::Reveal);
    assert_eq!(attached_summary(&split("본문", vec![file("/a.txt")], vec![])), "본문");
    assert_eq!(attached_summary(&split("", vec![file("/a.txt")], vec![snippet("x")])), "a.txt, 인용");
}

#[test]
fn 쌓인_글을_합치면_첨부는_모아_한_번만_앞에_단다() {
    korean();
    let merged = merged_queued(&[
        new_queued_message(compose_attachments("하나", &[file("/a")], &[])),
        new_queued_message("둘"),
        new_queued_message(compose_attachments("셋", &[folder("/c")], &[snippet("q")])),
    ]);
    assert_eq!(merged.text, "@\"/a\" @\"/c/\"\n<!-- attach -->\n> q\n\n하나\n\n둘\n\n셋");
}

fn sent() -> String {
    compose_attachments("이 둘을 견줘 줘", &[file("/w/spec.pdf")], &[labelled("Claude 의 답", "앞서 한 말")])
}

fn users(model: &ConversationModel) -> impl Iterator<Item = (&str, &ConversationItem)> {
    model.items.iter().filter_map(|item| match &item.content {
        ConversationContent::User { text } => Some((text.as_str(), item.as_ref())),
        _ => None,
    })
}

#[test]
fn 지금_보낸_턴은_글머리를_떼어_칩으로_싣는다() {
    korean();
    let mut model = new_conversation_model();
    apply(&mut model, json!({ "kind": "localUser", "id": "u1", "text": sent() }));
    contains(
        &model.items[0],
        json!({
            "content": { "kind": "user", "text": "이 둘을 견줘 줘" },
            "files": [{ "path": "/w/spec.pdf", "directory": false }],
            "snippets": [{ "label": "Claude 의 답", "text": "앞서 한 말" }],
        }),
    );
}

#[test]
fn 기록에서_다시_읽은_턴도_같다_인용만_보낸_글도_사람_말이다() {
    korean();
    let model = replay(json!([
        { "kind": "userText", "text": sent() },
        { "kind": "agentText", "text": "답" },
        { "kind": "userText", "text": "<!-- attach -->\n> 꺾쇠로 끝나는 인용>" },
    ]));
    let shown: Vec<_> = users(&model).map(|(text, item)| (text, item.files.as_ref().map_or(0, Vec::len), item.snippets.as_ref().map_or(0, Vec::len))).collect();
    assert_eq!(shown, [("이 둘을 견줘 줘", 1, 1), ("", 0, 1)]);
}

#[test]
fn 다시_흘린_첨부도_칩이다_드라이버가_그_에이전트의_꼴에서_옮겨_준다() {
    korean();
    let model = replay(json!([
        { "kind": "userText", "text": "이 파일 봐 줘" },
        { "kind": "userFile", "path": "/w/a b.txt", "directory": false },
        { "kind": "userFile", "path": "/w/src", "directory": true },
        { "kind": "agentText", "text": "답" },
    ]));
    let shown: Vec<Value> = users(&model).map(|(text, item)| json!({ "text": text, "files": item.files })).collect();
    assert_eq!(
        Value::from(shown),
        json!([{ "text": "이 파일 봐 줘", "files": [{ "path": "/w/a b.txt", "directory": false }, { "path": "/w/src", "directory": true }] }])
    );
}
