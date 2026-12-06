export interface StartTag {
  name: string;
  attrs: [string, string | null][];
  line: number;
  selfClosing: boolean;
}

export interface HtmlHandler {
  start?(tag: StartTag): void;
  end?(name: string, line: number): void;
  data?(text: string): void;
}

const RAW_TEXT = new Set(["script", "style"]);
const NAME = /[a-zA-Z][^\t\n\r\f />\x00]*/y;
const SPACE = /[\t\n\r\f ]/;

function lineCounter(text: string): (at: number) => number {
  const starts = [0];
  for (let at = text.indexOf("\n"); at >= 0; at = text.indexOf("\n", at + 1)) starts.push(at + 1);
  return (at) => {
    let low = 0;
    let high = starts.length - 1;
    while (low < high) {
      const mid = (low + high + 1) >> 1;
      if (starts[mid]! <= at) low = mid;
      else high = mid - 1;
    }
    return low + 1;
  };
}

function attributes(text: string, from: number): { attrs: [string, string | null][]; end: number; selfClosing: boolean } | undefined {
  const attrs: [string, string | null][] = [];
  let at = from;
  let selfClosing = false;
  while (at < text.length) {
    const char = text[at]!;
    if (char === ">") return { attrs, end: at + 1, selfClosing };
    if (SPACE.test(char)) {
      at += 1;
      continue;
    }
    if (char === "/") {
      selfClosing = text[at + 1] === ">";
      at += 1;
      continue;
    }
    selfClosing = false;
    let nameEnd = at + 1;
    while (nameEnd < text.length && !/[\t\n\r\f />=]/.test(text[nameEnd]!)) nameEnd += 1;
    const name = text.slice(at, nameEnd).toLowerCase();
    at = nameEnd;
    while (at < text.length && SPACE.test(text[at]!)) at += 1;
    if (text[at] !== "=") {
      attrs.push([name, null]);
      continue;
    }
    at += 1;
    while (at < text.length && SPACE.test(text[at]!)) at += 1;
    const quote = text[at];
    let value: string;
    if (quote === '"' || quote === "'") {
      const close = text.indexOf(quote, at + 1);
      if (close < 0) return undefined;
      value = text.slice(at + 1, close);
      at = close + 1;
    } else {
      let valueEnd = at;
      while (valueEnd < text.length && !/[\t\n\r\f >]/.test(text[valueEnd]!)) valueEnd += 1;
      value = text.slice(at, valueEnd);
      at = valueEnd;
    }
    attrs.push([name, unescapeHtml(value)]);
  }
  return undefined;
}

export function scanHtml(text: string, handler: HtmlHandler): void {
  const lineOf = lineCounter(text);
  let at = 0;
  let rawText: string | undefined;
  const data = (from: number, to: number) => {
    if (to > from) handler.data?.(unescapeHtml(text.slice(from, to)));
  };
  while (at < text.length) {
    if (rawText !== undefined) {
      const close = new RegExp(`</${rawText}[\\t\\n\\r\\f />]`, "ig");
      close.lastIndex = at;
      const found = close.exec(text);
      const end = found === null ? text.length : found.index;
      if (end > at) handler.data?.(text.slice(at, end));
      at = end;
      rawText = undefined;
      continue;
    }
    const open = text.indexOf("<", at);
    if (open < 0) {
      data(at, text.length);
      break;
    }
    data(at, open);
    if (text.startsWith("<!--", open)) {
      const close = text.indexOf("-->", open + 4);
      at = close < 0 ? text.length : close + 3;
      continue;
    }
    const next = text[open + 1] ?? "";
    if (next === "!" || next === "?") {
      const close = text.indexOf(">", open);
      at = close < 0 ? text.length : close + 1;
      continue;
    }
    if (next === "/" && /[a-zA-Z]/.test(text[open + 2] ?? "")) {
      NAME.lastIndex = open + 2;
      const name = NAME.exec(text)![0].toLowerCase();
      const close = text.indexOf(">", open);
      if (close < 0) {
        data(open, text.length);
        break;
      }
      handler.end?.(name, lineOf(open));
      at = close + 1;
      continue;
    }
    if (/[a-zA-Z]/.test(next)) {
      NAME.lastIndex = open + 1;
      const name = NAME.exec(text)![0].toLowerCase();
      const rest = attributes(text, open + 1 + name.length);
      if (rest === undefined) {
        data(open, text.length);
        break;
      }
      const line = lineOf(open);
      handler.start?.({ name, attrs: rest.attrs, line, selfClosing: rest.selfClosing });
      if (!rest.selfClosing && RAW_TEXT.has(name)) rawText = name;
      at = rest.end;
      continue;
    }
    data(open, open + 1);
    at = open + 1;
  }
}

export function attributeMap(attrs: readonly [string, string | null][]): Map<string, string | null> {
  return new Map(attrs);
}

const NAMED: Readonly<Record<string, string>> = {
  amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " ", middot: "·", hellip: "…", mdash: "—", ndash: "–",
  rarr: "→", larr: "←", harr: "↔", times: "×", divide: "÷", plusmn: "±", deg: "°", copy: "©", reg: "®", trade: "™",
  laquo: "«", raquo: "»", lsquo: "‘", rsquo: "’", ldquo: "“", rdquo: "”", bull: "•", minus: "−", le: "≤", ge: "≥", ne: "≠",
};
const LEGACY = new Set(["amp", "lt", "gt", "quot"]);
const REFERENCE = /&(#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[a-zA-Z][a-zA-Z0-9]*;?)/g;

export function unescapeHtml(text: string): string {
  if (!text.includes("&")) return text;
  return text.replace(REFERENCE, (whole, ref: string) => {
    if (ref.startsWith("#")) {
      const body = ref.replace(/;$/, "");
      const code = body[1] === "x" || body[1] === "X" ? Number.parseInt(body.slice(2), 16) : Number.parseInt(body.slice(1), 10);
      if (!Number.isFinite(code) || code <= 0 || code > 0x10ffff) return "�";
      return String.fromCodePoint(code);
    }
    const closed = ref.endsWith(";");
    const name = closed ? ref.slice(0, -1) : ref;
    const value = NAMED[name];
    if (value === undefined || (!closed && !LEGACY.has(name))) return whole;
    return value;
  });
}

export function escapeHtml(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&#x27;");
}

export function splitUrl(href: string): { scheme: string; netloc: string; path: string } {
  let rest = href.split("#")[0]!.split("?")[0]!;
  let scheme = "";
  const schemed = /^([a-zA-Z][a-zA-Z0-9+.-]*):/.exec(rest);
  if (schemed !== null) {
    scheme = schemed[1]!.toLowerCase();
    rest = rest.slice(schemed[0].length);
  }
  let netloc = "";
  if (rest.startsWith("//")) {
    const slash = rest.indexOf("/", 2);
    netloc = slash < 0 ? rest.slice(2) : rest.slice(2, slash);
    rest = slash < 0 ? "" : rest.slice(slash);
  }
  return { scheme, netloc, path: rest };
}

export function unquote(text: string): string {
  return text.replace(/(?:%[0-9A-Fa-f]{2})+/g, (run) => {
    try {
      return decodeURIComponent(run);
    } catch {
      return run;
    }
  });
}
