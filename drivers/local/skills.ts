import { existsSync, readFileSync, readdirSync } from "node:fs";
import { basename, join } from "node:path";
import { jget, jstr, parseJSON } from "../../shared/session/json-value.ts";
import type { BuiltinTool } from "./tools.ts";
import { clip } from "./tools.ts";

export interface LocalSkill {
  id: string;
  name: string;
  summary: string;
  file: string;
}

const SUMMARY_LENGTH = 100;
const SKILL_LIMIT = 12_000;

function pluginName(pack: string): string {
  try {
    return jstr(jget(parseJSON(readFileSync(join(pack, ".claude-plugin", "plugin.json"), "utf8")), "name")) ?? basename(pack);
  } catch {
    return basename(pack);
  }
}

export function frontmatter(text: string): { fields: Map<string, string>; body: string } {
  const fields = new Map<string, string>();
  const match = /^---\n([\s\S]*?)\n---\n?/.exec(text);
  if (match === null) return { fields, body: text };
  const lines = match[1]!.split("\n");
  for (let index = 0; index < lines.length; index += 1) {
    const line = lines[index]!;
    const pair = /^([A-Za-z][\w-]*):\s*(.*)$/.exec(line);
    if (pair === null) continue;
    let value = pair[2]!.trim();
    if (value === ">" || value === ">-" || value === "|" || value === "|-") {
      const folded: string[] = [];
      while (index + 1 < lines.length && /^\s+\S/.test(lines[index + 1]!)) {
        index += 1;
        folded.push(lines[index]!.trim());
      }
      value = folded.join(value.startsWith("|") ? "\n" : " ");
    }
    fields.set(pair[1]!, value.replace(/^["']|["']$/g, ""));
  }
  return { fields, body: text.slice(match[0].length) };
}

function summaryOf(description: string): string {
  const first = description.split(/ — |\. |。/)[0]!.trim();
  return first.length > SUMMARY_LENGTH ? `${first.slice(0, SUMMARY_LENGTH - 1)}…` : first;
}

export function packSkills(packs: readonly string[]): LocalSkill[] {
  const skills: LocalSkill[] = [];
  for (const pack of packs) {
    const directory = join(pack, "skills");
    let names: string[];
    try {
      names = readdirSync(directory).sort();
    } catch {
      continue;
    }
    const plugin = pluginName(pack);
    for (const entry of names) {
      const file = join(directory, entry, "SKILL.md");
      if (!existsSync(file)) continue;
      let fields: Map<string, string>;
      try {
        fields = frontmatter(readFileSync(file, "utf8")).fields;
      } catch {
        continue;
      }
      const name = fields.get("name") || entry;
      skills.push({ id: `${plugin}:${name}`, name, summary: summaryOf(fields.get("description") ?? ""), file });
    }
  }
  return skills;
}

export function skillTool(skills: readonly LocalSkill[]): BuiltinTool | undefined {
  if (skills.length === 0) return undefined;
  const listing = skills.map((skill) => `- ${skill.id}${skill.summary !== "" ? `: ${skill.summary}` : ""}`).join("\n");
  return {
    name: "Skill",
    description: `스킬(작업 절차서)을 이름으로 불러 그 본문을 읽습니다. 요청이 스킬의 영역이면 일을 시작하기 전에 먼저 부릅니다. 쓸 수 있는 스킬:\n${listing}`,
    parameters: {
      type: "object",
      properties: { skill: { type: "string", description: "스킬 이름, 예: soguem-knowledge:cli" } },
      required: ["skill"],
    },
    kind: "read",
    edits: false,
    shape: (input) => ({ kind: "read", title: `Skill ${jstr(jget(input, "skill")) ?? ""}`.trim() }),
    async run(input) {
      const wanted = jstr(jget(input, "skill"))?.trim() ?? "";
      const skill = skills.find((candidate) => candidate.id === wanted) ?? skills.find((candidate) => candidate.name === wanted);
      if (skill === undefined) return { text: `없는 스킬입니다: ${wanted}. 쓸 수 있는 스킬: ${skills.map((candidate) => candidate.id).join(", ")}`, failed: true };
      const { body } = frontmatter(readFileSync(skill.file, "utf8"));
      return { text: clip(`# ${skill.id}\n(스킬 폴더: ${join(skill.file, "..")} — 본문이 가리키는 파일은 이 폴더 기준입니다)\n\n${body.trim()}`, SKILL_LIMIT), failed: false };
    },
  };
}
