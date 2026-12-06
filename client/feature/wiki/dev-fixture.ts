import { claimTopics, fixtureScene } from "../../core/ui/fixture.ts";
import type {
  WikiGraphValue, WikiLinkPreview, WikiLinkResolution, WikiPageValue, WikiSearchHitValue, WikiStateValue, WikiTreeNode,
} from "../../../shared/protocol/wiki.ts";
import type { CoreClient } from "../../core/data/client.ts";

const installed = new WeakMap<CoreClient, WikiFixtureScene>();

export interface WikiFixtureScene {
  page?: string;
  graph: boolean;
}

const TOPIC = "wiki";
const PAGE = "wiki/concepts/design-tokens.md";
const HTML = "wiki/sources/astryx-overview.html";
const TEXT = "wiki/sources/eval-result.json";
const IMAGE = "wiki/concepts/spacing.png";
const IMAGE_SRC = `data:image/svg+xml;utf8,${encodeURIComponent(
  `<svg xmlns="http://www.w3.org/2000/svg" width="480" height="200" viewBox="0 0 480 200"><rect width="480" height="200" rx="12" fill="#f4f4f5"/>${
    [4, 8, 12, 16, 24, 32, 48].map((size, index) => `<rect x="${40 + index * 60}" y="${150 - size * 2}" width="36" height="${size * 2}" rx="4" fill="#71717a"/><text x="${58 + index * 60}" y="178" font-family="sans-serif" font-size="13" text-anchor="middle" fill="#3f3f46">${size}</text>`).join("")
  }</svg>`,
)}`;

const page = (id: string, title: string) => ({ id, title });

const TREE: WikiTreeNode = {
  name: "", relPath: "", files: [], pages: [],
  folders: [{
    name: "wiki", relPath: "wiki", files: [], pages: [page("wiki/index.md", "목록")],
    folders: [
      {
        name: "concepts", relPath: "wiki/concepts", folders: [], files: [{ id: "wiki/concepts/spacing.png", title: "spacing.png", kind: "image" }],
        pages: [page(PAGE, "디자인 토큰"), page("wiki/concepts/elevation.md", "높이와 그림자"), page("wiki/concepts/density.md", "밀도 — 행과 컨트롤의 높이를 어떻게 고르나")],
      },
      { name: "entities", relPath: "wiki/entities", folders: [], files: [], pages: [page("wiki/entities/astryx.md", "Astryx")] },
      { name: "sources", relPath: "wiki/sources", folders: [], files: [], pages: [page(HTML, "Astryx 개요"), page("wiki/sources/release-notes.html", "릴리스 노트")] },
      { name: "synthesis", relPath: "wiki/synthesis", folders: [], files: [], pages: [] },
    ],
  }],
};

const TITLES = new Map<string, string>();
const collectTitles = (node: WikiTreeNode): void => {
  for (const entry of node.pages) TITLES.set(entry.id, entry.title);
  node.folders.forEach(collectTitles);
};
collectTitles(TREE);

const MARKDOWN = `# 디자인 토큰

화면의 CSS 는 토큰만 쓴다. 색·반경·글자 크기·그림자·시간을 숫자로 적지 않는다. [높이와 그림자](#wiki:/wiki/concepts/elevation.md)와 함께 읽는다.

## 면

창 바탕은 body(회색)이고 그 위에 본문 면 surface(흰색)가 선다. 페이지의 구역은 \`Section\`, 낱개 물건만 \`Card\` 다.

### 들어간 면

한 단계 들어간 면은 \`--color-inset\` 다.

## 글자

| 역할 | 크기 | 쓰는 자리 |
|---|---|---|
| body | 14 | 행의 주 글자 |
| supporting | 12 | 곁들이는 글 |
| code | 12 | 고정폭 |

## 간격

간격은 관계다: 한 덩어리 안 < 덩어리 사이 < 구역 사이. 4px 눈금만 쓴다.

\`\`\`css
.row { padding: var(--spacing-1-5) var(--spacing-3); }
\`\`\`

## 높이

겹치지 않는 면은 그림자가 없다. 흐름 속에서 도드라질 것만 low, 가까운 내용 위에 뜬 것이 med, 화면 전체 위가 high 다.

${Array.from({ length: 6 }, (_, index) => `### 보기 ${index + 1}\n\n긴 문서의 스크롤과 목차의 지금 절을 보려고 채운 문단이다. 낱말이 글자 사이에서 끊기지 않아야 한다.\n`).join("\n")}`;

const HTML_BODY = `<!doctype html><html><head><meta charset="utf-8"><title>Astryx 개요</title>
<style>body{font:14px/1.6 system-ui;margin:0;padding:32px;max-width:720px;color:CanvasText;background:Canvas}h2{margin-top:32px}</style></head>
<body><h1 id="top">Astryx 개요</h1><p>Meta 의 공개 디자인 시스템이다. React 19 와 미리 지은 CSS 로 온다.</p>
<h2 id="tokens">토큰</h2><p>색·간격·반경·글자·높이가 토큰이다. <a href="#wiki:/wiki/concepts/design-tokens.md">디자인 토큰</a> 쪽에 표가 있다.</p>
<h2 id="components">부품</h2><p>행은 Item, 목록은 List, 나무는 TreeList 다.</p>
<h3 id="layers">떠 있는 것</h3><p>Popover·Dialog·Tooltip 은 top layer 에 선다.</p>
<h2 id="templates">페이지 템플릿</h2><p>${"화면마다 기준으로 삼는 짜임이 있다. ".repeat(40)}</p></body></html>`;

const PAGES: Record<string, WikiPageValue> = {
  [PAGE]: {
    id: PAGE, title: "디자인 토큰", modifiedAt: "2026-11-10T06:02:00Z", filePath: `/vault/${PAGE}`, markdown: MARKDOWN,
    metadata: [
      { key: "type", values: ["concept"] },
      { key: "sources", values: ["raw/astryx/tokens.stylex.ts", "raw/astryx/neutralTheme.ts", "https://github.com/meta/astryx/blob/main/docs/design/elevation.md"] },
      { key: "updated", values: ["2026-11-10"] },
    ],
    backlinks: [page("wiki/entities/astryx.md", "Astryx"), page("wiki/concepts/elevation.md", "높이와 그림자"), page(HTML, "Astryx 개요")],
    outgoing: [page("wiki/concepts/elevation.md", "높이와 그림자")],
    broken: ["wiki/concepts/motion.md"],
  },
  [HTML]: {
    id: HTML, title: "Astryx 개요", modifiedAt: "2026-11-09T02:30:00Z", filePath: `/vault/${HTML}`, html: HTML_BODY,
    outline: [
      { level: 1, text: "Astryx 개요", anchor: "top" }, { level: 2, text: "토큰", anchor: "tokens" }, { level: 2, text: "부품", anchor: "components" },
      { level: 3, text: "떠 있는 것", anchor: "layers" }, { level: 2, text: "페이지 템플릿", anchor: "templates" },
    ],
    metadata: [{ key: "type", values: ["source"] }], backlinks: [page(PAGE, "디자인 토큰")], outgoing: [page(PAGE, "디자인 토큰")], broken: [],
  },
  [IMAGE]: {
    id: IMAGE, title: "spacing.png", modifiedAt: "2026-11-08T09:15:00Z", filePath: `/vault/${IMAGE}`, image: { src: IMAGE_SRC },
    metadata: [], backlinks: [page(PAGE, "디자인 토큰")], outgoing: [], broken: [],
  },
  [TEXT]: {
    id: TEXT, title: "eval-result.json", filePath: `/vault/${TEXT}`,
    text: { language: "json", content: `{\n  "scenario": "build",\n  "runs": 2,\n  "branch": true,\n  "cost": 1.56\n}\n` },
    metadata: [], backlinks: [], outgoing: [], broken: [],
  },
};

const GRAPH: WikiGraphValue = (() => {
  const titles = ["디자인 토큰", "높이와 그림자", "밀도", "Astryx", "Astryx 개요", "릴리스 노트", "모션", "목록", "간격", "글자"];
  const nodes = titles.map((title, index) => ({
    id: index === 0 ? PAGE : `wiki/fixture/${index}.md`, title, degree: index === 0 ? 6 : 1 + (index % 3), kind: index === 6 ? "unresolved" as const : "page" as const,
  }));
  const edges = [[0, 1], [0, 2], [0, 3], [0, 4], [0, 6], [3, 4], [3, 5], [7, 0], [7, 3], [8, 0], [9, 0], [1, 2]].map(([source, target]) => ({ source: source!, target: target! }));
  return { nodes, edges, statsLabel: `문서 ${nodes.length - 1} · 링크 ${edges.length}`, emptyTitle: "보일 문서가 없습니다.", emptyMessage: "필터를 풀어 보십시오." };
})();

export function install(client: CoreClient): WikiFixtureScene {
  const already = installed.get(client);
  if (already) return already;
  const name = fixtureScene("page");
  const scene: WikiFixtureScene = {
    graph: name === "graph",
    ...(name === "empty" ? {} : { page: name === "html" ? HTML : name === "text" ? TEXT : name === "image" ? IMAGE : PAGE }),
  };
  installed.set(client, scene);

  const state: WikiStateValue = { available: true, refreshing: false, tree: TREE, revision: 1 };
  claimTopics(client, (topic) => topic === TOPIC, 3_000_000).state(TOPIC, state);

  const intent = client.intent.bind(client);
  const id = (args: unknown): string => String((args as { id?: string } | null)?.id ?? "");
  const href = (args: unknown): string => String((args as { href?: string } | null)?.href ?? "").replace(/^#wiki:\//, "").split("#")[0]!;
  const answer = (name: string, args: unknown): unknown => {
    switch (name) {
      case "wiki.refresh": return null;
      case "wiki.page":
        return PAGES[id(args)] ?? { id: id(args), title: id(args).split("/").at(-1) ?? "", unreadableReason: "픽스처에 없는 문서입니다.", metadata: [], backlinks: [], outgoing: [], broken: [] } satisfies WikiPageValue;
      case "wiki.search":
        return [
          { id: PAGE, title: "디자인 토큰", snippet: [{ text: "화면의 CSS 는 " }, { text: "토큰", mark: true }, { text: "만 쓴다. 색·반경·글자 크기·그림자·시간을 숫자로 적지 않는다." }] },
          { id: HTML, title: "Astryx 개요", snippet: [{ text: "색·간격·반경·글자·높이가 " }, { text: "토큰", mark: true }, { text: "이다." }] },
        ] satisfies WikiSearchHitValue[];
      case "wiki.graph": return GRAPH;
      case "wiki.resolveLink":
        return (PAGES[href(args)] ? { kind: "page", id: href(args) } : { kind: "broken", message: `문서를 찾을 수 없습니다 — ${href(args)}` }) satisfies WikiLinkResolution;
      case "wiki.preview":
        return { id: href(args), title: PAGES[href(args)]?.title ?? TITLES.get(href(args)) ?? href(args), summary: "화면의 CSS 는 토큰만 쓴다. 색·반경·글자 크기·그림자·시간을 숫자로 적지 않는다." } satisfies WikiLinkPreview;
      default: return undefined;
    }
  };
  client.intent = (<T>(intentName: string, args: unknown, options?: { key?: string }): Promise<T> => {
    const value = answer(intentName, args);
    return value === undefined ? intent<T>(intentName, args, options) : Promise.resolve(value as T);
  }) as CoreClient["intent"];
  return scene;
}
