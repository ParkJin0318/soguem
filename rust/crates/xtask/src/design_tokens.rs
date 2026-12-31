use std::path::PathBuf;

use indexmap::IndexMap;
use jskit::num::{parse, parse_float, to_fixed, to_string};
use jskit::regex::{Regex, RegexExt};
use jskit::{Result, bail, err, re};

use crate::workspace::{read_text, repo_folder, write};

const PLATFORM_CSS: &str = include_str!("design_tokens_platform.css");
const REBUILD: &str = "cargo xtask design-tokens";
const GROUPS_FILE: &str = "rust/crates/xtask/src/design_tokens.rs";
const LINE_HEIGHT: &str = "--line-height";
const TEXT_STEPS: &str = "글자 단계";
const DERIVED: [&str; 3] = ["옅은 면", "앱 표식", "이 앱의 자리"];
const MOBILE_TEXT: &[(&str, f64)] = &[
    ("--text-key", 0.6875),
    ("--text-meta", 0.8125),
    ("--text-body", 0.875),
    ("--text-item", 0.9375),
    ("--text-chat", 1.0),
    ("--text-section", 1.0625),
    ("--text-title", 1.25),
    ("--text-code", 0.8125),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Skin,
    Shape,
}

#[derive(Debug, Clone, Copy)]
enum Match {
    Named(&'static [&'static str]),
    Prefixed(&'static [&'static str]),
}

impl Match {
    fn takes(self, name: &str) -> bool {
        match self {
            Match::Named(names) => names.contains(&name),
            Match::Prefixed(heads) => heads.iter().any(|head| name.starts_with(head)),
        }
    }
}

#[derive(Debug)]
pub struct GroupSpec {
    pub title: &'static str,
    pub kind: Kind,
    pub note: &'static str,
    matching: Match,
}

const fn group(title: &'static str, kind: Kind, note: &'static str, matching: Match) -> GroupSpec {
    GroupSpec { title, kind, note, matching }
}

static GROUPS: &[GroupSpec] = &[
    group(
        "면",
        Kind::Skin,
        "본문은 `app`, 창 틀·사이드바는 `panel`(`frame` 은 창 틀 자리의 같은 값). 본문 위의 옅은 면은 `card`, 그 안의 우물(찾기 칸)은 `inset`, 카드 위 컨트롤은 `control`. 떠 있는 면(메뉴·팝오버·창)은 `menu`, 입력란은 `composer` 와 그 링이다",
        Match::Prefixed(&[
            "--color-app",
            "--color-panel",
            "--color-frame",
            "--color-card",
            "--color-inset",
            "--color-control",
            "--color-menu",
            "--color-composer",
        ]),
    ),
    group(
        "선",
        Kind::Skin,
        "`hairline` 은 테두리, `edge` 는 두 칸이 만나는 0.5px, `line` 은 묶음을 가르는 옅은 선이다",
        Match::Named(&["--color-hairline", "--color-edge", "--color-line"]),
    ),
    group("글자", Kind::Skin, "잉크 세 단계뿐이다. 넷째 단계를 투명도로 만들지 않는다 — 위계는 단계와 크기로 만든다", Match::Prefixed(&["--color-ink"])),
    group(
        "올림·누름·고름",
        Kind::Skin,
        "모두 잉크 덧칠이라 어느 면 위에 놓여도 같은 세기로 갈린다. 고른 행·켠 버튼·고른 갈래는 `raised`, 그 위를 가리키면 `raised-hover`",
        Match::Named(&["--color-hover", "--color-pressed", "--color-raised", "--color-raised-hover"]),
    ),
    group(
        "강조",
        Kind::Skin,
        "링크·포커스·켠 것·고른 것에만 쓴다. 강조 채움 위 글자는 `accent-ink`, 바탕 위 강조 글자는 `accent-text`. 주 버튼은 강조색이 아니라 잉크 pill 이다",
        Match::Prefixed(&["--color-accent", "--color-focus"]),
    ),
    group("내 말풍선", Kind::Skin, "대화에서 사람이 쓴 말. Daylight 는 뒤집은 잉크다", Match::Prefixed(&["--color-bubble-user"])),
    group(
        "상태",
        Kind::Skin,
        "채움(`success`…)과 그 위 글자(`-ink`), 흐름 속에 남는 옅은 면(`-muted`). 바탕 위 글자는 채움 색 그대로다. 진한 채움은 실패(`danger`)와 사람의 판단을 기다림(`warning`)뿐이다",
        Match::Prefixed(&["--color-success", "--color-danger", "--color-warning", "--color-info"]),
    ),
    group("가림·스크롤 막대", Kind::Skin, "`scrim` 은 모달 창 뒤에만 깐다", Match::Named(&["--color-scrim", "--color-scrollbar"])),
    group("코드", Kind::Skin, "코드 강조 조각(`tok-*` 클래스)과 diff 줄. 코드·표·인용은 같은 결이다: 1px 선과 옅은 면", Match::Prefixed(&["--color-syntax-"])),
    group(
        "갈래 색",
        Kind::Skin,
        "한 사람·한 갈래(화자·갈래 칩·그래프 계열·에이전트 표식)에만 쓴다. 옅은 면은 `--tint-*`(아래). 유틸리티가 없다",
        Match::Prefixed(&["--identity-"]),
    ),
    group(
        "떠 있는 것의 그림자",
        Kind::Skin,
        "그림자는 떠 있는 것에만. 메뉴·팝오버 `menu`, 창 `modal`, 글 위에 뜬 머리 단추 `float`(Midnight 는 없다)",
        Match::Named(&["--shadow-menu", "--shadow-modal", "--shadow-float"]),
    ),
    group(
        "서체",
        Kind::Shape,
        "라틴·숫자는 Geist, 한글은 글자마다 Pretendard 로 넘어간다(Geist 에 한글이 없다). 부품은 서체를 정하지 않는다",
        Match::Named(&["--font-sans", "--font-mono"]),
    ),
    group(
        "굵기",
        Kind::Shape,
        "글 415, 이름·라벨·시각 500, 제목 600. 700 은 없다(Geist 는 가변이라 415 가 Regular 와 Medium 사이에 선다)",
        Match::Prefixed(&["--font-weight-"]),
    ),
    group("글자 단계", Kind::Shape, "표 밖의 크기를 만들지 않는다. 12px 아래는 키캡·작은 표식뿐이다. 값은 크기 / 줄 높이", Match::Prefixed(&["--text-"])),
    group(
        "반경",
        Kind::Shape,
        "자리의 역할로 고른다: 버튼·pill·칩·아바타 full, 메뉴 행 md(6), 입력·컨트롤 lg(8), 카드·메뉴·사이드바 행·입력란 xl(12), 창 modal(14), 말풍선 4xl(18). 안에 든 모양은 담은 것보다 작다",
        Match::Prefixed(&["--radius-"]),
    ),
    group("그림자(공통)", Kind::Shape, "skin 과 무관한 그림자. 입력란은 `composer`", Match::Prefixed(&["--shadow-"])),
    group(
        "움직임",
        Kind::Shape,
        "옮겨 가는 것은 감속 곡선(`ease-move`), 들어와 자리 잡는 것은 `ease-settle`, 접기·옆 패널은 `ease-fold`, 물러나는 것은 `ease-exit`, 누름은 `ease-press`. 남 100ms, 올림 120ms, 떠 있는 층 듦 140ms, 누름 풀림 160ms, 창·고른 표시 200ms, 접기 220ms, 패널 240ms, 옆 패널 300ms. 등장은 차례 40ms, 카드 뜸·내용 바뀜 180ms, 끝남 체크 220ms, 올라옴 240ms. 300ms 를 넘는 것은 첫 실행, 진행 값(500ms), 흘러드는 답의 페이드(600ms), 새 것 비춤(1.5s)뿐이다. 끝없이 도는 것은 `--loop-play-state` 로 멈춘다(안 보는 화면)",
        Match::Prefixed(&["--ease-", "--animate-", "--duration-"]),
    ),
    group("간격", Kind::Shape, "4px 눈금. Tailwind 의 간격(`p-2` = 8px)과 같은 값이다", Match::Prefixed(&["--spacing-"])),
    group(
        "컨트롤 높이",
        Kind::Shape,
        "24·28·32·36 넷이다. 버튼 기본 32, 빽빽한 행 28, 행 안의 작은 단추 24. 손가락 화면은 아래 플랫폼 층의 역할 이름(`--control-sm`…)을 쓴다",
        Match::Prefixed(&["--control-"]),
    ),
    group(
        "글자 사이·대화 폭",
        Kind::Shape,
        "글은 대부분 한글이라 글자 사이는 0 이다. 대화는 `chat-column-max` 에서 멈추고 가운데 서며 말풍선은 `chat-bubble-max` 에서 멈춘다",
        Match::Named(&["--tracking-ui", "--chat-column-max", "--chat-bubble-max"]),
    ),
    group("아이콘", Kind::Shape, "lucide 를 쓴다. 행·메뉴·도구 막대는 16px, 12~13px 글 옆은 14px, 펼침 꺾쇠는 12px. 선 굵기 1.9", Match::Prefixed(&["--icon"])),
    group("옅은 면", Kind::Shape, "갈래 색을 투명하게 섞은 면 — skin 을 연 요소마다 다시 계산한다. 갈래 칩·갈래 카드의 바탕", Match::Prefixed(&["--tint-"])),
    group(
        "앱 표식",
        Kind::Shape,
        "캐릭터(앱 아이콘·빈 화면의 표식)의 그림 색. 몸은 강조색, 눈은 그 위 글자색, 「!」 말풍선은 상태색이 아니라 그림의 호박색이다",
        Match::Prefixed(&["--mascot-"]),
    ),
    group(
        "이 앱의 자리",
        Kind::Shape,
        "soguem 레포의 한 화면만 쓰는 값(내장 브라우저 바탕·도는 라벨의 밝은 띠)",
        Match::Named(&["--web-canvas", "--shimmer-peak"]),
    ),
];

#[derive(Debug, Clone)]
pub struct Token {
    pub name: String,
    pub value: String,
    pub daylight: Option<String>,
    pub midnight: Option<String>,
}

#[derive(Debug)]
pub struct Group {
    pub spec: Option<&'static GroupSpec>,
    pub tokens: Vec<Token>,
}

impl Group {
    fn title(&self) -> &'static str {
        self.spec.map_or("", |spec| spec.title)
    }

    fn skinned(&self) -> bool {
        self.tokens.iter().any(|token| token.daylight.is_some())
    }

    fn declared(&self, pick: impl Fn(&Token) -> &str) -> Vec<String> {
        let title = self.spec.map_or("그 밖", |spec| spec.title);
        let mut lines = vec![format!("  /* {title} */")];
        lines.extend(self.tokens.iter().map(|token| format!("  {}: {};", token.name, pick(token))));
        lines
    }
}

pub fn design_skill() -> PathBuf {
    repo_folder().join("server/packs/soguem-design/skills/ui")
}

pub fn tokens_md() -> PathBuf {
    design_skill().join("references/tokens.md")
}

pub fn tokens_css() -> PathBuf {
    design_skill().join("assets/tokens.css")
}

fn theme(name: &str) -> Result<String> {
    read_text(&repo_folder().join("rust/crates/ui-kit/theme").join(name))
}

fn block_at(css: &str, start: usize) -> Result<&str> {
    let unclosed = || err!("닫는 괄호가 없습니다({start})");
    let open = start + css[start..].find('{').ok_or_else(unclosed)?;
    let mut depth = 0;
    for (index, byte) in css.bytes().enumerate().skip(open) {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(&css[open + 1..index]);
                }
            }
            _ => {}
        }
    }
    Err(unclosed())
}

fn blocks<'a>(css: &'a str, opener: &Regex) -> Result<Vec<&'a str>> {
    opener.find_iter(css).map(|found| block_at(css, found?.start())).collect()
}

fn declarations(body: &str) -> Result<Vec<(String, String)>> {
    let plain = re!(r"(?s)/\*.*?\*/").replace_all(body, "");
    let mut found = Vec::new();
    for captures in re!(r"(--[A-Za-z0-9_-]+)\s*:\s*([^;]+);").captures_iter(&plain) {
        let captures = captures?;
        found.push((captures[1].to_owned(), re!(r"\s+").replace_all(captures[2].trim(), " ").into_owned()));
    }
    Ok(found)
}

fn all_declarations(css: &str, opener: &Regex) -> Result<Vec<(String, String)>> {
    let mut found = Vec::new();
    for block in blocks(css, opener)? {
        found.extend(declarations(block)?);
    }
    Ok(found)
}

fn skin(css: &str, opener: &Regex) -> Result<IndexMap<String, String>> {
    let body = blocks(css, opener)?.first().copied().unwrap_or_default();
    Ok(declarations(body)?.into_iter().collect())
}

fn theme_opener() -> &'static Regex {
    re!(r"(?m)^@theme static\s*\{")
}

pub fn source_tokens() -> Result<Vec<Token>> {
    let tokens_css = theme("tokens.css")?;
    let skins_css = theme("skins.css")?;
    let daylight = skin(&skins_css, re!(r#"(?m)^\[data-skin="daylight"\]\s*\{"#))?;
    let midnight = skin(&skins_css, re!(r#"(?m)^\[data-skin="midnight"\]\s*\{"#))?;
    let mut shared = Vec::new();
    for opener in [theme_opener(), re!(r"(?m)^:root\s*\{"), re!(r"(?m)^:root, \[data-skin\]\s*\{")] {
        shared.extend(all_declarations(&tokens_css, opener)?);
    }
    let own = daylight.iter().map(|(name, value)| (name.clone(), value.clone()));
    let mut tokens: IndexMap<String, Token> = IndexMap::new();
    for (name, value) in shared.into_iter().chain(own) {
        tokens.entry(name.clone()).or_insert_with(|| Token { value, daylight: daylight.get(&name).cloned(), midnight: midnight.get(&name).cloned(), name });
    }
    Ok(tokens.into_values().collect())
}

pub fn grouped_tokens() -> Result<Vec<Group>> {
    let mut groups: Vec<Group> = GROUPS.iter().map(|spec| Group { spec: Some(spec), tokens: Vec::new() }).collect();
    let mut rest = Group { spec: None, tokens: Vec::new() };
    for token in source_tokens()? {
        let kind = if token.daylight.is_some() { Kind::Skin } else { Kind::Shape };
        match GROUPS.iter().position(|spec| spec.kind == kind && spec.matching.takes(&token.name)) {
            Some(index) => groups[index].tokens.push(token),
            None => rest.tokens.push(token),
        }
    }
    groups.push(rest);
    groups.retain(|group| !group.tokens.is_empty());
    Ok(groups)
}

fn utility(name: &str, in_theme: bool) -> String {
    const RULES: &[(&str, &[&str])] = &[
        ("--color-", &["bg-", "text-", "border-"]),
        ("--text-", &["text-"]),
        ("--radius-", &["rounded-"]),
        ("--shadow-", &["shadow-"]),
        ("--font-weight-", &["font-"]),
        ("--font-", &["font-"]),
        ("--animate-", &["animate-"]),
        ("--ease-", &["ease-"]),
    ];
    let family = |head: &str, rest: &str| head != "--font-" || matches!(rest, "sans" | "mono");
    let found = RULES.iter().find_map(|(head, out)| {
        let rest = name.strip_prefix(head).filter(|rest| !rest.is_empty() && family(head, rest))?;
        Some(out.iter().map(|out| format!("`{out}{rest}`")).collect::<Vec<_>>().join(" · "))
    });
    found.filter(|_| in_theme).unwrap_or_else(|| "—".to_owned())
}

fn cell(value: &str) -> String {
    format!("`{}`", value.replace('|', "\\|"))
}

fn table(group: &Group, theme_names: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    let skinned = group.spec.map_or_else(|| group.skinned(), |spec| spec.kind == Kind::Skin);
    if skinned {
        lines.extend(["| 토큰 | Daylight | Midnight |".to_owned(), "|---|---|---|".to_owned()]);
        for token in &group.tokens {
            let daylight = cell(token.daylight.as_deref().unwrap_or(&token.value));
            lines.push(format!("| `{}` | {daylight} | {} |", token.name, cell(token.midnight.as_deref().unwrap_or("—"))));
        }
        return lines;
    }
    let heights: IndexMap<&str, &str> = group.tokens.iter().filter_map(|token| Some((token.name.strip_suffix(LINE_HEIGHT)?, token.value.as_str()))).collect();
    lines.extend(["| 토큰 | 유틸리티 | 값 |".to_owned(), "|---|---|---|".to_owned()]);
    for token in group.tokens.iter().filter(|token| !token.name.ends_with(LINE_HEIGHT)) {
        let value = match heights.get(token.name.as_str()) {
            Some(height) => cell(&format!("{} / {height}", token.value)),
            None => cell(&token.value),
        };
        lines.push(format!("| `{}` | {} | {value} |", token.name, utility(&token.name, theme_names.contains(&token.name))));
    }
    lines
}

fn text_tokens(groups: &[Group]) -> &[Token] {
    groups.iter().find(|group| group.title() == TEXT_STEPS).map_or(&[], |group| &group.tokens)
}

fn short(value: f64, digits: usize) -> String {
    to_string(parse(&to_fixed(value, digits)))
}

fn mobile_text_rows(groups: &[Group]) -> Vec<String> {
    let steps = text_tokens(groups).iter().filter(|token| !token.name.ends_with(LINE_HEIGHT));
    steps
        .map(|token| {
            let factor = MOBILE_TEXT.iter().find(|(name, _)| *name == token.name);
            let size = factor.map_or_else(|| "—".to_owned(), |(_, factor)| format!("{}px", short(factor * 16.0, 2)));
            format!("| `{}` | {} | {size} |", token.name, token.value)
        })
        .collect()
}

fn mobile_line_heights(groups: &[Group]) -> String {
    let tokens = text_tokens(groups);
    let size = |name: &str| tokens.iter().find(|token| token.name == name).and_then(|token| parse_float(&token.value));
    let lines = tokens.iter().filter_map(|token| {
        let base = size(token.name.strip_suffix(LINE_HEIGHT)?);
        let ratio = base.and_then(|base| Some(short(parse_float(&token.value)? / base, 3))).unwrap_or_else(|| "1.4".to_owned());
        Some(format!("  {}: {ratio};", token.name))
    });
    lines.collect::<Vec<_>>().join("\n")
}

const MARKDOWN_HEAD: &str = r##"# 토큰

> 생성 파일이다 — 손으로 고치지 않는다. 정본은 soguem 레포의 `rust/crates/ui-kit/theme/tokens.css`·`skins.css` 이고,
> 값을 바꾸면 `__REBUILD__` 로 이 파일과 `assets/tokens.css` 를 다시 짓는다(`rust/crates/xtask/tests/design_tokens.rs` 가 묶는다).

이름이 곧 역할이다. 화면은 값이 아니라 이 이름으로만 칠한다 — skin 이 같은 이름을 다시 적어 모양을 바꾼다.
색 토큰 `--color-X` 는 Tailwind 4 유틸리티 `bg-X`·`text-X`·`border-X` 로도 쓴다. 「—」 는 유틸리티가 없어 CSS 에서 `var(--…)` 로 읽는 토큰이다.
Tailwind 가 없는 화면은 `assets/tokens.css` 한 장을 들이면 같은 이름이 선다.

## 차례

- [색 — skin 마다 다르다](#색--skin-마다-다르다)
- [모양 — skin 과 무관하다](#모양--skin-과-무관하다)
- [플랫폼 층 — 손가락과 폰](#플랫폼-층--손가락과-폰)

## 색 — skin 마다 다르다

Daylight 는 라이트, Midnight 는 다크다. `<html data-skin="daylight|midnight">` 가 고르고, 어느 요소든 제 아래에 skin 을 열 수 있다.
"##;

const MARKDOWN_SHAPE: &str = "## 모양 — skin 과 무관하다\n\n글자·반경·간격·움직임은 두 skin 이 같다.\n";

const MARKDOWN_PLATFORM: &str = r#"## 플랫폼 층 — 손가락과 폰

soguem 데스크톱 앱에는 없는 층이다. soguem PWA 가 데스크톱 토큰을 폰에 옮기며 정한 값이고 `assets/tokens.css` 끝에 그대로 있다. 쓰는 법은 `platforms.md`.

| 토큰 | 손가락(기본) | 마우스·트랙패드 | 쓰임 |
|---|---|---|---|
| `--control-sm` | 32px | 24px(`--control-24`) | 행 안의 작은 단추 |
| `--control-md` | 36px | 28px | 빽빽한 행의 버튼·입력 |
| `--control` | 40px | 32px | 버튼·입력 기본 |
| `--control-lg` | 44px | 36px | 큰 버튼 |
| `--row` | 44px | 32px | 목록·사이드바·메뉴의 한 줄 |
| `--touch-target` | 44px | 0 | 그려진 것보다 큰 누르는 자리의 바닥 |
| `--gutter` · `--pad-l` · `--pad-r` | 16px · 안전 영역과 큰 쪽 | 같음 | 본문 가장자리 여백 |
| `--safe-top` · `--safe-bottom` | `env(safe-area-inset-*)` | 0 | 노치·홈 막대 |
| `--radius-sheet` | 34px | — | 아래 시트(기기 모서리) |

`<html data-platform="mobile">` 이면 글자 단계가 rem 으로 잰 폰 단계가 된다(iOS 글자 크기 설정을 따른다).

| 단계 | 데스크톱 | 폰(기본 Large) |
|---|---|---|"#;

pub fn render_markdown() -> Result<String> {
    let theme_names: Vec<String> = all_declarations(&theme("tokens.css")?, theme_opener())?.into_iter().map(|(name, _)| name).collect();
    let groups = grouped_tokens()?;
    let mut lines = vec![MARKDOWN_HEAD.replace("__REBUILD__", REBUILD)];
    let mut rest = Vec::new();
    let mut shape_started = false;
    for group in &groups {
        let Some(spec) = group.spec else {
            rest.extend([format!("### 그 밖 — 묶음이 없는 토큰({GROUPS_FILE} 의 GROUPS 에 넣는다)"), String::new()]);
            rest.extend(table(group, &theme_names));
            continue;
        };
        if spec.kind == Kind::Shape && !shape_started {
            shape_started = true;
            lines.push(MARKDOWN_SHAPE.to_owned());
        }
        lines.extend([format!("### {}", spec.title), String::new(), spec.note.to_owned(), String::new()]);
        lines.extend(table(group, &theme_names));
        lines.push(String::new());
    }
    lines.push(MARKDOWN_PLATFORM.to_owned());
    lines.extend(mobile_text_rows(&groups));
    lines.push(String::new());
    lines.extend(rest);
    let text = lines.join("\n");
    Ok(format!("{}\n", re!(r"\n{3,}").replace_all(&text, "\n\n").trim_end()))
}

const CSS_HEAD: &str = r#"/*
 * soguem 디자인 토큰 — 어느 화면에나 들이는 한 장(데스크톱 창·폰 PWA·설정 창). 이름이 곧 역할이고 화면은 이 이름으로만 칠한다.
 * 생성 파일이다: 고치지 않는다. 정본은 soguem `rust/crates/ui-kit/theme/tokens.css`·`skins.css`,
 * 다시 짓기는 soguem 레포에서 `__REBUILD__`.
 *
 * - skin 은 <html data-skin="daylight|midnight"> 이 고른다. 어느 요소든 제 아래에 skin 을 열 수 있다. 적지 않으면 기기의 다크 모드를 따른다
 * - 끝의 플랫폼 층이 손가락·폰의 컨트롤 높이·글자 단계·안전 영역을 더한다(references/platforms.md)
 * - 서체(Geist·Geist Mono·Pretendard)는 이 파일이 싣지 않는다. 화면이 따로 싣는다
 */
"#;

pub fn render_css() -> Result<String> {
    let groups = grouped_tokens()?;
    let (skinned, plain): (Vec<&Group>, Vec<&Group>) = groups.iter().partition(|group| group.skinned());
    let (derived, shape): (Vec<&Group>, Vec<&Group>) = plain.into_iter().partition(|group| DERIVED.contains(&group.title()));
    let all = |groups: &[&Group], pick: fn(&Token) -> &str| groups.iter().flat_map(|group| group.declared(pick)).collect::<Vec<_>>();
    let shape = all(&shape, |token| &token.value);
    let derived = all(&derived, |token| &token.value);
    let daylight = all(&skinned, |token| token.daylight.as_deref().unwrap_or(&token.value));
    let midnight = all(&skinned, |token| token.midnight.as_deref().or(token.daylight.as_deref()).unwrap_or(&token.value));
    let nested: Vec<String> = midnight.iter().map(|line| format!("  {line}")).collect();
    let text = [
        CSS_HEAD.replace("__REBUILD__", REBUILD),
        format!("/* MARK: 모양 — skin 과 무관하다 */\n:root {{\n{}\n}}\n", shape.join("\n")),
        format!("/* MARK: Daylight — 기본 */\n:root, [data-skin=\"daylight\"] {{\n  color-scheme: light;\n{}\n}}\n", daylight.join("\n")),
        format!("/* MARK: Midnight */\n[data-skin=\"midnight\"] {{\n  color-scheme: dark;\n{}\n}}\n", midnight.join("\n")),
        format!(
            "/* 기기가 다크 모드이고 skin 을 적지 않았으면 Midnight */\n@media (prefers-color-scheme: dark) {{\n  :root:not([data-skin]) {{\n    color-scheme: dark;\n{}\n  }}\n}}\n",
            nested.join("\n")
        ),
        format!("/* MARK: skin 에서 만든 값 — skin 을 연 요소마다 다시 계산한다 */\n:root, [data-skin] {{\n{}\n}}\n", derived.join("\n")),
        motion_css()?,
        PLATFORM_CSS.replace("__LINE_HEIGHTS__", &mobile_line_heights(&groups)),
    ];
    Ok(format!("{}\n", text.join("\n").trim_end()))
}

fn motion_css() -> Result<String> {
    let base = theme("base.css")?;
    let mut keyframes = Vec::new();
    for found in re!(r"(?m)^@keyframes [A-Za-z0-9_-]+ \{.*\}$").find_iter(&base) {
        keyframes.push(found?.as_str().to_owned());
    }
    let reduced = re!(r"@media \(prefers-reduced-motion: reduce\)\s*\{\s*:root\s*\{([^}]*)\}").group(&base, 1).unwrap_or_default();
    if keyframes.is_empty() || reduced.is_empty() {
        bail!("base.css 에서 키프레임이나 줄인 모션의 시간을 찾지 못했습니다");
    }
    let reduced: Vec<String> = declarations(&reduced)?.iter().map(|(name, value)| format!("    {name}: {value};")).collect();
    Ok(format!(
        "/* MARK: 움직임 — `--animate-*` 의 키프레임. 아무것도 0 에서 커지지 않는다(96~97% 에서 자라며 나타난다). 줄인 모션이면 시간이 0 이다 */\n{}\n@media (prefers-reduced-motion: reduce) {{\n  :root {{\n{}\n  }}\n}}\n",
        keyframes.join("\n"),
        reduced.join("\n")
    ))
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let check = args.iter().any(|arg| arg == "--check");
    let repo = repo_folder();
    let mut stale = false;
    for (path, text) in [(tokens_md(), render_markdown()?), (tokens_css(), render_css()?)] {
        if std::fs::read_to_string(&path).is_ok_and(|current| current == text) {
            continue;
        }
        stale = true;
        let name = path.strip_prefix(&repo).unwrap_or(&path).display().to_string();
        if check {
            eprintln!("다릅니다: {name}");
        } else {
            write(&path, text)?;
            println!("지었습니다: {name}");
        }
    }
    if !stale {
        println!("같습니다");
    }
    Ok(i32::from(check && stale))
}
