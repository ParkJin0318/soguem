import { t } from "../i18n.ts";

export interface AttachedFile {
  path: string;
  directory: boolean;
}

export interface AttachedSnippet {
  label?: string;
  text: string;
}

export interface SplitAttachments {
  text: string;
  files: AttachedFile[];
  snippets: AttachedSnippet[];
}

const LINE_BREAKS = /\r\n?|[\n\u2028\u2029]/g;

export function fileMention(file: AttachedFile): string {
  const path = file.path.replaceAll('"', "").replace(/[/\\]+$/, "");
  return `@"${path}${file.directory ? "/" : ""}"`;
}

export function snippetBlock(snippet: AttachedSnippet): string {
  let label = snippet.label?.replace(LINE_BREAKS, " ");
  while (label !== undefined && /-->|\|/.test(label)) label = label.replace(/-->|\|/g, "");
  label = label?.trim();
  const head = label === undefined || label === "" ? "<!-- attach -->" : `<!-- attach: ${label} -->`;
  return `${head}\n${snippet.text.split(LINE_BREAKS).map((line) => `> ${line}`).join("\n")}`;
}

export function composeAttachments(text: string, files: readonly AttachedFile[], snippets: readonly AttachedSnippet[] = []): string {
  const head = files.length > 0 ? `${files.map(fileMention).join(" ")}\n` : "";
  const quotes = snippets.map(snippetBlock).join("\n\n");
  if (quotes === "") return `${head}${text}`;
  return text === "" ? `${head}${quotes}` : `${head}${quotes}\n\n${text}`;
}

const MENTION = /^@"([^"\n]+)"(?:[ \n]|$)/;
const SNIPPET = /^<!-- attach(?:: (.*?))?(?: \| tab:\S+)? -->\r?\n((?:>[^\n]*(?:\n|$))+)/;

export function splitAttachments(text: string): SplitAttachments {
  let rest = text;
  const files: AttachedFile[] = [];
  for (let match = MENTION.exec(rest); match !== null; match = MENTION.exec(rest)) {
    const raw = match[1]!;
    const directory = raw.endsWith("/");
    files.push({ path: directory ? raw.replace(/\/+$/, "") || "/" : raw, directory });
    rest = rest.slice(match[0].length);
  }
  const snippets: AttachedSnippet[] = [];
  for (let match = SNIPPET.exec(rest); match !== null; match = SNIPPET.exec(rest)) {
    const label = match[1]?.trim();
    const quoted = match[2]!.replace(/\n$/, "").split("\n").map((line) => (line.startsWith("> ") ? line.slice(2) : line.slice(1)));
    snippets.push({ ...(label !== undefined && label !== "" ? { label } : {}), text: quoted.join("\n") });
    rest = rest.slice(match[0].length).replace(/^\n+/, "");
  }
  if (files.length === 0 && snippets.length === 0) return { text, files, snippets };
  return { text: rest, files, snippets };
}

export function attachedSummary(split: SplitAttachments): string {
  if (split.text.trim() !== "") return split.text;
  return [...split.files.map(attachedFileName), ...split.snippets.map((snippet) => snippet.label ?? t("Quote"))].join(", ");
}

export function attachedFileName(file: AttachedFile): string {
  const trimmed = file.path.replace(/\/+$/, "");
  return trimmed.slice(trimmed.lastIndexOf("/") + 1) || trimmed;
}

export function attachedFileLabel(file: AttachedFile): string {
  if (file.directory) return t("Folder");
  const name = attachedFileName(file);
  const dot = name.lastIndexOf(".");
  return dot <= 0 || dot === name.length - 1 ? "" : name.slice(dot + 1).toUpperCase();
}

export function attachedFileTarget(file: AttachedFile, cwd: string | undefined): { kind: "panel"; path: string } | { kind: "reveal" } {
  if (file.directory || cwd === undefined || cwd === "") return { kind: "reveal" };
  const root = cwd.replace(/\/+$/, "");
  return file.path.startsWith(`${root}/`) ? { kind: "panel", path: file.path.slice(root.length + 1) } : { kind: "reveal" };
}
