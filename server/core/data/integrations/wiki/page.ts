import { dirname, relative, resolve, sep } from "node:path";
import type { WikiRules } from "../../../../../shared/wiki/vault-rules.ts";
import { attributeMap, scanHtml, splitUrl, unquote } from "./html.ts";

export interface PageLink {
  href: string;
  rel: string | null;
  line: number;
  tag: string;
}

export interface Page {
  path: string;
  lang: string | null;
  charset: string | null;
  title: string;
  meta: Map<string, string>;
  links: PageLink[];
  violations: [number, string][];
  hasArticle: boolean;
  classes: [number, string, string][];
}

const SVG_IN_FIGURE = "<svg> 도표는 <figure> 안에 <figcaption> 과 함께 둔다";

function words(value: string | null | undefined): string[] {
  return (value ?? "").split(/\s+/).filter((word) => word !== "");
}

export function parsePage(path: string, text: string, rules: WikiRules): Page {
  const page: Page = { path, lang: null, charset: null, title: "", meta: new Map(), links: [], violations: [], hasArticle: false, classes: [] };
  const html = rules.html;
  const globals = new Set(html.globalAttributes);
  const paint = new RegExp(html.svg.paint, "i");
  const svgClasses = new Set(html.svg.classes);
  let inTitle = false;
  let svg = 0;
  const figures: [number, boolean, boolean][] = [];

  const checkPaint = (line: number, tag: string, attrs: Map<string, string | null>) => {
    for (const name of html.svg.paintAttributes) {
      if (!attrs.has(name)) continue;
      const value = (attrs.get(name) ?? "").trim();
      if (!paint.test(value)) page.violations.push([line, `<${tag}> 의 ${name}=${value} 대신 currentColor·none 을 쓰고 색은 class 로 준다`]);
    }
    const bad = [...new Set(words(attrs.get("class")))].filter((name) => !svgClasses.has(name)).sort();
    if (bad.length > 0) page.violations.push([line, `<${tag}> 의 class ${bad.join(" ")} 은 쓸 수 없다 (${[...svgClasses].sort().join(", ")})`]);
  };

  const start = (tag: string, list: [string, string | null][], line: number) => {
    const attrs = attributeMap(list);
    const inSvg = svg > 0;
    const allowed = (inSvg ? html.svg.tags : html.tags)[tag];
    if (allowed === undefined) {
      page.violations.push([line, `${inSvg ? "<svg> 안에서 " : ""}허용하지 않는 태그 <${tag}>`]);
    } else {
      const ok = new Set(allowed);
      for (const name of attrs.keys()) {
        if (!ok.has(name) && !globals.has(name)) page.violations.push([line, `<${tag}> 에 허용하지 않는 속성 ${name}`]);
      }
    }
    if (tag === "svg") svg += 1;
    if (inSvg) {
      checkPaint(line, tag, attrs);
      return;
    }
    for (const name of words(attrs.get("class"))) page.classes.push([line, tag, name]);
    switch (tag) {
      case "html":
        page.lang = attrs.get("lang") ?? null;
        break;
      case "meta":
        if (attrs.has("charset")) page.charset = (attrs.get("charset") ?? "").toLowerCase();
        else if (attrs.has("name")) page.meta.set(attrs.get("name") ?? "", (attrs.get("content") ?? "").trim());
        break;
      case "title":
        inTitle = true;
        break;
      case "article":
        page.hasArticle = true;
        break;
      case "a": {
        const href = attrs.get("href");
        if (href) page.links.push({ href, rel: attrs.get("rel") ?? null, line, tag: "a" });
        break;
      }
      case "img":
        page.links.push({ href: attrs.get("src") ?? "", rel: null, line, tag: "img" });
        if (!attrs.get("alt")) page.violations.push([line, "<img> 에 alt 가 없다"]);
        break;
      case "link":
        if (attrs.get("rel") !== "stylesheet") page.violations.push([line, "<link> 는 rel=stylesheet 만 쓴다"]);
        page.links.push({ href: attrs.get("href") ?? "", rel: "stylesheet", line, tag: "link" });
        break;
      case "figure":
        figures.push([line, false, false]);
        break;
      case "figcaption":
        if (figures.length > 0) figures.at(-1)![2] = true;
        break;
      case "svg":
        if (figures.length > 0) figures.at(-1)![1] = true;
        else page.violations.push([line, SVG_IN_FIGURE]);
        break;
    }
  };

  scanHtml(text, {
    start(tag) {
      start(tag.name, tag.attrs, tag.line);
      if (tag.selfClosing && tag.name === "svg") svg -= 1;
    },
    end(tag) {
      if (tag === "title") inTitle = false;
      else if (tag === "svg") svg = Math.max(0, svg - 1);
      else if (tag === "figure" && figures.length > 0 && svg === 0) {
        const [line, hasSvg, hasCaption] = figures.pop()!;
        if (hasSvg && !hasCaption) page.violations.push([line, SVG_IN_FIGURE]);
      }
    },
    data(text) {
      if (inTitle) page.title += text;
    },
  });
  page.title = page.title.trim();
  return page;
}

const CSS_COMMENT = /\/\*[\s\S]*?\*\//g;
const CSS_CLASS = /\.(-?[_a-zA-Z][\w-]*)/g;

export function cssClasses(css: string): Set<string> {
  const out = new Set<string>();
  for (const [, block] of css.replace(CSS_COMMENT, "").matchAll(/([^{}]+)\{/g)) {
    for (const raw of block!.split(",")) {
      const selector = raw.trim();
      if (selector === "" || selector.startsWith("@") || selector.startsWith("svg")) continue;
      for (const [, name] of selector.matchAll(CSS_CLASS)) out.add(name!);
    }
  }
  return out;
}

export function wikiTarget(wikiDir: string, pagePath: string, href: string, rules: WikiRules): string | undefined {
  const url = splitUrl(href);
  if (url.scheme !== "" || url.netloc !== "" || url.path === "" || url.path.startsWith("/")) return undefined;
  const target = resolve(dirname(pagePath), unquote(url.path));
  const parts = relative(wikiDir, target).split(sep);
  if (parts[0] === ".." || parts.length !== 2) return undefined;
  if (!Object.values(rules.types).includes(parts[0]!) || !parts[1]!.endsWith(".html")) return undefined;
  return parts.join("/");
}
