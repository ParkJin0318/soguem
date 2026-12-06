import { existsSync, lstatSync, readFileSync, readdirSync, statSync } from "node:fs";
import { extname, join } from "node:path";
import { toISO, type ISODate } from "../../../shared/time.ts";
import { frontmatterName, frontmatterSummary, parseFrontmatter, splitFrontmatter, type PackFrontmatter } from "../../../shared/frontmatter.ts";
import {
  USER_SCOPE_ID, packManifestSchema,
  type PackCompanionFile, type PackDocumentKind, type PackDocumentSummary, type PackManifest, type PackScope, type PackSnapshot,
} from "./pack-models.ts";
import { compareCodeUnits } from "../../../shared/strings.ts";

const DISTANT_PAST: ISODate = "0001-01-01T00:00:00Z";

export function scanPacks(packsRoot: string): PackSnapshot[] {
  return visibleEntries(packsRoot)
    .filter((name) => isDirectoryNoFollow(join(packsRoot, name)))
    .map((name) => scanPack(join(packsRoot, name), name, "pack"))
    .filter((pack): pack is PackSnapshot => pack !== null)
    .sort((left, right) => compareCodeUnits(left.id, right.id));
}

export function scanUserScope(home: string): PackSnapshot | null {
  return scanPack(join(home, ".claude"), USER_SCOPE_ID, "user");
}

export function scanUserScopes(scopes: readonly { id: string; title: string; root: string }[]): PackSnapshot[] {
  return scopes.flatMap((scope) => {
    const pack = scanPack(scope.root, scope.id, "user");
    return pack === null ? [] : [{ ...pack, title: scope.title }];
  });
}

function scanPack(root: string, packID: string, scope: PackScope): PackSnapshot | null {
  const agentsDir = join(root, "agents");
  const skillsDir = join(root, "skills");
  const hasAgents = isDirectory(agentsDir);
  const hasSkills = isDirectory(skillsDir);
  if (!hasAgents && !hasSkills) return null;

  const manifest = loadManifest(root);
  return {
    id: packID, scope, root,
    ...(manifest ? { manifest } : {}),
    agents: hasAgents ? scanAgents(agentsDir, packID) : [],
    skills: hasSkills ? scanSkills(skillsDir, packID) : [],
  };
}

function scanAgents(dir: string, packID: string): PackDocumentSummary[] {
  return visibleEntries(dir)
    .filter((name) => extname(name) === ".md")
    .map((name) => summary({
      file: join(dir, name), id: `${packID}/agents/${name}`, packID, kind: "agent",
      fallbackName: name.slice(0, -".md".length), companions: [],
    }))
    .filter((document): document is PackDocumentSummary => document !== null)
    .sort((left, right) => compareCodeUnits(left.name, right.name));
}

function scanSkills(dir: string, packID: string): PackDocumentSummary[] {
  return visibleEntries(dir)
    .filter((name) => isDirectory(join(dir, name)))
    .map((skillName) => {
      const skillDir = join(dir, skillName);
      const file = join(skillDir, "SKILL.md");
      if (!existsSync(file)) return null;
      return summary({
        file, id: `${packID}/skills/${skillName}/SKILL.md`, packID, kind: "skill",
        fallbackName: skillName, companions: companionFiles(skillDir),
      });
    })
    .filter((document): document is PackDocumentSummary => document !== null)
    .sort((left, right) => compareCodeUnits(left.name, right.name));
}

function summary(input: {
  file: string; id: string; packID: string; kind: PackDocumentKind; fallbackName: string; companions: PackCompanionFile[];
}): PackDocumentSummary | null {
  const text = readText(input.file);
  if (text === null) return null;
  const { frontmatterText } = splitFrontmatter(text);
  const frontmatter: PackFrontmatter = frontmatterText === null ? { fields: [] } : parseFrontmatter(frontmatterText);
  const modifiedAt = attempt(() => toISO(statSync(input.file).mtime)) ?? DISTANT_PAST;
  const description = frontmatterSummary(frontmatter);
  return {
    id: input.id, packID: input.packID, kind: input.kind,
    name: frontmatterName(frontmatter) ?? input.fallbackName,
    ...(description !== null ? { summary: description } : {}),
    frontmatter, filePath: input.file, modifiedAt,
    companions: input.companions,
  };
}

function companionFiles(skillDir: string): PackCompanionFile[] {
  const files: PackCompanionFile[] = [];
  const walk = (dir: string, prefix: string) => {
    for (const name of visibleEntries(dir)) {
      const filePath = join(dir, name);
      const relPath = prefix === "" ? name : `${prefix}/${name}`;
      const stats = attempt(() => lstatSync(filePath));
      if (!stats) continue;
      if (stats.isDirectory()) {
        walk(filePath, relPath);
      } else if (stats.isFile() && relPath !== "SKILL.md") {
        files.push({ relPath, filePath, size: stats.size });
      }
    }
  };
  walk(skillDir, "");
  return files.sort((left, right) => compareCodeUnits(left.relPath, right.relPath));
}

function loadManifest(root: string): PackManifest | null {
  return attempt(() => {
    const parsed = packManifestSchema.safeParse(JSON.parse(readFileSync(join(root, ".claude-plugin/plugin.json"), "utf8")));
    return parsed.success ? parsed.data : null;
  });
}

function visibleEntries(dir: string): string[] {
  return (attempt(() => readdirSync(dir)) ?? []).filter((name) => !name.startsWith("."));
}

function isDirectory(path: string): boolean {
  return attempt(() => statSync(path).isDirectory()) ?? false;
}

function isDirectoryNoFollow(path: string): boolean {
  return attempt(() => lstatSync(path).isDirectory()) ?? false;
}

function readText(file: string): string | null {
  return attempt(() => new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(readFileSync(file)));
}

function attempt<T>(body: () => T): T | null {
  try {
    return body();
  } catch {
    return null;
  }
}
