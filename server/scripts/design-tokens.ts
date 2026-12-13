import { readFileSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";

const REPO = join(import.meta.dir, "..", "..");
const THEME = join(REPO, "client", "core", "designsystem", "theme");
export const DESIGN_SKILL = join(REPO, "server", "packs", "soguem-design", "skills", "ui");
export const TOKENS_MD = join(DESIGN_SKILL, "references", "tokens.md");
export const TOKENS_CSS = join(DESIGN_SKILL, "assets", "tokens.css");

type Kind = "skin" | "shape";

interface GroupSpec {
  title: string;
  note: string;
  kind: Kind;
  match: (name: string) => boolean;
}

const named = (...names: string[]) => (name: string) => names.includes(name);
const prefixed = (...heads: string[]) => (name: string) => heads.some((head) => name.startsWith(head));

const GROUPS: readonly GroupSpec[] = [
  {
    title: "면", kind: "skin",
    note: "본문은 `app`, 창 틀·사이드바는 `panel`(`frame` 은 창 틀 자리의 같은 값). 본문 위의 옅은 면은 `card`, 그 안의 우물(찾기 칸)은 `inset`, 카드 위 컨트롤은 `control`. 떠 있는 면(메뉴·팝오버·창)은 `menu`, 입력란은 `composer` 와 그 링이다",
    match: prefixed("--color-app", "--color-panel", "--color-frame", "--color-card", "--color-inset", "--color-control", "--color-menu", "--color-composer"),
  },
  {
    title: "선", kind: "skin",
    note: "`hairline` 은 테두리, `edge` 는 두 칸이 만나는 0.5px, `line` 은 묶음을 가르는 옅은 선이다",
    match: named("--color-hairline", "--color-edge", "--color-line"),
  },
  {
    title: "글자", kind: "skin",
    note: "잉크 세 단계뿐이다. 넷째 단계를 투명도로 만들지 않는다 — 위계는 단계와 크기로 만든다",
    match: prefixed("--color-ink"),
  },
  {
    title: "올림·누름·고름", kind: "skin",
    note: "모두 잉크 덧칠이라 어느 면 위에 놓여도 같은 세기로 갈린다. 고른 행·켠 버튼·고른 갈래는 `raised`, 그 위를 가리키면 `raised-hover`",
    match: named("--color-hover", "--color-pressed", "--color-raised", "--color-raised-hover"),
  },
  {
    title: "강조", kind: "skin",
    note: "링크·포커스·켠 것·고른 것에만 쓴다. 강조 채움 위 글자는 `accent-ink`, 바탕 위 강조 글자는 `accent-text`. 주 버튼은 강조색이 아니라 잉크 pill 이다",
    match: prefixed("--color-accent", "--color-focus"),
  },
  {
    title: "내 말풍선", kind: "skin",
    note: "대화에서 사람이 쓴 말. Daylight 는 뒤집은 잉크다",
    match: prefixed("--color-bubble-user"),
  },
  {
    title: "상태", kind: "skin",
    note: "채움(`success`…)과 그 위 글자(`-ink`), 흐름 속에 남는 옅은 면(`-muted`). 바탕 위 글자는 채움 색 그대로다. 진한 채움은 실패(`danger`)와 사람의 판단을 기다림(`warning`)뿐이다",
    match: prefixed("--color-success", "--color-danger", "--color-warning", "--color-info"),
  },
  {
    title: "가림·스크롤 막대", kind: "skin",
    note: "`scrim` 은 모달 창 뒤에만 깐다",
    match: named("--color-scrim", "--color-scrollbar"),
  },
  {
    title: "코드", kind: "skin",
    note: "코드 강조 조각(`tok-*` 클래스)과 diff 줄. 코드·표·인용은 같은 결이다: 1px 선과 옅은 면",
    match: prefixed("--color-syntax-"),
  },
  {
    title: "갈래 색", kind: "skin",
    note: "한 사람·한 갈래(화자·갈래 칩·그래프 계열·에이전트 표식)에만 쓴다. 옅은 면은 `--tint-*`(아래). 유틸리티가 없다",
    match: prefixed("--identity-"),
  },
  {
    title: "떠 있는 것의 그림자", kind: "skin",
    note: "그림자는 떠 있는 것에만. 메뉴·팝오버 `menu`, 창 `modal`, 글 위에 뜬 머리 단추 `float`(Midnight 는 없다)",
    match: named("--shadow-menu", "--shadow-modal", "--shadow-float"),
  },
  {
    title: "서체", kind: "shape",
    note: "라틴·숫자는 Geist, 한글은 글자마다 Pretendard 로 넘어간다(Geist 에 한글이 없다). 부품은 서체를 정하지 않는다",
    match: named("--font-sans", "--font-mono"),
  },
  {
    title: "굵기", kind: "shape",
    note: "글 415, 이름·라벨·시각 500, 제목 600. 700 은 없다(Geist 는 가변이라 415 가 Regular 와 Medium 사이에 선다)",
    match: prefixed("--font-weight-"),
  },
  {
    title: "글자 단계", kind: "shape",
    note: "표 밖의 크기를 만들지 않는다. 12px 아래는 키캡·작은 표식뿐이다. 값은 크기 / 줄 높이",
    match: prefixed("--text-"),
  },
  {
    title: "반경", kind: "shape",
    note: "자리의 역할로 고른다: 버튼·pill·칩·아바타 full, 메뉴 행 md(6), 입력·컨트롤 lg(8), 카드·메뉴·사이드바 행·입력란 xl(12), 창 modal(14), 말풍선 4xl(18). 안에 든 모양은 담은 것보다 작다",
    match: prefixed("--radius-"),
  },
  {
    title: "그림자(공통)", kind: "shape",
    note: "skin 과 무관한 그림자. 입력란은 `composer`",
    match: prefixed("--shadow-"),
  },
  {
    title: "움직임", kind: "shape",
    note: "옮겨 가는 것은 감속 곡선(`ease-move`), 들어와 자리 잡는 것은 `ease-settle`, 접기·옆 패널은 `ease-fold`, 물러나는 것은 `ease-exit`, 누름은 `ease-press`. 남 100ms, 올림 120ms, 떠 있는 층 듦 140ms, 누름 풀림 160ms, 창·고른 표시 200ms, 접기 220ms, 패널 240ms, 옆 패널 300ms. 등장은 차례 40ms, 카드 뜸·내용 바뀜 180ms, 끝남 체크 220ms, 올라옴 240ms. 300ms 를 넘는 것은 첫 실행, 진행 값(500ms), 흘러드는 답의 페이드(600ms), 새 것 비춤(1.5s)뿐이다. 끝없이 도는 것은 `--loop-play-state` 로 멈춘다(안 보는 화면)",
    match: prefixed("--ease-", "--animate-", "--duration-"),
  },
  {
    title: "간격", kind: "shape",
    note: "4px 눈금. Tailwind 의 간격(`p-2` = 8px)과 같은 값이다",
    match: prefixed("--spacing-"),
  },
  {
    title: "컨트롤 높이", kind: "shape",
    note: "24·28·32·36 넷이다. 버튼 기본 32, 빽빽한 행 28, 행 안의 작은 단추 24. 손가락 화면은 아래 플랫폼 층의 역할 이름(`--control-sm`…)을 쓴다",
    match: prefixed("--control-"),
  },
  {
    title: "글자 사이·대화 폭", kind: "shape",
    note: "글은 대부분 한글이라 글자 사이는 0 이다. 대화는 `chat-column-max` 에서 멈추고 가운데 서며 말풍선은 `chat-bubble-max` 에서 멈춘다",
    match: named("--tracking-ui", "--chat-column-max", "--chat-bubble-max"),
  },
  {
    title: "아이콘", kind: "shape",
    note: "lucide 를 쓴다. 행·메뉴·도구 막대는 16px, 12~13px 글 옆은 14px, 펼침 꺾쇠는 12px. 선 굵기 1.9",
    match: prefixed("--icon"),
  },
  {
    title: "옅은 면", kind: "shape",
    note: "갈래 색을 투명하게 섞은 면 — skin 을 연 요소마다 다시 계산한다. 갈래 칩·갈래 카드의 바탕",
    match: prefixed("--tint-"),
  },
  {
    title: "앱 표식", kind: "shape",
    note: "캐릭터(앱 아이콘·빈 화면의 표식)의 그림 색. 몸은 강조색, 눈은 그 위 글자색, 「!」 말풍선은 상태색이 아니라 그림의 호박색이다",
    match: prefixed("--mascot-"),
  },
  {
    title: "이 앱의 자리", kind: "shape",
    note: "soguem 레포의 한 화면만 쓰는 값(내장 브라우저 바탕·도는 라벨의 밝은 띠)",
    match: named("--web-canvas", "--shimmer-peak"),
  },
];

const PLATFORM_CSS = `/* MARK: 플랫폼 층 — 손가락과 폰. soguem 데스크톱 앱에는 없고 soguem PWA 가 정한 값이다(references/platforms.md) */
:root {
  /* 컨트롤 역할 — 손가락이 주 포인터면 한 단계씩 크다(32·36·40·44). 마우스·트랙패드면 데스크톱 높이(아래 미디어 질의) */
  --control-sm: 32px;
  --control-md: 36px;
  --control: 40px;
  --control-lg: 44px;
  /* 목록·사이드바·메뉴의 한 줄과 누르는 자리의 바닥 — 그려진 것이 작아도 누르는 자리는 44px 다 */
  --row: 44px;
  --touch-target: 44px;
  /* 본문의 가장자리 여백 — 기기 모서리(노치·홈 막대)를 비켜 선다 */
  --gutter: 16px;
  --safe-top: env(safe-area-inset-top, 0px);
  --safe-bottom: env(safe-area-inset-bottom, 0px);
  --pad-l: max(var(--gutter), env(safe-area-inset-left, 0px));
  --pad-r: max(var(--gutter), env(safe-area-inset-right, 0px));
  /* 아래 시트는 기기 모서리를 따른다. 넓은 화면의 가운데 창은 --radius-modal */
  --radius-sheet: 34px;
}

@media (hover: hover) and (pointer: fine) {
  :root {
    --control-sm: var(--control-24);
    --control-md: var(--control-28);
    --control: var(--control-32);
    --control-lg: var(--control-36);
    --row: 32px;
    --touch-target: 0px;
  }
}

/*
 * 폰 글자 — <html data-platform="mobile"> 이면 글자 단계를 rem 으로 잰다. html 에 font: -apple-system-body 를 걸면 iOS 글자 크기 설정을 따른다.
 * 기본(Large, 17px)에서 대화의 글이 16px — 데스크톱보다 한 단계 크다. 입력칸은 16px 아래로 내리지 않는다(iOS 가 초점에서 화면을 키운다)
 */
[data-platform="mobile"] {
  --text-scale: calc(16 / 17);
  --rem: calc(1rem * var(--text-scale));
  --text-key: calc(0.6875 * var(--rem));
  --text-meta: calc(0.8125 * var(--rem));
  --text-body: calc(0.875 * var(--rem));
  --text-item: calc(0.9375 * var(--rem));
  --text-chat: var(--rem);
  --text-section: calc(1.0625 * var(--rem));
  --text-title: calc(1.25 * var(--rem));
  --text-code: calc(0.8125 * var(--rem));
__LINE_HEIGHTS__
}
`;

interface Token { name: string; value: string; daylight?: string; midnight?: string }
interface Group { spec: GroupSpec | undefined; tokens: Token[] }

function blockAt(css: string, start: number): string {
  const open = css.indexOf("{", start);
  let depth = 0;
  for (let index = open; index < css.length; index++) {
    if (css[index] === "{") depth++;
    else if (css[index] === "}" && --depth === 0) return css.slice(open + 1, index);
  }
  throw new Error(`닫는 괄호가 없습니다(${start})`);
}

function blocks(css: string, opener: RegExp): string[] {
  return [...css.matchAll(opener)].map((match) => blockAt(css, match.index));
}

function declarations(body: string): [string, string][] {
  const withoutComments = body.replace(/\/\*[\s\S]*?\*\//g, "");
  return [...withoutComments.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)]
    .map(([, name, value]) => [name!, value!.trim().replace(/\s+/g, " ")] as [string, string])
    .filter(([name]) => name !== "--color-*");
}

export function sourceTokens(): { tokens: Token[]; daylight: Map<string, string>; midnight: Map<string, string> } {
  const tokensCSS = readFileSync(join(THEME, "tokens.css"), "utf8");
  const skinsCSS = readFileSync(join(THEME, "skins.css"), "utf8");
  const theme = blocks(tokensCSS, /^@theme static\s*\{/gm);
  const root = blocks(tokensCSS, /^:root\s*\{/gm);
  const derived = blocks(tokensCSS, /^:root, \[data-skin\]\s*\{/gm);
  const skin = (id: string) => new Map(declarations(blocks(skinsCSS, new RegExp(`^\\[data-skin="${id}"\\]\\s*\\{`, "gm"))[0] ?? ""));
  const daylight = skin("daylight");
  const midnight = skin("midnight");
  const seen = new Set<string>();
  const tokens: Token[] = [];
  for (const [name, value] of [...theme, ...root, ...derived].flatMap(declarations)) {
    if (seen.has(name)) continue;
    seen.add(name);
    tokens.push({ name, value, ...(daylight.has(name) ? { daylight: daylight.get(name)! } : {}), ...(midnight.has(name) ? { midnight: midnight.get(name)! } : {}) });
  }
  for (const [name, value] of daylight) {
    if (seen.has(name)) continue;
    seen.add(name);
    tokens.push({ name, value, daylight: value, ...(midnight.has(name) ? { midnight: midnight.get(name)! } : {}) });
  }
  return { tokens, daylight, midnight };
}

export function groupedTokens(): Group[] {
  const { tokens } = sourceTokens();
  const groups: Group[] = GROUPS.map((spec) => ({ spec, tokens: [] }));
  const rest: Group = { spec: undefined, tokens: [] };
  for (const token of tokens) {
    const skinned = token.daylight !== undefined;
    const index = GROUPS.findIndex((spec) => (spec.kind === "skin") === skinned && spec.match(token.name));
    (index === -1 ? rest : groups[index]!).tokens.push(token);
  }
  return [...groups.filter((group) => group.tokens.length > 0), ...(rest.tokens.length > 0 ? [rest] : [])];
}

function utility(name: string, inTheme: boolean): string {
  if (!inTheme) return "—";
  const rules: [RegExp, string][] = [
    [/^--color-(.+)$/, "bg-$1 · text-$1 · border-$1"],
    [/^--text-(.+?)$/, "text-$1"],
    [/^--radius-(.+)$/, "rounded-$1"],
    [/^--shadow-(.+)$/, "shadow-$1"],
    [/^--font-weight-(.+)$/, "font-$1"],
    [/^--font-(sans|mono)$/, "font-$1"],
    [/^--animate-(.+)$/, "animate-$1"],
    [/^--ease-(.+)$/, "ease-$1"],
  ];
  for (const [pattern, out] of rules) if (pattern.test(name)) return `\`${name.replace(pattern, out).split(" · ").join("` · `")}\``;
  return "—";
}

function cell(value: string): string {
  return `\`${value.replace(/\|/g, "\\|")}\``;
}

export function renderMarkdown(): string {
  const tokensCSS = readFileSync(join(THEME, "tokens.css"), "utf8");
  const themeNames = new Set(blocks(tokensCSS, /^@theme static\s*\{/gm).flatMap(declarations).map(([name]) => name));
  const groups = groupedTokens();
  const lines: string[] = [
    "# 토큰",
    "",
    "> 생성 파일이다 — 손으로 고치지 않는다. 정본은 soguem 레포의 `client/core/designsystem/theme/tokens.css`·`skins.css` 이고,",
    "> 값을 바꾸면 `bun server/scripts/design-tokens.ts` 로 이 파일과 `assets/tokens.css` 를 다시 짓는다(`tests/design-pack.test.ts` 가 묶는다).",
    "",
    "이름이 곧 역할이다. 화면은 값이 아니라 이 이름으로만 칠한다 — skin 이 같은 이름을 다시 적어 모양을 바꾼다.",
    "색 토큰 `--color-X` 는 Tailwind 4 유틸리티 `bg-X`·`text-X`·`border-X` 로도 쓴다. 「—」 는 유틸리티가 없어 CSS 에서 `var(--…)` 로 읽는 토큰이다.",
    "Tailwind 가 없는 화면은 `assets/tokens.css` 한 장을 들이면 같은 이름이 선다.",
    "",
    "## 차례",
    "",
    "- [색 — skin 마다 다르다](#색--skin-마다-다르다)",
    "- [모양 — skin 과 무관하다](#모양--skin-과-무관하다)",
    "- [플랫폼 층 — 손가락과 폰](#플랫폼-층--손가락과-폰)",
    "",
    "## 색 — skin 마다 다르다",
    "",
    "Daylight 는 라이트, Midnight 는 다크다. `<html data-skin=\"daylight|midnight\">` 가 고르고, 어느 요소든 제 아래에 skin 을 열 수 있다.",
    "",
  ];
  const restLines: string[] = [];
  let shapeStarted = false;
  for (const group of groups) {
    const skinned = group.spec?.kind === "skin" || (group.spec === undefined && group.tokens.some((token) => token.daylight !== undefined));
    if (!skinned && !shapeStarted && group.spec !== undefined) {
      shapeStarted = true;
      lines.push("## 모양 — skin 과 무관하다", "", "글자·반경·간격·움직임은 두 skin 이 같다.", "");
    }
    const target = group.spec === undefined ? restLines : lines;
    target.push(`### ${group.spec?.title ?? "그 밖 — 묶음이 없는 토큰(server/scripts/design-tokens.ts 의 GROUPS 에 넣는다)"}`, "");
    if (group.spec !== undefined) target.push(group.spec.note, "");
    if (skinned) {
      target.push("| 토큰 | Daylight | Midnight |", "|---|---|---|");
      for (const token of group.tokens) target.push(`| \`${token.name}\` | ${cell(token.daylight ?? token.value)} | ${cell(token.midnight ?? "—")} |`);
    } else {
      const lineHeights = new Map(group.tokens.filter((token) => token.name.endsWith("--line-height")).map((token) => [token.name.replace(/--line-height$/, ""), token.value]));
      target.push("| 토큰 | 유틸리티 | 값 |", "|---|---|---|");
      for (const token of group.tokens) {
        if (token.name.endsWith("--line-height")) continue;
        const height = lineHeights.get(token.name);
        target.push(`| \`${token.name}\` | ${utility(token.name, themeNames.has(token.name))} | ${cell(height === undefined ? token.value : `${token.value} / ${height}`)} |`);
      }
    }
    target.push("");
  }
  lines.push(
    "## 플랫폼 층 — 손가락과 폰",
    "",
    "soguem 데스크톱 앱에는 없는 층이다. soguem PWA 가 데스크톱 토큰을 폰에 옮기며 정한 값이고 `assets/tokens.css` 끝에 그대로 있다. 쓰는 법은 `platforms.md`.",
    "",
    "| 토큰 | 손가락(기본) | 마우스·트랙패드 | 쓰임 |",
    "|---|---|---|---|",
    "| `--control-sm` | 32px | 24px(`--control-24`) | 행 안의 작은 단추 |",
    "| `--control-md` | 36px | 28px | 빽빽한 행의 버튼·입력 |",
    "| `--control` | 40px | 32px | 버튼·입력 기본 |",
    "| `--control-lg` | 44px | 36px | 큰 버튼 |",
    "| `--row` | 44px | 32px | 목록·사이드바·메뉴의 한 줄 |",
    "| `--touch-target` | 44px | 0 | 그려진 것보다 큰 누르는 자리의 바닥 |",
    "| `--gutter` · `--pad-l` · `--pad-r` | 16px · 안전 영역과 큰 쪽 | 같음 | 본문 가장자리 여백 |",
    "| `--safe-top` · `--safe-bottom` | `env(safe-area-inset-*)` | 0 | 노치·홈 막대 |",
    "| `--radius-sheet` | 34px | — | 아래 시트(기기 모서리) |",
    "",
    "`<html data-platform=\"mobile\">` 이면 글자 단계가 rem 으로 잰 폰 단계가 된다(iOS 글자 크기 설정을 따른다).",
    "",
    "| 단계 | 데스크톱 | 폰(기본 Large) |",
    "|---|---|---|",
    ...mobileTextRows(groups),
    "",
    ...restLines,
  );
  return `${lines.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd()}\n`;
}

const MOBILE_TEXT: Readonly<Record<string, number>> = {
  "--text-key": 0.6875, "--text-meta": 0.8125, "--text-body": 0.875, "--text-item": 0.9375,
  "--text-chat": 1, "--text-section": 1.0625, "--text-title": 1.25, "--text-code": 0.8125,
};

function textTokens(groups: Group[]): Token[] {
  return groups.find((group) => group.spec?.title === "글자 단계")?.tokens ?? [];
}

function mobileTextRows(groups: Group[]): string[] {
  return textTokens(groups).filter((token) => !token.name.endsWith("--line-height")).map((token) => {
    const factor = MOBILE_TEXT[token.name];
    const px = factor === undefined ? "—" : `${+(factor * 16).toFixed(2)}px`;
    return `| \`${token.name}\` | ${token.value} | ${px} |`;
  });
}

function mobileLineHeights(groups: Group[]): string {
  const tokens = textTokens(groups);
  const size = new Map(tokens.map((token) => [token.name, parseFloat(token.value)]));
  return tokens.filter((token) => token.name.endsWith("--line-height")).map((token) => {
    const base = size.get(token.name.replace(/--line-height$/, ""));
    const ratio = base === undefined ? 1.4 : +(parseFloat(token.value) / base).toFixed(3);
    return `  ${token.name}: ${ratio};`;
  }).join("\n");
}

export function renderCSS(): string {
  const groups = groupedTokens();
  const decl = (group: Group, pick: (token: Token) => string) => [
    `  /* ${group.spec?.title ?? "그 밖"} */`,
    ...group.tokens.map((token) => `  ${token.name}: ${pick(token)};`),
  ];
  const skinned = groups.filter((group) => group.tokens.some((token) => token.daylight !== undefined));
  const shape = groups.filter((group) => !skinned.includes(group) && group.spec?.title !== "옅은 면" && group.spec?.title !== "앱 표식" && group.spec?.title !== "이 앱의 자리");
  const derived = groups.filter((group) => ["옅은 면", "앱 표식", "이 앱의 자리"].includes(group.spec?.title ?? ""));
  const midnight = skinned.flatMap((group) => decl(group, (token) => token.midnight ?? token.daylight ?? token.value));
  const out = [
    "/*",
    " * soguem 디자인 토큰 — 어느 화면에나 들이는 한 장(데스크톱 창·폰 PWA·설정 창). 이름이 곧 역할이고 화면은 이 이름으로만 칠한다.",
    " * 생성 파일이다: 고치지 않는다. 정본은 soguem `client/core/designsystem/theme/tokens.css`·`skins.css`,",
    " * 다시 짓기는 soguem 레포에서 `bun server/scripts/design-tokens.ts`.",
    " *",
    " * - skin 은 <html data-skin=\"daylight|midnight\"> 이 고른다. 어느 요소든 제 아래에 skin 을 열 수 있다. 적지 않으면 기기의 다크 모드를 따른다",
    " * - 끝의 플랫폼 층이 손가락·폰의 컨트롤 높이·글자 단계·안전 영역을 더한다(references/platforms.md)",
    " * - 서체(Geist·Geist Mono·Pretendard)는 이 파일이 싣지 않는다. 화면이 따로 싣는다",
    " */",
    "",
    "/* MARK: 모양 — skin 과 무관하다 */",
    ":root {",
    ...shape.flatMap((group) => decl(group, (token) => token.value)),
    "}",
    "",
    "/* MARK: Daylight — 기본 */",
    ":root, [data-skin=\"daylight\"] {",
    "  color-scheme: light;",
    ...skinned.flatMap((group) => decl(group, (token) => token.daylight ?? token.value)),
    "}",
    "",
    "/* MARK: Midnight */",
    "[data-skin=\"midnight\"] {",
    "  color-scheme: dark;",
    ...midnight,
    "}",
    "",
    "/* 기기가 다크 모드이고 skin 을 적지 않았으면 Midnight */",
    "@media (prefers-color-scheme: dark) {",
    "  :root:not([data-skin]) {",
    "    color-scheme: dark;",
    ...midnight.map((line) => `  ${line}`),
    "  }",
    "}",
    "",
    "/* MARK: skin 에서 만든 값 — skin 을 연 요소마다 다시 계산한다 */",
    ":root, [data-skin] {",
    ...derived.flatMap((group) => decl(group, (token) => token.value)),
    "}",
    "",
    ...motionCSS(),
    "",
    PLATFORM_CSS.replace("__LINE_HEIGHTS__", mobileLineHeights(groups)),
  ];
  return `${out.join("\n").trimEnd()}\n`;
}

function motionCSS(): string[] {
  const baseCSS = readFileSync(join(THEME, "base.css"), "utf8");
  const keyframes = [...baseCSS.matchAll(/^@keyframes [\w-]+ \{.*\}$/gm)].map(([line]) => line);
  const reduced = /@media \(prefers-reduced-motion: reduce\)\s*\{\s*:root\s*\{([^}]*)\}/.exec(baseCSS)?.[1] ?? "";
  if (keyframes.length === 0 || reduced === "") throw new Error("base.css 에서 키프레임이나 줄인 모션의 시간을 찾지 못했습니다");
  return [
    "/* MARK: 움직임 — `--animate-*` 의 키프레임. 아무것도 0 에서 커지지 않는다(96~97% 에서 자라며 나타난다). 줄인 모션이면 시간이 0 이다 */",
    ...keyframes,
    "@media (prefers-reduced-motion: reduce) {",
    "  :root {",
    ...declarations(reduced).map(([name, value]) => `    ${name}: ${value};`),
    "  }",
    "}",
  ];
}

if (import.meta.main) {
  const check = process.argv.includes("--check");
  const files: [string, string][] = [[TOKENS_MD, renderMarkdown()], [TOKENS_CSS, renderCSS()]];
  let stale = false;
  for (const [path, text] of files) {
    let current = "";
    try {
      current = readFileSync(path, "utf8");
    } catch {
    }
    if (current === text) continue;
    stale = true;
    if (check) console.error(`다릅니다: ${relative(REPO, path)}`);
    else {
      writeFileSync(path, text);
      console.log(`지었습니다: ${relative(REPO, path)}`);
    }
  }
  if (check && stale) process.exit(1);
  if (!stale) console.log("같습니다");
}
