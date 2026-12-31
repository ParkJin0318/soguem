use std::path::Path;

use feature_plugins::{find_document, scan_packs, scan_user_scope, search_hits};
use jskit::text;
use server_data::sys;
use shared_base::{
    FrontmatterValue, frontmatter_max_turns, frontmatter_model, frontmatter_name, frontmatter_permission_mode, frontmatter_skills, frontmatter_summary,
    frontmatter_tools, parse_frontmatter, split_frontmatter, trim_whitespaces_and_newlines, unknown_fields,
};
use shared_protocol::{PluginDocumentKind, PluginPackScope};
use tempfile::TempDir;

struct Packs(TempDir);

impl Packs {
    fn root(&self) -> &str {
        self.0.path().to_str().unwrap()
    }
}

fn make_packs(files: &[(&str, &str)]) -> Packs {
    let root = tempfile::tempdir().unwrap();
    for (path, content) in files {
        let file = root.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    Packs(root)
}

fn missing() -> String {
    std::env::temp_dir().join(format!("pack-test-missing-{}", shared_base::new_id())).to_string_lossy().into_owned()
}

fn scalar(value: &str) -> FrontmatterValue {
    FrontmatterValue::Scalar { value: value.to_owned() }
}

fn names<'a>(found: impl IntoIterator<Item = &'a feature_plugins::PackDocumentSummary>) -> Vec<&'a str> {
    found.into_iter().map(|document| document.name.as_str()).collect()
}

mod pack_frontmatter_tests {
    use super::*;

    #[test]
    fn folded_block_scalar() {
        let fm = parse_frontmatter("name: foo\ndescription: >-\n  첫 줄 설명이고\n  둘째 줄로 이어진다");
        assert_eq!(frontmatter_name(&fm), Some("foo"));
        assert_eq!(frontmatter_summary(&fm), Some("첫 줄 설명이고 둘째 줄로 이어진다"));
    }

    #[test]
    fn literal_block_scalar_preserves_newlines() {
        let fm = parse_frontmatter("notes: |\n  첫 줄\n  둘째 줄");
        assert_eq!(fm.fields[0].value, scalar("첫 줄\n둘째 줄"));
    }

    #[test]
    fn block_sequence() {
        let fm = parse_frontmatter("tools:\n  - Grep\n  - Read\n  - mcp__soguem__register_artifact");
        assert_eq!(frontmatter_tools(&fm), ["Grep", "Read", "mcp__soguem__register_artifact"]);
    }

    #[test]
    fn bare_scalar_promotes_to_list() {
        assert_eq!(frontmatter_tools(&parse_frontmatter("tools: Bash")), ["Bash"]);
    }

    #[test]
    fn inline_array() {
        assert_eq!(frontmatter_skills(&parse_frontmatter("skills: [data-layer, di, lint]")), ["data-layer", "di", "lint"]);
    }

    #[test]
    fn typed_scalars() {
        let fm = parse_frontmatter("model: haiku\nmaxTurns: 50\npermissionMode: acceptEdits");
        assert_eq!(frontmatter_model(&fm), Some("haiku"));
        assert_eq!(frontmatter_max_turns(&fm), Some(50));
        assert_eq!(frontmatter_permission_mode(&fm), Some("acceptEdits"));
    }

    #[test]
    fn unknown_fields_keep_order() {
        let fm = parse_frontmatter("zeta: 1\nname: foo\nalpha: 2");
        assert_eq!(unknown_fields(&fm).iter().map(|field| field.key.as_str()).collect::<Vec<_>>(), ["zeta", "alpha"]);
    }

    #[test]
    fn split_separates_body() {
        let split = split_frontmatter("---\nname: foo\n---\n\n# 제목\n\n본문 중 수평선:\n\n---\n\n끝");
        assert_eq!(split.frontmatter_text.as_deref(), Some("name: foo"));
        assert!(!split.body.starts_with("---"));
        assert!(split.body.contains("# 제목"));
        assert!(split.body.contains("\n---\n"));
    }

    #[test]
    fn split_without_frontmatter() {
        let text = "# 그냥 문서\n\n본문";
        let split = split_frontmatter(text);
        assert_eq!(split.frontmatter_text, None);
        assert_eq!(split.body, text);
    }

    #[test]
    fn split_unterminated_fence_fails_open() {
        let text = "---\nname: foo\n본문이 그냥 이어진다";
        let split = split_frontmatter(text);
        assert_eq!(split.frontmatter_text, None);
        assert_eq!(split.body, text);
    }

    #[test]
    fn quoted_scalar_unquotes() {
        assert_eq!(frontmatter_name(&parse_frontmatter("name: \"따옴표 값\"")), Some("따옴표 값"));
    }
}

mod pack_catalog_tests {
    use super::*;

    fn fixture() -> Packs {
        make_packs(&[
            (
                "alpha/agents/builder.md",
                "---\nname: alpha-builder\ndescription: >-\n  알파 빌더 에이전트\ntools:\n  - Read\n  - Edit\nmodel: sonnet\n---\n# 본문",
            ),
            ("alpha/agents/nameless.md", "---\nmodel: haiku\n---\n# 이름 없는 에이전트"),
            ("alpha/skills/tool-a/SKILL.md", "---\nname: tool-a\ndescription: 알파 스킬\n---\n# 스킬 본문"),
            ("alpha/skills/tool-a/script.py", "print()"),
            ("alpha/skills/tool-a/references/deep.md", "# 참고"),
            (
                "alpha/.claude-plugin/plugin.json",
                "{\"name\": \"alpha\", \"description\": \"알파 팩\", \"version\": \"0.1.0\",\n \"author\": {\"name\": \"Jin\", \"email\": \"j@example.com\"}}",
            ),
            ("core/agents/shared-reviewer.md", "---\nname: shared-reviewer\n---\n# 공용 리뷰어"),
            ("broken/.claude-plugin/plugin.json", "{잘못된 json"),
            ("broken/agents/x.md", "# frontmatter 없는 에이전트"),
            ("notes/README.md", "팩 아님 — agents/·skills/ 없음"),
            ("legacy/capabilities.yaml", "plan:\n  build: [shared-reviewer]\n"),
            ("legacy/config.yaml", "jira:\n  site: example.atlassian.net\n"),
        ])
    }

    #[test]
    fn scan_discovers_packs_sorted() {
        let root = fixture();
        assert_eq!(scan_packs(root.root()).iter().map(|pack| pack.id.as_str()).collect::<Vec<_>>(), ["alpha", "broken", "core"]);
    }

    #[test]
    fn scan_missing_root_returns_empty() {
        assert_eq!(scan_packs(&missing()), []);
    }

    #[test]
    fn agent_metadata() {
        let root = fixture();
        let packs = scan_packs(root.root());
        let alpha = packs.iter().find(|pack| pack.id == "alpha").expect("alpha 팩 없음");
        assert_eq!(names(&alpha.agents), ["alpha-builder", "nameless"]);
        let builder = &alpha.agents[0];
        assert_eq!(builder.id, "alpha/agents/builder.md");
        assert_eq!(builder.summary.as_deref(), Some("알파 빌더 에이전트"));
        assert_eq!(frontmatter_tools(&builder.frontmatter), ["Read", "Edit"]);
        assert_eq!(frontmatter_model(&builder.frontmatter), Some("sonnet"));
    }

    #[test]
    fn skill_companions() {
        let root = fixture();
        let packs = scan_packs(root.root());
        let skill = find_document("alpha/skills/tool-a/SKILL.md", &packs).expect("스킬 없음");
        assert_eq!(skill.kind, PluginDocumentKind::Skill);
        assert_eq!(skill.companions.iter().map(|file| file.rel_path.as_str()).collect::<Vec<_>>(), ["references/deep.md", "script.py"]);
    }

    #[test]
    fn manifest_parsed_and_broken_tolerated() {
        let root = fixture();
        let packs = scan_packs(root.root());
        let alpha = packs.iter().find(|pack| pack.id == "alpha").expect("alpha 팩 없음");
        assert_eq!(alpha.manifest.as_ref().and_then(|manifest| manifest.version.as_deref()), Some("0.1.0"));

        let broken = packs.iter().find(|pack| pack.id == "broken").expect("broken 팩 없음");
        assert_eq!(broken.manifest, None);
        assert_eq!(names(&broken.agents), ["x"]);
    }

    #[test]
    fn search_hits_match_name_and_summary() {
        let root = fixture();
        let packs = scan_packs(root.root());
        assert_eq!(names(search_hits(&packs, "builder")), ["alpha-builder"]);
        assert_eq!(names(search_hits(&packs, "알파 스킬")), ["tool-a"]);
        assert_eq!(names(search_hits(&packs, "없는검색어")), Vec::<&str>::new());
    }

    #[test]
    fn real_packs_smoke() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../server/packs");
        assert!(root.exists());
        let packs = scan_packs(root.to_str().unwrap());
        assert_eq!(
            packs.iter().map(|pack| pack.id.as_str()).collect::<Vec<_>>(),
            ["soguem", "soguem-calendar", "soguem-design", "soguem-genui", "soguem-knowledge", "soguem-meeting", "soguem-sessions",]
        );

        let genui = packs.iter().find(|pack| pack.id == "soguem-genui").unwrap();
        let playbook = genui.skills.iter().find(|skill| skill.name == "master-playbook").expect("master-playbook 스킬 없음");
        assert!(text::len(playbook.summary.as_deref().unwrap_or_default()) > 0);
        for doc in packs.iter().flat_map(|pack| pack.documents()) {
            let body = split_frontmatter(&sys::read_text(&doc.file_path).unwrap()).body;
            assert!(!trim_whitespaces_and_newlines(&body).starts_with("---"), "{} 본문이 frontmatter 펜스로 시작", doc.id);
            assert!(!body.contains(&format!("\nname: {}\n", doc.name)), "{} 본문에 frontmatter 잔재", doc.id);
        }
    }
}

mod scan_user_scope_tests {
    use super::*;

    fn home() -> Packs {
        make_packs(&[
            (".claude/agents/reviewer.md", "---\nname: reviewer\n---\n# 전역 에이전트"),
            (".claude/skills/note/SKILL.md", "---\nname: note\ndescription: 전역 스킬\n---\n# 본문"),
            (".claude/skills/note/template.md", "틀"),
            (".claude/skills/synced/bucket/docx/SKILL.md", "---\nname: docx\n---\n# 내려온 스킬"),
            (".claude/skills/.trash/old/SKILL.md", "---\nname: old\n---\n# 버린 스킬"),
            (".claude/settings.json", "{}"),
        ])
    }

    #[test]
    fn agents_와_skills_를_클로드_머리의_id_로_싣는다() {
        let root = home();
        let user = scan_user_scope(root.root()).expect("전역 묶음 없음");
        assert_eq!((user.id.as_str(), user.scope), ("~/.claude", PluginPackScope::User));
        assert_eq!(user.root, format!("{}/.claude", root.root()));
        assert_eq!(user.manifest, None);
        assert_eq!(user.agents.iter().map(|agent| agent.id.as_str()).collect::<Vec<_>>(), ["~/.claude/agents/reviewer.md"]);
        assert_eq!(user.skills.iter().map(|skill| skill.id.as_str()).collect::<Vec<_>>(), ["~/.claude/skills/note/SKILL.md"]);
        assert_eq!(user.skills[0].companions.iter().map(|file| file.rel_path.as_str()).collect::<Vec<_>>(), ["template.md"]);
    }

    #[test]
    fn 다른_레포로_가는_링크인_스킬_폴더를_따라간다() {
        let root = home();
        let elsewhere = make_packs(&[("linked/SKILL.md", "---\nname: linked\n---\n# 링크된 스킬")]);
        sys::symlink(&format!("{}/linked", elsewhere.root()), &format!("{}/.claude/skills/linked", root.root())).unwrap();
        let user = scan_user_scope(root.root()).unwrap();
        let linked = user.skills.iter().find(|skill| skill.name == "linked").unwrap();
        assert_eq!(linked.id, "~/.claude/skills/linked/SKILL.md");
        assert!(sys::read_text(&linked.file_path).unwrap().contains("링크된 스킬"));
    }

    #[test]
    fn agents_와_skills_가_둘_다_없으면_없다() {
        let root = make_packs(&[(".claude/settings.json", "{}")]);
        assert_eq!(scan_user_scope(root.root()), None);
        assert_eq!(scan_user_scope(&missing()), None);
    }

    #[test]
    fn 팩과_한_목록에_있어도_문서_id_가_겹치지_않는다() {
        let (root, home) = (make_packs(&[("~/agents/reviewer.md", "# 팩 에이전트")]), home());
        let packs = scan_packs(root.root());
        assert_eq!(packs.iter().map(|pack| pack.scope).collect::<Vec<_>>(), [PluginPackScope::Pack]);
        let all: Vec<_> = packs.into_iter().chain(scan_user_scope(home.root())).collect();
        assert_eq!(find_document("~/agents/reviewer.md", &all).unwrap().pack_id, "~");
        assert_eq!(find_document("~/.claude/agents/reviewer.md", &all).unwrap().pack_id, "~/.claude");
    }
}

mod pack_frontmatter {
    use super::*;

    #[test]
    fn 빈_줄은_뒤에_들여쓴_줄이_이어질_때만_블록의_일부다() {
        let fm = parse_frontmatter("notes: |\n    깊은 줄\n\n  얕은 줄\n\nname: foo");
        assert_eq!(fm.fields[0].value, scalar("  깊은 줄\n\n얕은 줄"));
        assert_eq!(frontmatter_name(&fm), Some("foo"));
    }

    #[test]
    fn 시퀀스가_아닌_들여쓴_연속은_폴드_콜론_없는_최상위_줄과_주석은_건너뛴다() {
        let fm = parse_frontmatter("# 주석\n콜론 없는 줄\ndescription:\n  첫 줄\n  둘째 줄\ntools:\n  -\n  - \"Read\"\nurl: https://example.com");
        assert_eq!(fm.fields.iter().map(|field| field.key.as_str()).collect::<Vec<_>>(), ["description", "tools", "url"]);
        assert_eq!(frontmatter_summary(&fm), Some("첫 줄 둘째 줄"));
        assert_eq!(frontmatter_tools(&fm), ["", "Read"]);
        assert_eq!(fm.fields[2].value, scalar("https://example.com"));
    }

    #[test]
    fn max_turns_는_정수_꼴일_때만_숫자다() {
        assert_eq!(frontmatter_max_turns(&parse_frontmatter("maxTurns: 12abc")), None);
        assert_eq!(frontmatter_max_turns(&parse_frontmatter("maxTurns: [1]")), None);
        assert_eq!(frontmatter_tools(&parse_frontmatter("tools:")), Vec::<String>::new());
    }
}
