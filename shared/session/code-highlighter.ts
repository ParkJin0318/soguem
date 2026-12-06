export type TokenKind = "comment" | "string" | "number" | "keyword" | "type" | "function" | "attribute";

export interface Token {
  range: { location: number; length: number };
  kind: TokenKind;
}

type Rule = readonly [RegExp, TokenKind];

interface Grammar {
  spans: Rule[];
  words: Rule[];
}

const MAX_LENGTH = 60_000;

function tokens(code: string, language: string | undefined): Token[] {
  if (code.length === 0 || code.length > MAX_LENGTH) return [];
  const grammar = grammarFor(language);
  const found: Token[] = [];
  const covered = new Uint8Array(code.length);

  const claim = (location: number, length: number, kind: TokenKind): void => {
    if (length <= 0) return;
    for (let index = location; index < location + length; index += 1) {
      if (covered[index] === 1) return;
    }
    found.push({ range: { location, length }, kind });
    covered.fill(1, location, location + length);
  };

  for (const [regex, kind] of grammar.spans) {
    for (const match of code.matchAll(regex)) claim(match.index, match[0].length, kind);
  }
  for (const [regex, kind] of grammar.words) {
    for (const match of code.matchAll(regex)) {
      const group = match.indices?.[1];
      if (group !== undefined) {
        claim(group[0], group[1] - group[0], kind);
      } else {
        claim(match.index, match[0].length, kind);
      }
    }
  }
  return found.sort((lhs, rhs) => lhs.range.location - rhs.range.location);
}

const WORD = String.raw`\p{Alphabetic}\p{M}\p{Nd}\p{Pc}‌‍`;
const BOUNDARY = `(?:(?<=[${WORD}])(?![${WORD}])|(?<![${WORD}])(?=[${WORD}]))`;

function icu(pattern: string): RegExp {
  let flags = "dgu";
  let source = pattern;
  for (;;) {
    const inline = /^\(\?([im]+)\)/.exec(source);
    if (inline === null) break;
    for (const flag of inline[1]!) if (!flags.includes(flag)) flags += flag;
    source = source.slice(inline[0].length);
  }
  let translated = "";
  let inClass = false;
  for (let index = 0; index < source.length; index += 1) {
    const char = source[index]!;
    if (char === "\\") {
      const next = source[index + 1] ?? "";
      index += 1;
      if (next === "b" && !inClass) translated += BOUNDARY;
      else if (next === "w") translated += inClass ? WORD : `[${WORD}]`;
      else if (next === "d") translated += String.raw`\p{Nd}`;
      else translated += char + next;
      continue;
    }
    if (char === "[") inClass = true;
    else if (char === "]") inClass = false;
    translated += char;
  }
  return new RegExp(translated, flags);
}

function keywords(list: string): RegExp {
  return icu(String.raw`\b(?:` + list.split(" ").filter((word) => word !== "").join("|") + String.raw`)\b`);
}

function normalized(language: string | undefined): string {
  const lowered = (language ?? "").toLowerCase().replace(/^[\t\p{Zs}]+|[\t\p{Zs}]+$/gu, "");
  const aliases: Record<string, string> = {
    kt: "kotlin", kts: "kotlin", ts: "typescript", js: "javascript",
    py: "python", rb: "ruby", rs: "rust", yml: "yaml", "c++": "cpp",
    "objective-c": "objectivec", m: "objectivec", mm: "objectivec", h: "c",
  };
  return Object.hasOwn(aliases, lowered) ? aliases[lowered]! : lowered;
}

interface Grammars {
  swift: Grammar; kotlin: Grammar; javascript: Grammar; python: Grammar; shell: Grammar; ruby: Grammar;
  go: Grammar; rust: Grammar; cFamily: Grammar; yaml: Grammar; sql: Grammar; diff: Grammar; generic: Grammar;
}

let cached: Grammars | undefined;

function grammars(): Grammars {
  if (cached !== undefined) return cached;

  const doubleString = icu(String.raw`"(?:[^"\\\n]|\\.)*"`);
  const singleString = icu(String.raw`'(?:[^'\\\n]|\\.)*'`);
  const backtickString = icu("`(?:[^`\\\\]|\\\\.)*`");
  const tripleString = icu(String.raw`"""[\s\S]*?"""`);
  const slashComment = icu(String.raw`//[^\n]*`);
  const blockComment = icu(String.raw`/\*[\s\S]*?\*/`);
  const hashComment = icu(String.raw`(?m)(?:^|(?<=\s))#[^\n]*`);
  const dashComment = icu(String.raw`--[^\n]*`);
  const number = icu(String.raw`\b(?:0x[0-9a-fA-F_]+|\d[\d_]*(?:\.\d+)?(?:[eE][+-]?\d+)?)\b`);
  const typeName = icu(String.raw`\b[A-Z][A-Za-z0-9_]*\b`);
  const functionCall = icu(String.raw`\b([a-z_][A-Za-z0-9_]*)(?=\s*\()`);
  const annotation = icu(String.raw`@[A-Za-z_][A-Za-z0-9_]*`);

  const cSpans: Rule[] = [
    [blockComment, "comment"], [slashComment, "comment"], [tripleString, "string"],
    [doubleString, "string"], [singleString, "string"],
  ];

  const words = (keywordList: string): Rule[] => [
    [annotation, "attribute"], [keywords(keywordList), "keyword"], [number, "number"],
    [typeName, "type"], [functionCall, "function"],
  ];

  cached = {
    swift: {
      spans: cSpans,
      words: words(
        "let var func return if else guard switch case default for in while repeat break continue struct class "
        + "enum protocol extension import public private internal fileprivate open static final init deinit self "
        + "Self super nil true false throws throw try catch do async await actor some any where as is inout "
        + "override mutating nonisolated weak unowned lazy typealias associatedtype defer subscript get set"),
    },
    kotlin: {
      spans: cSpans,
      words: words(
        "val var fun return if else when for in while do break continue class interface object data sealed "
        + "enum companion import package public private protected internal open override abstract final "
        + "suspend inline null true false this super is as try catch finally throw typealias lateinit by "
        + "init constructor new void static extends implements"),
    },
    javascript: {
      spans: [...cSpans, [backtickString, "string"]],
      words: words(
        "const let var function return if else switch case default for of in while do break continue class "
        + "extends new this super import export from as async await try catch finally throw typeof instanceof "
        + "null undefined true false interface type enum implements public private protected readonly"),
    },
    python: {
      spans: [
        [icu(String.raw`(?:'''[\s\S]*?'''|"""[\s\S]*?""")`), "string"], [hashComment, "comment"],
        [doubleString, "string"], [singleString, "string"],
      ],
      words: words(
        "def class return if elif else for in while break continue import from as with try except "
        + "finally raise lambda yield pass None True False and or not is global nonlocal async await self"),
    },
    shell: {
      spans: [[hashComment, "comment"], [doubleString, "string"], [singleString, "string"]],
      words: [
        [keywords("if then else elif fi for in do done while case esac function return export local echo cd "
          + "exit set unset source"), "keyword"],
        [icu(String.raw`\$\{?[A-Za-z_][A-Za-z0-9_]*\}?`), "type"],
        [icu(String.raw`(?<=\s)--?[A-Za-z][\w-]*`), "attribute"], [number, "number"],
      ],
    },
    ruby: {
      spans: [[hashComment, "comment"], [doubleString, "string"], [singleString, "string"]],
      words: words("def class module end return if elsif else unless case when for in "
        + "while do begin rescue ensure yield nil true false self require"),
    },
    go: {
      spans: [...cSpans, [backtickString, "string"]],
      words: words(
        "func package import return if else switch case default for range go defer chan map struct interface "
        + "type var const nil true false break continue select"),
    },
    rust: {
      spans: cSpans,
      words: words(
        "fn let mut pub use mod struct enum impl trait return if else match for in while loop break continue "
        + "self Self crate super as where async await move ref const static true false unsafe dyn"),
    },
    cFamily: {
      spans: [...cSpans, [icu(String.raw`(?m)^\s*#\s*\w+`), "attribute"]],
      words: words(
        "int char float double void long short unsigned signed struct union enum typedef const static extern "
        + "return if else switch case default for while do break continue sizeof NULL nullptr true false class "
        + "public private protected virtual namespace using template typename auto new delete self nil YES NO"),
    },
    yaml: {
      spans: [[hashComment, "comment"], [doubleString, "string"], [singleString, "string"]],
      words: [
        [icu(String.raw`(?m)^\s*-?\s*([A-Za-z_][\w.-]*)\s*(?=:)`), "keyword"],
        [keywords("true false null yes no"), "number"], [number, "number"],
      ],
    },
    sql: {
      spans: [[dashComment, "comment"], [singleString, "string"]],
      words: [
        [icu(String.raw`(?i)\b(?:select|from|where|insert|into|values|update|set|delete|create|table|index|join|left|`
          + String.raw`right|inner|outer|on|group|by|order|limit|and|or|not|null|as|distinct|having|union|primary|key)\b`),
        "keyword"],
        [number, "number"],
      ],
    },
    diff: {
      spans: [
        [icu(String.raw`(?m)^\+[^\n]*`), "string"], [icu(String.raw`(?m)^-[^\n]*`), "keyword"],
        [icu(String.raw`(?m)^@@[^\n]*`), "attribute"],
      ],
      words: [],
    },
    generic: {
      spans: [...cSpans, [hashComment, "comment"]],
      words: [[number, "number"], [typeName, "type"], [functionCall, "function"]],
    },
  };
  return cached;
}

function grammarFor(language: string | undefined): Grammar {
  const all = grammars();
  switch (normalized(language)) {
    case "swift": return all.swift;
    case "kotlin": case "java": case "groovy": case "scala": return all.kotlin;
    case "typescript": case "javascript": case "tsx": case "jsx": case "json": return all.javascript;
    case "python": return all.python;
    case "bash": case "shell": case "sh": case "zsh": case "console": return all.shell;
    case "ruby": return all.ruby;
    case "go": return all.go;
    case "rust": return all.rust;
    case "c": case "cpp": case "objectivec": case "objc": case "csharp": case "cs": return all.cFamily;
    case "yaml": case "toml": case "ini": return all.yaml;
    case "sql": return all.sql;
    case "diff": return all.diff;
    default: return all.generic;
  }
}

export const CodeHighlighter = { maxLength: MAX_LENGTH, tokens, normalized };
