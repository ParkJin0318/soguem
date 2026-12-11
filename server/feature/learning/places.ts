import { existsSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";

export type LearningBinding =
  | { kind: "mastery"; pathID: string; conversationID: string }
  | { kind: "reading"; materialID: string };

const WORK = "work";
const MATERIALS = "materials";

export class LearningPlaces {
  readonly root: string;

  constructor(dataDirectory: string) {
    this.root = resolve(dataDirectory, "learning");
  }

  materialDirectory(id: string): string {
    return join(this.root, MATERIALS, id);
  }

  unitsDirectory(id: string): string {
    return join(this.materialDirectory(id), "units");
  }

  workDirectory(binding: LearningBinding): string {
    const name = binding.kind === "mastery" ? `mastery.${binding.pathID}.${binding.conversationID}` : `reading.${binding.materialID}`;
    const directory = join(this.root, WORK, name);
    mkdirSync(directory, { recursive: true });
    return directory;
  }

  workRoot(): string {
    const work = join(this.root, WORK);
    mkdirSync(work, { recursive: true });
    return work;
  }

  removeMastery(pathID: string): void {
    const work = join(this.root, WORK);
    if (!existsSync(work)) return;
    for (const name of readdirSync(work)) {
      if (name.startsWith(`mastery.${pathID}.`)) rmSync(join(work, name), { recursive: true, force: true });
    }
  }

  binding(cwd: string | undefined): LearningBinding | undefined {
    if (cwd === undefined) return undefined;
    const directory = resolve(cwd);
    if (dirname(directory) !== join(this.root, WORK)) return undefined;
    const [kind, first, second] = basename(directory).split(".");
    if (kind === "mastery" && first !== undefined && second !== undefined) return { kind, pathID: first, conversationID: second };
    if (kind === "reading" && first !== undefined) return { kind, materialID: first };
    return undefined;
  }
}

export function unitFileName(unit: number): string {
  return `${String(unit + 1).padStart(4, "0")}.txt`;
}
