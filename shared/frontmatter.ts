import { leadingSpaces, strictInt, trimWhitespaces, unquote } from "./strings.ts";
import { t } from "./i18n.ts";

const PACK_FRONTMATTER_KEYS = [
  "name", "description", "model", "maxTurns", "permissionMode", "tools", "skills", "mcpServers",
] as const;
export type PackFrontmatterKey = (typeof PACK_FRONTMATTER_KEYS)[number];

export function frontmatterKeyDisplayName(key: PackFrontmatterKey): string {
  return {
    name: t("Name"),
    description: t("Description"),
    model: t("Model"),
    maxTurns: t("Max turns"),
    permissionMode: t("Permission mode"),
    tools: t("Tools"),
    skills: t("Skills"),
    mcpServers: t("MCP servers"),
  }[key];
}

export type FrontmatterValue =
  | { kind: "scalar"; value: string }
  | { kind: "list"; items: string[] };

export interface FrontmatterField {
  readonly key: string;
  readonly value: FrontmatterValue;
}

export interface PackFrontmatter {
  readonly fields: FrontmatterField[];
}

export function frontmatterName(frontmatter: PackFrontmatter): string | null {
  return scalar(frontmatter, "name");
}

export function frontmatterSummary(frontmatter: PackFrontmatter): string | null {
  return scalar(frontmatter, "description");
}

export function frontmatterModel(frontmatter: PackFrontmatter): string | null {
  return scalar(frontmatter, "model");
}

export function frontmatterPermissionMode(frontmatter: PackFrontmatter): string | null {
  return scalar(frontmatter, "permissionMode");
}

export function frontmatterMaxTurns(frontmatter: PackFrontmatter): number | null {
  const text = scalar(frontmatter, "maxTurns");
  return text === null ? null : strictInt(text);
}

export function frontmatterTools(frontmatter: PackFrontmatter): string[] {
  return list(frontmatter, "tools");
}

export function frontmatterSkills(frontmatter: PackFrontmatter): string[] {
  return list(frontmatter, "skills");
}

export function frontmatterMcpServers(frontmatter: PackFrontmatter): string[] {
  return list(frontmatter, "mcpServers");
}

export function unknownFields(frontmatter: PackFrontmatter): FrontmatterField[] {
  return frontmatter.fields.filter((field) => !(PACK_FRONTMATTER_KEYS as readonly string[]).includes(field.key));
}

function value(frontmatter: PackFrontmatter, key: PackFrontmatterKey): FrontmatterValue | undefined {
  return frontmatter.fields.find((field) => field.key === key)?.value;
}

function scalar(frontmatter: PackFrontmatter, key: PackFrontmatterKey): string | null {
  const found = value(frontmatter, key);
  return found?.kind === "scalar" ? found.value : null;
}

function list(frontmatter: PackFrontmatter, key: PackFrontmatterKey): string[] {
  const found = value(frontmatter, key);
  if (!found) return [];
  if (found.kind === "list") return found.items;
  return found.value === "" ? [] : [found.value];
}

export function splitFrontmatter(markdown: string): { frontmatterText: string | null; body: string } {
  const lines = markdown.split("\n");
  if (trimWhitespaces(lines[0] ?? "") !== "---") return { frontmatterText: null, body: markdown };
  const close = lines.findIndex((line, index) => index > 0 && trimWhitespaces(line) === "---");
  if (close === -1) return { frontmatterText: null, body: markdown };
  return { frontmatterText: lines.slice(1, close).join("\n"), body: lines.slice(close + 1).join("\n") };
}

export function parseFrontmatter(text: string): PackFrontmatter {
  const fields: FrontmatterField[] = [];
  const lines = text.split("\n");
  let i = 0;
  while (i < lines.length) {
    const line = lines[i]!;
    const trimmed = trimWhitespaces(line);
    i += 1;
    if (trimmed === "" || trimmed.startsWith("#")) continue;
    const colon = trimmed.indexOf(":");
    if (line.startsWith(" ") || colon === -1) continue;
    const key = trimWhitespaces(trimmed.slice(0, colon));
    const rest = trimWhitespaces(trimmed.slice(colon + 1));

    const continuation: string[] = [];
    while (i < lines.length) {
      const next = lines[i]!;
      if (trimWhitespaces(next) === "") {
        if (!(lines[i + 1]?.startsWith(" ") ?? false)) break;
        continuation.push("");
        i += 1;
        continue;
      }
      if (!next.startsWith(" ")) break;
      continuation.push(next);
      i += 1;
    }
    fields.push({ key, value: parseValue(rest, continuation) });
  }
  return { fields };
}

function parseValue(rest: string, continuation: string[]): FrontmatterValue {
  const trimmedItems = continuation.map(trimWhitespaces);
  const folded = (): FrontmatterValue => ({ kind: "scalar", value: trimmedItems.filter((item) => item !== "").join(" ") });
  switch (rest) {
    case ">": case ">-": case ">+":
      return folded();
    case "|": case "|-": case "|+":
      return { kind: "scalar", value: literalBlock(continuation) };
    case "": {
      const dashItems = trimmedItems.filter((item) => item.startsWith("- ") || item === "-");
      if (dashItems.length > 0) {
        return { kind: "list", items: dashItems.map((item) => unquote(trimWhitespaces(item.slice(item === "-" ? 1 : 2)))) };
      }
      return folded();
    }
    default:
      if (rest.startsWith("[") && rest.endsWith("]")) {
        const items = rest.slice(1, -1).split(",")
          .map((item) => unquote(trimWhitespaces(item)))
          .filter((item) => item !== "");
        return { kind: "list", items };
      }
      return { kind: "scalar", value: unquote(rest) };
  }
}

function literalBlock(continuation: string[]): string {
  const indents = continuation.filter((line) => trimWhitespaces(line) !== "").map(leadingSpaces);
  const indent = indents.length === 0 ? 0 : Math.min(...indents);
  return continuation.map((line) => line.slice(Math.min(indent, line.length))).join("\n");
}
