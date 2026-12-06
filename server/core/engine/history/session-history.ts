import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { characterCount, lastPathComponent, splitOmittingEmpty } from "../../../../shared/strings.ts";

function isSubsequence(needle: string, haystack: string): boolean {
  const wanted = [...needle];
  let position = 0;
  if (wanted.length === 0) return true;
  for (const character of haystack) {
    if (character !== wanted[position]) continue;
    position += 1;
    if (position === wanted.length) return true;
  }
  return false;
}

export const FileMention = {
  rank(query: string, paths: string[], limit = 8): string[] {
    const q = query.toLowerCase();
    if (q === "") return paths.slice(0, limit);
    const scored: { path: string; score: number; length: number }[] = [];
    for (const path of paths) {
      const lowered = path.toLowerCase();
      const name = lastPathComponent(lowered.endsWith("/") ? lowered.slice(0, -1) : lowered);
      let score: number;
      if (name.startsWith(q)) score = 0;
      else if (name.includes(q)) score = 1;
      else if (lowered.includes(q)) score = 2;
      else if (isSubsequence(q, lowered)) score = 3;
      else continue;
      scored.push({ path, score, length: characterCount(path) });
    }
    scored.sort((lhs, rhs) => (lhs.score !== rhs.score ? lhs.score - rhs.score : lhs.length - rhs.length));
    return scored.slice(0, limit).map((item) => item.path);
  },
};

export interface FileListRunner {
  run(executable: string, args: string[], options: { cwd: string; timeoutSeconds: number }): Promise<{
    succeeded: boolean;
    stdout: string;
  }>;
}

const spawnFileListRunner: FileListRunner = {
  async run(executable, args, options) {
    const process = Bun.spawn([executable, ...args], { cwd: options.cwd, stdout: "pipe", stderr: "ignore", stdin: "ignore" });
    const timer = setTimeout(() => process.kill(), options.timeoutSeconds * 1000);
    try {
      const [stdout, code] = await Promise.all([new Response(process.stdout).text(), process.exited]);
      return { succeeded: code === 0, stdout };
    } finally {
      clearTimeout(timer);
    }
  },
};

const SKIPPED_DIRECTORIES: ReadonlySet<string> = new Set([".git", "node_modules", ".build", "build", "dist", ".next", ".venv", "venv", "__pycache__", "Pods", "DerivedData"]);

export class FileMentionIndex {
  static readonly maxFiles = 20_000;
  static readonly maxDepth = 8;
  private cache = new Map<string, { files: string[]; at: number }>();

  constructor(
    private readonly runner: FileListRunner = spawnFileListRunner,
    private readonly now: () => number = Date.now,
  ) {}

  async files(cwd: string): Promise<string[]> {
    const cached = this.cache.get(cwd);
    if (cached !== undefined && this.now() - cached.at < 30_000) return cached.files;
    let files: string[] | undefined;
    try {
      const result = await this.runner.run(
        "git", ["-C", cwd, "ls-files", "--cached", "--others", "--exclude-standard"],
        { cwd, timeoutSeconds: 10 },
      );
      if (result.succeeded) files = splitOmittingEmpty(result.stdout, "\n").slice(0, FileMentionIndex.maxFiles);
    } catch {
      files = undefined;
    }
    const listed = withDirectories(files ?? walkFiles(cwd, FileMentionIndex.maxFiles, FileMentionIndex.maxDepth));
    this.cache.set(cwd, { files: listed, at: this.now() });
    return listed;
  }
}

function withDirectories(files: string[]): string[] {
  const directories = new Set<string>();
  for (const file of files) {
    let slash = file.lastIndexOf("/");
    while (slash > 0) {
      const directory = `${file.slice(0, slash)}/`;
      if (directories.has(directory)) break;
      directories.add(directory);
      slash = file.lastIndexOf("/", slash - 1);
    }
  }
  return [...[...directories].sort(), ...files];
}

function walkFiles(root: string, limit: number, maxDepth: number): string[] {
  const files: string[] = [];
  let level: string[] = [""];
  for (let depth = 0; depth <= maxDepth && level.length > 0 && files.length < limit; depth += 1) {
    const next: string[] = [];
    for (const relative of level) {
      let names: string[];
      try {
        names = readdirSync(join(root, relative)).sort();
      } catch {
        continue;
      }
      for (const name of names) {
        if (name.startsWith(".") || SKIPPED_DIRECTORIES.has(name)) continue;
        const path = relative === "" ? name : `${relative}/${name}`;
        let isDirectory = false;
        try {
          isDirectory = statSync(join(root, path)).isDirectory();
        } catch {
          continue;
        }
        if (isDirectory) next.push(path);
        else files.push(path);
        if (files.length >= limit) return files;
      }
    }
    level = next;
  }
  return files;
}
