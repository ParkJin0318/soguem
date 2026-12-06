import { existsSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { agyWireCensus, censusDiff, claudeWireCensus, helpFlags } from "../../drivers/coverage/census.ts";

const COVERAGE = join(import.meta.dir, "..", "..", "drivers", "coverage");
const args = process.argv.slice(2);
const write = args.includes("--write");
const typesAt = args.indexOf("--sdk-types");
const typesArg = typesAt === -1 ? undefined : args[typesAt + 1];
const only = args.find((arg) => arg === "claude" || arg === "agy");

async function output(argv: string[]): Promise<string> {
  const child = Bun.spawn(argv, { stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  const timer = setTimeout(() => child.kill(), 30_000);
  try {
    const [out, err] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text()]);
    await child.exited;
    return `${out}\n${err}`;
  } finally {
    clearTimeout(timer);
  }
}

function version(text: string): string {
  return /\d+\.\d+\.\d+/.exec(text)?.[0] ?? "unknown";
}

async function sdkTypes(): Promise<{ text: string; version: string; cleanup: () => void }> {
  if (typesArg !== undefined) {
    const manifest = join(dirname(typesArg), "package.json");
    return {
      text: readFileSync(typesArg, "utf8"),
      version: existsSync(manifest) ? String((JSON.parse(readFileSync(manifest, "utf8")) as { version?: string }).version ?? "unknown") : "unknown",
      cleanup: () => undefined,
    };
  }
  const directory = mkdtempSync(join(tmpdir(), "agent-census-"));
  const cleanup = (): void => rmSync(directory, { recursive: true, force: true });
  await output(["npm", "pack", "@anthropic-ai/claude-agent-sdk", "--pack-destination", directory, "--silent"]);
  const tarball = readdirSync(directory).find((name) => name.endsWith(".tgz"));
  if (tarball === undefined) {
    cleanup();
    throw new Error("Agent SDK 꾸러미를 받지 못했습니다. --sdk-types <sdk.d.ts> 로 주십시오.");
  }
  await output(["tar", "-xzf", join(directory, tarball), "-C", directory, "package/sdk.d.ts", "package/package.json"]);
  const manifest = JSON.parse(readFileSync(join(directory, "package", "package.json"), "utf8")) as { version?: string };
  return { text: readFileSync(join(directory, "package", "sdk.d.ts"), "utf8"), version: String(manifest.version ?? "unknown"), cleanup };
}

type Snapshot = { source: Record<string, string> } & Record<string, string[] | Record<string, string>>;

function settle(file: string, next: Snapshot): boolean {
  const path = join(COVERAGE, file);
  const previous = existsSync(path) ? JSON.parse(readFileSync(path, "utf8")) as Snapshot : undefined;
  let changed = previous === undefined;
  console.log(`\n# ${file} — ${Object.entries(next.source).map(([key, value]) => `${key} ${value}`).join(" · ")}`);
  for (const [group, items] of Object.entries(next)) {
    if (!Array.isArray(items)) continue;
    const before = previous?.[group];
    const diff = censusDiff(Array.isArray(before) ? before : [], items);
    console.log(`${group}: ${items.length}개${diff.added.length + diff.removed.length === 0 ? "" : ` (+${diff.added.length} −${diff.removed.length})`}`);
    for (const item of diff.added) console.log(`  + ${item}`);
    for (const item of diff.removed) console.log(`  − ${item}`);
    if (diff.added.length + diff.removed.length > 0) changed = true;
  }
  if (previous !== undefined && JSON.stringify(previous.source) !== JSON.stringify(next.source)) changed = true;
  if (write) writeFileSync(path, `${JSON.stringify(next, null, 2)}\n`);
  return changed;
}

let changed = false;

if (only !== "agy") {
  const types = await sdkTypes();
  try {
    const claude = Bun.which("claude");
    const census = claudeWireCensus(types.text);
    changed = settle("claude-wire.json", {
      source: { sdk: types.version, cli: claude === null ? "unknown" : version(await output([claude, "--version"])) },
      ...census,
      flags: claude === null ? [] : helpFlags(await output([claude, "--help"])),
    }) || changed;
  } finally {
    types.cleanup();
  }
}

if (only !== "claude") {
  const agy = Bun.which("agy");
  if (agy === null) {
    console.error("agy 를 찾지 못했습니다.");
    process.exit(2);
  }
  const binary = new Uint8Array(await Bun.file(realpathSync(agy)).arrayBuffer());
  const { rpc, hooks } = agyWireCensus(binary);
  if (rpc.length === 0) {
    console.error("agy 의 실행 파일에서 language server 의 서술자를 찾지 못했습니다 — 박힌 꼴이 바뀌었습니다(`coverage/census.ts`).");
    process.exit(2);
  }
  const source = { cli: version(await output([agy, "--version"])) };
  changed = settle("agy-wire.json", {
    source,
    hooks,
    flags: helpFlags(await output([agy, "--help"])),
    stdioFlags: helpFlags(await output([agy, "acp", "--help"])),
  }) || changed;
  changed = settle("agy-rpc.local.json", { source, rpc }) || changed;
}

if (changed && !write) {
  console.log("\n조사표와 다릅니다. `--write` 로 조사표를 갱신하고 기준표(`drivers/coverage/ledger.ts`)의 줄을 채우십시오.");
  process.exit(1);
}
console.log(write ? "\n조사표를 썼습니다." : "\n조사표와 같습니다.");
