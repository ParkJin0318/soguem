use jskit::num;
use shared_protocol::{KnowledgeIndexStatus, KnowledgeSourceName};

use super::protocol::{AppKnowledgeDocument, AppKnowledgeLink, AppKnowledgeLinks, AppKnowledgeMode, AppKnowledgeSearch};

pub const SEARCH_DESCRIPTION: &str = r#"사용자의 위키(vault 문서)·미팅(요약과 전사)·세션(이 맥의 지난 Claude Code 세션에서 사람이 한 말과 답)에서 주제로 문서를 찾는다. vault 를 grep·find 로 훑거나 Bash 로 찾는 대신 쓴다. bigram BM25 와 EmbeddingGemma 2 를 섞은 검색이라 낱말이 달라도 뜻으로 찾고, 앞쪽 후보는 재순위 모델로 다시 매겨 문서마다 가장 맞는 절 하나와 그 둘레 글을 돌려준다. 전문은 결과의 id 로 get 을 부른다. 미팅 하나 안에서 찾을 때는(`meeting show` 를 grep 하는 대신) within 에 그 미팅을 준다 — 그 안의 절이 순위대로 온다. 지난 세션의 요청·결정은 세션 기록(~/.claude/projects)을 스크립트로 훑지 않고 sources: ["session"] 으로 찾는다 — 세션은 sources 에 줄 때만 찾는다."#;
pub const WITHIN_DESCRIPTION: &str = "이 문서 안만 찾는다 — 미팅은 meeting:<id 앞 8자>, 세션은 session:<id 앞 8자>, 위키 쪽은 결과의 id. 결과는 문서가 아니라 그 안의 조각(미팅의 요약 절과 전사)이고, 그 자리는 결과의 CLI 로 읽는다";
pub const GET_DESCRIPTION: &str =
    "search 결과의 id 로 문서 전문을 읽는다. 절마다 `## ` 머리가 붙는다. 2만 자가 넘으면 답의 next 를 offset 으로 넘겨 이어 읽는다.";
pub const LINKS_DESCRIPTION: &str = "위키 쪽 하나의 나가는·들어오는 링크(rel 포함)와, 링크로 이어지지 않았는데 뜻이 가까운 쪽을 돌려준다. 쪽을 쓰거나 고친 뒤 빠진 링크와 같은 내용을 다 풀어 쓴 다른 쪽을 본다. id 는 search 결과의 id·vault 상대 경로·slug 이고, 색인 밖의 파일(worktree 에서 방금 쓴 쪽)은 file 에 절대 경로를 준다.";
pub const FRAME_HEADINGS_DESCRIPTION: &str =
    "틀 절 이름 — 쪽 틀이 같은 꼴의 말을 쓰게 하는 절(한계·이어진 쪽 …). 둘 다 틀 자리인 조각끼리는 견주지 않는다. 주지 않으면 vault.json 의 것을 쓴다";
pub const FRAME_TYPES_DESCRIPTION: &str = "머리 문단이 틀 자리인 쪽 갈래(예: source). 주지 않으면 vault.json 의 것을 쓴다";
pub const QUERY_DESCRIPTION: &str =
    "찾는 주제만 — 「리랭커 모델 문서 찾아줘」면 「리랭커 모델」. 요청 말(문서·자료·찾아줘·정리)이 섞이면 엉뚱한 문서가 올라온다";

pub fn knowledge_instructions(status: Option<&KnowledgeIndexStatus>) -> String {
    let sources = status.map(|status| status.sources.as_slice()).unwrap_or_default();
    let what = if sources.is_empty() {
        "위키·미팅·세션".to_owned()
    } else {
        sources.iter().map(|source| format!("{} {}건", source.label, source.documents)).collect::<Vec<_>>().join("·")
    };
    let mut lines = vec![
        format!("사용자의 지식 검색이다(soguem 앱). {what}을 한 색인에서 찾는다."),
        "사용자가 정리해 둔 것(위키 문서·회의)이나 지난 결정·맥락·지난 세션에서 한 요청을 묻거나 찾으라고 하면 grep·find·Bash 대신 search 를 먼저 부른다. 낱말이 달라도 뜻으로 찾고 재순위까지 해서 문서와 절을 돌려준다.".to_owned(),
        "질의에는 찾는 주제만 넣는다. 「문서」「자료」「찾아줘」「정리」 같은 요청 말이 섞이면 엉뚱한 문서가 올라온다. 소스를 좁히려면 sources 를 준다.".to_owned(),
        "미팅 하나 안에서 찾을 때도 grep 대신 search 에 within(meeting:<id 앞 8자>)을 준다 — 결과가 그 안의 절이다.".to_owned(),
        "문서 전문은 결과의 id 로 get 을 부른다. 위키 파일을 고칠 때는 결과의 파일 경로를 연다. 쪽을 쓴 뒤 이어진 쪽과 가까운 쪽은 links 로 본다.".to_owned(),
        "grep 은 어떤 낱말이 실제로 적혔는지 확인할 때만 쓴다. 코드는 이 도구의 대상이 아니다 — 코드는 grep 으로 찾는다.".to_owned(),
    ];
    if status.is_some_and(|status| !status.embedding) {
        lines.push("지금은 임베딩 모델이 없어 낱말로만 찾는다(설정의 준비 상태에서 설치한다).".to_owned());
    }
    lines.join("\n")
}

pub fn search_text(query: &str, result: &AppKnowledgeSearch) -> String {
    if result.hits.is_empty() {
        let note = result.note.as_ref().map(|note| format!(" {note}")).unwrap_or_default();
        return format!("「{query}」에 맞는 문서가 없습니다.{note}");
    }
    let mut head = vec![if result.mode == AppKnowledgeMode::Hybrid { "하이브리드 검색" } else { "낱말 검색" }.to_owned()];
    if result.reranked {
        head.push("재순위함".to_owned());
    }
    head.push(format!("{}건", result.hits.len()));
    let head = head.join(" · ");
    let mut lines = vec![match &result.note {
        Some(note) => format!("{head} — {note}"),
        None => head,
    }];
    for hit in &result.hits {
        lines.push(String::new());
        lines.push(format!("{}. [{}] {}", hit.rank, hit.source_label, hit.heading));
        let mut place = vec![format!("id: {}", hit.id)];
        place.extend(hit.location.as_ref().map(|location| format!("{}: {location}", location_label(hit.source))));
        place.extend(hit.updated.as_ref().map(|updated| format!("바뀜: {updated}")));
        lines.push(format!("   {}", place.join(" · ")));
        lines.push(format!("   {}", hit.excerpt.as_ref().unwrap_or(&hit.snippet)));
    }
    lines.join("\n")
}

fn location_label(source: KnowledgeSourceName) -> &'static str {
    if source == KnowledgeSourceName::Wiki { "파일" } else { "CLI" }
}

pub fn document_reply(doc: &AppKnowledgeDocument) -> String {
    let location = doc.location.as_ref().map(|location| format!(" · {}: {location}", location_label(doc.source))).unwrap_or_default();
    let tail = doc.next.map(|next| format!("\n\n({}자 가운데 {}~{next} — 이어 읽으려면 offset: {next})", doc.total, doc.offset)).unwrap_or_default();
    format!("# {}\nid: {}{location}\n\n{}{tail}", doc.title, doc.id, doc.text)
}

fn link_text(item: &AppKnowledgeLink) -> String {
    let rel = item.rel.as_ref().map(|rel| format!(" rel={rel}")).unwrap_or_default();
    let missing = if item.missing == Some(true) { " — 없는 쪽" } else { "" };
    format!("- {} ({}){rel}{missing}", item.title, item.id)
}

pub fn links_text(result: &AppKnowledgeLinks) -> String {
    let id = result.id.as_ref().map(|id| format!(" ({id})")).unwrap_or_default();
    let mut lines = vec![format!("# {}{id}", result.title)];
    lines.push(format!("\n나가는 링크 {}개", result.outgoing.len()));
    lines.extend(result.outgoing.iter().map(link_text));
    lines.push(format!("\n들어오는 링크 {}개", result.incoming.len()));
    lines.extend(result.incoming.iter().map(link_text));
    lines.push(format!("\n링크 없이 가까운 쪽 {}개", result.near.len()));
    for near in &result.near {
        let location = near.location.as_ref().map(|location| format!(" · 파일: {location}")).unwrap_or_default();
        lines.push(format!(
            "- {} ({}) 코사인 {} — 이쪽 「{}」 · 저쪽 「{}」{location}",
            near.title,
            near.id,
            num::to_fixed(near.score.0, 3),
            near.heading,
            near.other_heading
        ));
    }
    if let Some(note) = &result.note {
        lines.push(format!("\n{note}"));
    }
    lines.join("\n")
}
