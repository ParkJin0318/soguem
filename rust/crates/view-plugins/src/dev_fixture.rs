use std::cell::Cell;
use std::rc::Rc;

use futures::FutureExt;
use futures::future::ready;
use jskit::{Value, json, value};
use shared_protocol::intents::{PluginsDocument, PluginsRefresh, PluginsSearch};
use shared_protocol::{
    Intent, PluginCompanionValue, PluginDocumentKind, PluginDocumentList, PluginDocumentSummaryValue, PluginDocumentValue, PluginPackScope, PluginPackValue,
    PluginsStateValue, Topic, topics,
};
use ui_base::{DaemonClient, answer_intents, claim_topics, fixture_scene, later};

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

const ROOT: &str = "/Users/me/Documents/GitHub/soguem/server/packs";
const HOME: &str = "~/.claude";

fn texts(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn doc(pack_id: &str, kind: PluginDocumentKind, name: &str, summary: &str) -> PluginDocumentSummaryValue {
    let folder = kind.as_str();
    let (ending, kind_label) = match kind {
        PluginDocumentKind::Skill => ("/SKILL.md", "스킬"),
        PluginDocumentKind::Agent => (".md", "에이전트"),
    };
    let id = format!("{pack_id}/{folder}s/{name}{ending}");
    let file_path = if pack_id == HOME { format!("/Users/me/.claude/{folder}s/{name}") } else { format!("{ROOT}/{id}") };
    PluginDocumentSummaryValue {
        id,
        pack_id: pack_id.to_owned(),
        kind,
        kind_label: kind_label.to_owned(),
        name: name.to_owned(),
        summary: Some(summary.to_owned()),
        file_path,
        modified_at: "2026-11-10T09:14:00Z".to_owned(),
        chips: Vec::new(),
        lists: Vec::new(),
        unknown: Vec::new(),
        companions: Vec::new(),
    }
}

fn tools(items: &[&str]) -> Vec<PluginDocumentList> {
    vec![PluginDocumentList { label: "도구".to_owned(), items: texts(items) }]
}

fn pack(id: &str, description: &str, version: &str, agents: Vec<PluginDocumentSummaryValue>, skills: Vec<PluginDocumentSummaryValue>) -> PluginPackValue {
    let counts: Vec<String> = [("에이전트", agents.len()), ("스킬", skills.len())]
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .map(|(label, count)| format!("{label} {count}"))
        .collect();
    PluginPackValue {
        id: id.to_owned(),
        scope: PluginPackScope::Pack,
        title: id.to_owned(),
        root: format!("{ROOT}/{id}"),
        version: Some(version.to_owned()),
        description: Some(description.to_owned()),
        counts_label: counts.join(" · "),
        agents,
        skills,
    }
}

fn catalog() -> Vec<PluginPackValue> {
    let skill = |pack: &str, name: &str, summary: &str| doc(pack, PluginDocumentKind::Skill, name, summary);
    let agent = |pack: &str, name: &str, summary: &str| doc(pack, PluginDocumentKind::Agent, name, summary);
    let cli = PluginDocumentSummaryValue {
        chips: texts(&["모델 상속"]),
        lists: tools(&["Bash", "Read"]),
        companions: vec![PluginCompanionValue {
            rel_path: "references/errors.md".to_owned(),
            file_path: format!("{ROOT}/soguem/skills/cli/references/errors.md"),
            size_label: "4.2 KB".to_owned(),
        }],
        ..skill("soguem", "cli", "soguem CLI 자체를 다룬다 — 진단, 서버의 상태, 팩 링크.")
    };
    let writer = PluginDocumentSummaryValue {
        chips: texts(&["모델 sonnet", "최대 턴 40"]),
        lists: tools(&["Read", "Edit", "Write", "Bash"]),
        ..agent("soguem-knowledge", "writer", "위키 쪽을 지시문대로 쓰거나 잇는 하위 에이전트.")
    };
    vec![
        pack("soguem", "soguem CLI 를 다루는 공통 스킬 — 진단·서버·말투 스킬", "0.9.0", Vec::new(), vec![cli]),
        pack(
            "soguem-knowledge",
            "vault 의 위키 쪽을 쓰고 점검하는 절차와 하위 에이전트",
            "0.8.2",
            vec![
                writer,
                agent("soguem-knowledge", "reviewer", "위키 쪽 하나를 작성 대화 없이 처음 읽고 근거와 대조하는 읽기 전용 검토 에이전트."),
                agent("soguem-knowledge", "fixer", "reviewer 가 낸 고칠 것 표를 쪽 하나에 반영한다."),
            ],
            vec![
                skill("soguem-knowledge", "vault", "vault 에서 일할 때의 들머리 — ingest·query·lint 의 절차."),
                skill("soguem-knowledge", "page-write", "위키 쪽을 쓰거나 고칠 때 먼저 읽는다."),
                skill("soguem-knowledge", "extract", "PDF·PPTX·DOCX·이미지를 로컬에서 구조 보존 Markdown 으로 뽑는다."),
            ],
        ),
        pack(
            "soguem-genui",
            "생성 UI 로 차트·다이어그램·계산기를 그리는 지침",
            "0.6.0",
            Vec::new(),
            vec![
                skill("soguem-genui", "master-playbook", "답을 글·표·화면 조각 가운데 무엇으로 낼지 고르는 지침."),
                skill("soguem-genui", "svg-diagrams", "인라인 SVG 다이어그램을 그릴 때의 지침."),
            ],
        ),
        pack(
            "soguem-meeting",
            "녹음·정리한 미팅을 soguem meeting 으로 찾고 읽는다",
            "0.9.0",
            Vec::new(),
            vec![skill("soguem-meeting", "cli", "미팅의 요약·전사를 찾고 읽고 내보낸다.")],
        ),
    ]
}

fn user() -> PluginPackValue {
    let skill = |name: &str, summary: &str| doc(HOME, PluginDocumentKind::Skill, name, summary);
    PluginPackValue {
        id: HOME.to_owned(),
        scope: PluginPackScope::User,
        title: "전역".to_owned(),
        root: "/Users/me/.claude".to_owned(),
        version: None,
        description: None,
        counts_label: "스킬 3".to_owned(),
        agents: Vec::new(),
        skills: vec![
            skill("reply-tone", "남에게 나가는 글을 사람의 말투로 쓰거나 고친다."),
            skill("weekly-notes", "한 주의 기록을 vault 의 쪽 하나로 정리한다."),
            skill("second-opinion", "큰 파일을 다른 모델에게 읽히고 요약만 받는다."),
        ],
    }
}

const BODY: &str = "## 언제 쓰나

`soguem` CLI 자체를 다룬다. 토큰을 등록하거나 401 이 나면 먼저 `soguem doctor` 를 돌린다.

## 절차

1. `soguem doctor` 로 연결과 토큰을 본다
2. 빠진 자격증명은 `soguem auth add` 로 넣는다
3. 서버가 내려가 있으면 CLI 가 깨운다 — `soguem server status`

| 종료 코드 | 뜻 |
|---|---|
| 0 | 성공 |
| 2 | 모르는 플래그 |
| 3 | 인증 실패 |
";

fn state_of(scene: &str) -> PluginsStateValue {
    match scene {
        "loading" => PluginsStateValue { catalog: None, users: Vec::new(), refreshing: true },
        "empty" => PluginsStateValue { catalog: Some(Vec::new()), users: Vec::new(), refreshing: false },
        _ => PluginsStateValue { catalog: Some(catalog()), users: vec![user()], refreshing: false },
    }
}

fn found(query: &str) -> Vec<String> {
    let query = query.to_lowercase();
    catalog()
        .into_iter()
        .chain([user()])
        .flat_map(|pack| pack.agents.into_iter().chain(pack.skills))
        .filter(|item| format!("{} {}", item.name, item.summary.as_deref().unwrap_or_default()).to_lowercase().contains(&query))
        .map(|item| item.id)
        .collect()
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    let scene = fixture_scene("overview");
    let claimed = claim_topics(client, |topic| topic == topics::Plugins::NAME);
    let publish = Rc::new(move || claimed.state(topics::Plugins::NAME, state_of(&scene)));
    publish();
    answer_intents(client, move |name, args| {
        let text = |key: &str| args[key].as_str().unwrap_or_default().to_owned();
        match name {
            PluginsRefresh::NAME => {
                let publish = publish.clone();
                Some(
                    async move {
                        later((), 300).await;
                        publish();
                        Ok(Value::Null)
                    }
                    .boxed_local(),
                )
            }
            PluginsSearch::NAME => Some(ready(Ok(value!(found(&text("query"))))).boxed_local()),
            PluginsDocument::NAME => {
                let document = PluginDocumentValue { id: text("id"), body: BODY.to_owned() };
                Some(later(Ok(json::to_value(document)), 150).boxed_local())
            }
            _ => None,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &str = include_str!("../tests/golden/fixture.json");

    #[test]
    fn 고정_화면의_값이_원본과_같다() {
        let golden: Value = serde_json::from_str(GOLDEN).unwrap();
        for (scene, expected) in golden["states"].as_object().unwrap() {
            assert!(json::equals(&json::to_value(state_of(scene)), expected), "{scene}");
        }
        for (query, expected) in golden["searches"].as_object().unwrap() {
            assert_eq!(&value!(found(query)), expected, "{query}");
        }
        assert_eq!(golden["document"]["body"], BODY);
    }
}
