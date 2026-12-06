import { claimTopics, fixtureScene } from "../../core/ui/fixture.ts";
import type { PluginDocumentSummaryValue, PluginPackValue, PluginsStateValue } from "../../../shared/protocol/plugins.ts";
import type { CoreClient } from "../../core/data/client.ts";

const installed = new WeakSet<CoreClient>();
const TOPIC = "plugins";
const ROOT = "/Users/me/Documents/GitHub/soguem/server/packs";

function doc(packID: string, kind: "agent" | "skill", name: string, summary: string, extra: Partial<PluginDocumentSummaryValue> = {}): PluginDocumentSummaryValue {
  const id = packID === "~/.claude" ? `~/.claude/${kind}s/${name}${kind === "skill" ? "/SKILL.md" : ".md"}` : `${packID}/${kind}s/${name}${kind === "skill" ? "/SKILL.md" : ".md"}`;
  return {
    id, packID, kind, kindLabel: kind === "agent" ? "에이전트" : "스킬", name, summary,
    filePath: packID === "~/.claude" ? `/Users/me/.claude/${kind}s/${name}` : `${ROOT}/${id}`,
    modifiedAt: "2026-11-10T09:14:00Z", chips: [], lists: [], unknown: [], companions: [], ...extra,
  };
}

function pack(id: string, description: string, version: string, agents: PluginDocumentSummaryValue[], skills: PluginDocumentSummaryValue[]): PluginPackValue {
  return {
    id, scope: "pack", title: id, root: `${ROOT}/${id}`, version, description,
    countsLabel: [agents.length > 0 ? `에이전트 ${agents.length}` : "", skills.length > 0 ? `스킬 ${skills.length}` : ""].filter(Boolean).join(" · "),
    agents, skills,
  };
}

const CATALOG: PluginPackValue[] = [
  pack("soguem", "soguem CLI 를 다루는 공통 스킬 — 진단·서버·말투 스킬", "0.9.0", [], [
    doc("soguem", "skill", "cli", "soguem CLI 자체를 다룬다 — 진단, 서버의 상태, 팩 링크.", {
      chips: ["모델 상속"], lists: [{ label: "도구", items: ["Bash", "Read"] }],
      companions: [{ relPath: "references/errors.md", filePath: `${ROOT}/soguem/skills/cli/references/errors.md`, sizeLabel: "4.2 KB" }],
    }),
  ]),
  pack("soguem-knowledge", "vault 의 위키 쪽을 쓰고 점검하는 절차와 하위 에이전트", "0.8.2", [
    doc("soguem-knowledge", "agent", "writer", "위키 쪽을 지시문대로 쓰거나 잇는 하위 에이전트.", { chips: ["모델 sonnet", "최대 턴 40"], lists: [{ label: "도구", items: ["Read", "Edit", "Write", "Bash"] }] }),
    doc("soguem-knowledge", "agent", "reviewer", "위키 쪽 하나를 작성 대화 없이 처음 읽고 근거와 대조하는 읽기 전용 검토 에이전트."),
    doc("soguem-knowledge", "agent", "fixer", "reviewer 가 낸 고칠 것 표를 쪽 하나에 반영한다."),
  ], [
    doc("soguem-knowledge", "skill", "vault", "vault 에서 일할 때의 들머리 — ingest·query·lint 의 절차."),
    doc("soguem-knowledge", "skill", "page-write", "위키 쪽을 쓰거나 고칠 때 먼저 읽는다."),
    doc("soguem-knowledge", "skill", "extract", "PDF·PPTX·DOCX·이미지를 로컬에서 구조 보존 Markdown 으로 뽑는다."),
  ]),
  pack("soguem-genui", "생성 UI 로 차트·다이어그램·계산기를 그리는 지침", "0.6.0", [], [
    doc("soguem-genui", "skill", "master-playbook", "답을 글·표·화면 조각 가운데 무엇으로 낼지 고르는 지침."),
    doc("soguem-genui", "skill", "svg-diagrams", "인라인 SVG 다이어그램을 그릴 때의 지침."),
  ]),
  pack("soguem-meeting", "녹음·정리한 미팅을 soguem meeting 으로 찾고 읽는다", "0.9.0", [], [
    doc("soguem-meeting", "skill", "cli", "미팅의 요약·전사를 찾고 읽고 내보낸다."),
  ]),
];

const USER: PluginPackValue = {
  id: "~/.claude", scope: "user", title: "전역", root: "/Users/me/.claude", countsLabel: "스킬 3",
  agents: [],
  skills: [
    doc("~/.claude", "skill", "reply-tone", "남에게 나가는 글을 사람의 말투로 쓰거나 고친다."),
    doc("~/.claude", "skill", "weekly-notes", "한 주의 기록을 vault 의 쪽 하나로 정리한다."),
    doc("~/.claude", "skill", "second-opinion", "큰 파일을 다른 모델에게 읽히고 요약만 받는다."),
  ],
};

const BODY = `## 언제 쓰나

\`soguem\` CLI 자체를 다룬다. 토큰을 등록하거나 401 이 나면 먼저 \`soguem doctor\` 를 돌린다.

## 절차

1. \`soguem doctor\` 로 연결과 토큰을 본다
2. 빠진 자격증명은 \`soguem auth add\` 로 넣는다
3. 서버가 내려가 있으면 CLI 가 깨운다 — \`soguem server status\`

| 종료 코드 | 뜻 |
|---|---|
| 0 | 성공 |
| 2 | 모르는 플래그 |
| 3 | 인증 실패 |
`;

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);
  const scene = fixtureScene("overview");

  const value = (): PluginsStateValue => scene === "loading" ? { catalog: null, users: [], refreshing: true }
    : scene === "empty" ? { catalog: [], users: [], refreshing: false }
    : { catalog: CATALOG, users: [USER], refreshing: false };

  const { state } = claimTopics(client, (topic) => topic === TOPIC);
  const publish = () => state(TOPIC, value());
  publish();

  const all = [...CATALOG, USER].flatMap((item) => [...item.agents, ...item.skills]);
  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    const input = (args ?? {}) as Record<string, unknown>;
    switch (name) {
      case "plugins.refresh":
        return new Promise((resolve) => setTimeout(() => { publish(); resolve(null as T); }, 300));
      case "plugins.search": {
        const query = String(input.query ?? "").toLowerCase();
        return Promise.resolve(all.filter((item) => `${item.name} ${item.summary ?? ""}`.toLowerCase().includes(query)).map((item) => item.id) as T);
      }
      case "plugins.document":
        return new Promise((resolve) => setTimeout(() => resolve({ id: String(input.id), body: BODY } as T), 150));
      default:
        return intent<T>(name, args, options);
    }
  }) as CoreClient["intent"];
}
