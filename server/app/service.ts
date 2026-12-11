import { createHash } from "node:crypto";
import { chmodSync, cpSync, existsSync, mkdirSync, readFileSync, readdirSync, readlinkSync, renameSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { ShellProcessRunner, succeeded, type ProcessRunning } from "../core/data/process-runner.ts";
import { serverCliPath, serverLabel, serverLogPath, serverRuntimeDirectory } from "../core/data/paths.ts";
import { SERVER_APP, SERVER_BUILD_STAMP, parseBuildStamp, serverAppExecutable } from "../../shared/protocol/server.ts";
import { findPostgres, installPostgres, type PostgresDistribution } from "../core/data/postgres/distribution.ts";
import { BUNDLED_PACKS } from "../core/session/packs.ts";
import { errorMessage, shellQuote } from "../../shared/strings.ts";

export type RuntimeSource =
  | { kind: "bundle"; resources: string }
  | { kind: "repo"; root: string; bun: string };

export interface ServiceSpec {
  label: string;
  program: string[];
  environment: Record<string, string>;
  home: string;
  log: string;
}

export interface ServiceSeams {
  runner: ProcessRunning;
  uid: number;
  launchAgents: string;
  findPostgres?: (home: string) => PostgresDistribution | undefined;
  buildPostgres?: (script: string) => number;
  sleep?: (ms: number) => Promise<void>;
}

function realSeams(): ServiceSeams {
  return { runner: new ShellProcessRunner(), uid: process.getuid?.() ?? 501, launchAgents: join(homedir(), "Library", "LaunchAgents") };
}

export function runtimeBuild(mainScript: string): string {
  return stampedBuild(mainScript) ?? createHash("sha256").update(readFileSync(mainScript)).digest("hex").slice(0, 12);
}

function stampedBuild(mainScript: string): string | undefined {
  try {
    return parseBuildStamp(readFileSync(join(dirname(mainScript), SERVER_BUILD_STAMP), "utf8"));
  } catch {
    return undefined;
  }
}

function xml(text: string): string {
  return text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll("\"", "&quot;");
}

export function plistText(spec: ServiceSpec): string {
  const strings = (values: string[]) => values.map((value) => `\t\t<string>${xml(value)}</string>`).join("\n");
  const env = Object.entries(spec.environment).sort(([a], [b]) => a.localeCompare(b))
    .map(([key, value]) => `\t\t<key>${xml(key)}</key>\n\t\t<string>${xml(value)}</string>`).join("\n");
  return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
\t<key>Label</key>
\t<string>${xml(spec.label)}</string>
\t<key>ProgramArguments</key>
\t<array>
${strings(spec.program)}
\t</array>
\t<key>EnvironmentVariables</key>
\t<dict>
${env}
\t</dict>
\t<key>WorkingDirectory</key>
\t<string>${xml(spec.home)}</string>
\t<key>RunAtLoad</key>
\t<true/>
\t<key>KeepAlive</key>
\t<dict>
\t\t<key>SuccessfulExit</key>
\t\t<false/>
\t</dict>
\t<key>ThrottleInterval</key>
\t<integer>2</integer>
\t<key>ProcessType</key>
\t<string>Interactive</string>
\t<key>StandardOutPath</key>
\t<string>${xml(spec.log)}</string>
\t<key>StandardErrorPath</key>
\t<string>${xml(spec.log)}</string>
</dict>
</plist>
`;
}

export function plistEnvironmentValue(text: string, key: string): string | undefined {
  const at = text.indexOf(`<key>${xml(key)}</key>`);
  if (at < 0) return undefined;
  const match = /<string>([^<]*)<\/string>/.exec(text.slice(at));
  if (match === null) return undefined;
  return match[1]!.replaceAll("&quot;", "\"").replaceAll("&gt;", ">").replaceAll("&lt;", "<").replaceAll("&amp;", "&");
}

const RUNTIME_BIN = "bin";

function runtimeApp(home: string): string {
  return join(serverRuntimeDirectory(home), RUNTIME_BIN, SERVER_APP.bundle);
}

export function runtimeExecutable(home: string): string {
  return serverAppExecutable(runtimeApp(home));
}

function legacyRuntimeBun(home: string): string {
  return join(serverRuntimeDirectory(home), RUNTIME_BIN, "bun");
}

function installServerApp(from: string, home: string): void {
  if (!existsSync(serverAppExecutable(from))) throw new Error(`번들에 서버 앱이 없습니다: ${from}`);
  const target = runtimeApp(home);
  if (sameTree(from, target)) return;
  mkdirSync(dirname(target), { recursive: true });
  const staging = `${target}.${process.pid}`;
  const retired = `${target}.${process.pid}.old`;
  rmSync(staging, { recursive: true, force: true });
  cpSync(from, staging, { recursive: true });
  if (existsSync(target)) renameSync(target, retired);
  renameSync(staging, target);
  for (const name of readdirSync(dirname(target))) {
    if (name.startsWith(`${SERVER_APP.bundle}.`)) rmSync(join(dirname(target), name), { recursive: true, force: true });
  }
}

function sameTree(a: string, b: string): boolean {
  if (!existsSync(b)) return false;
  const left = readdirSync(a, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile());
  const right = readdirSync(b, { recursive: true, withFileTypes: true }).filter((entry) => entry.isFile());
  if (left.length !== right.length) return false;
  return left.every((entry) => {
    const relative = join(entry.parentPath.slice(a.length), entry.name);
    return sameContent(join(a, relative), join(b, relative));
  });
}

function sameContent(a: string, b: string): boolean {
  if (!existsSync(b) || statSync(a).size !== statSync(b).size) return false;
  return readFileSync(a).equals(readFileSync(b));
}

export function installRuntime(resources: string, home: string): { build: string; directory: string } {
  const main = join(resources, "server", "main.js");
  if (!existsSync(main)) throw new Error(`번들에 서버가 없습니다: ${main}`);
  const build = runtimeBuild(main);
  const root = serverRuntimeDirectory(home);
  const directory = join(root, build);
  installServerApp(join(resources, RUNTIME_BIN, SERVER_APP.bundle), home);
  if (!existsSync(join(directory, "main.js"))) {
    const staging = `${directory}.tmp`;
    rmSync(staging, { recursive: true, force: true });
    mkdirSync(join(staging, "bin"), { recursive: true });
    const helper = join(resources, "bin", "meeting-audio");
    if (existsSync(helper)) cpSync(helper, join(staging, "bin", "meeting-audio"));
    cpSync(main, join(staging, "main.js"));
    const stamp = join(resources, "server", SERVER_BUILD_STAMP);
    if (existsSync(stamp)) cpSync(stamp, join(staging, SERVER_BUILD_STAMP));
    const cli = join(resources, BUNDLED_CLI);
    if (existsSync(cli)) cpSync(cli, join(staging, BUNDLED_CLI));
    const packs = join(resources, BUNDLED_PACKS);
    if (existsSync(packs)) cpSync(packs, join(staging, BUNDLED_PACKS), { recursive: true });
    for (const part of ["meeting", "knowledge", "learning"]) {
      const from = join(resources, part, "resources");
      if (existsSync(from)) cpSync(from, join(staging, part, "resources"), { recursive: true });
    }
    const pwa = join(resources, "pwa");
    if (existsSync(pwa)) cpSync(pwa, join(staging, "pwa"), { recursive: true });
    const info = join(resources, "build.json");
    if (existsSync(info)) cpSync(info, join(staging, "build.json"));
    writeFileSync(join(staging, "bundle.json"), JSON.stringify({ app: dirname(dirname(resources)) }));
    renameSync(staging, directory);
  }
  installPostgres(join(resources, "postgres"), home);
  const current = join(root, "current");
  const previous = readLink(current);
  if (previous !== build) {
    const temporary = `${current}.${process.pid}`;
    rmSync(temporary, { force: true });
    symlinkSync(build, temporary);
    renameSync(temporary, current);
  }
  for (const name of readdirSync(root)) {
    if (name === "current" || name === RUNTIME_BIN || name === build || name === previous) continue;
    rmSync(join(root, name), { recursive: true, force: true });
  }
  return { build, directory };
}

const BUNDLED_CLI = join("cli", "soguem.js");

export function cliLauncherText(home: string, source: RuntimeSource): string {
  const lines = [
    "#!/bin/sh",
    "# soguem CLI — soguem 서버가 제 실행본과 함께 깐다(server/app/service.ts). 서버를 세울 때마다 다시 쓰니 고쳐 쓰지 않는다.",
    `home=${shellQuote(home)}`,
    'export SOGUEM_CLI_APP_HOME="${SOGUEM_CLI_APP_HOME:-$home}"',
  ];
  if (source.kind === "bundle") {
    const cli = join(serverRuntimeDirectory(home), "current", BUNDLED_CLI);
    lines.push(
      `cli=${shellQuote(cli)}`,
      'if [ ! -f "$cli" ]; then',
      '  echo "error: 이 서버 실행본에는 soguem CLI 가 없습니다 ($cli)" >&2',
      '  echo "hint:  soguem 앱을 다시 설치해 주십시오 — CLI 를 싣기 전에 지은 빌드입니다" >&2',
      "  exit 127",
      "fi",
      `exec ${shellQuote(runtimeExecutable(home))} "$cli" "$@"`,
    );
  } else {
    lines.push(`exec ${shellQuote(source.bun)} ${shellQuote(join(source.root, "tools", "src", "cli.ts"))} "$@"`);
  }
  return `${lines.join("\n")}\n`;
}

export function installCliLauncher(home: string, source: RuntimeSource): string {
  const target = serverCliPath(home);
  const text = cliLauncherText(home, source);
  if (existsSync(target) && readFileSync(target, "utf8") === text) return target;
  mkdirSync(dirname(target), { recursive: true });
  const staging = `${target}.${process.pid}`;
  writeFileSync(staging, text, { mode: 0o755 });
  chmodSync(staging, 0o755);
  renameSync(staging, target);
  return target;
}

function readLink(path: string): string | undefined {
  try {
    return readlinkSync(path);
  } catch {
    return undefined;
  }
}

export interface EnsureOptions {
  home: string;
  source: RuntimeSource;
  clientRequirement?: string;
  fresh?: boolean;
}

export interface EnsureResult {
  label: string;
  plist: string;
  build?: string;
  reloaded: boolean;
}

export function serviceSpec(options: EnsureOptions, requirement: string | undefined): ServiceSpec {
  const { home, source } = options;
  const environment: Record<string, string> = { SOGUEM_HOME: home };
  let program: string[];
  if (source.kind === "bundle") {
    const current = join(serverRuntimeDirectory(home), "current");
    program = [runtimeExecutable(home), join(current, "main.js")];
    environment.MEETING_RESOURCES = join(current, "meeting", "resources");
    environment.KNOWLEDGE_RESOURCES = join(current, "knowledge", "resources");
    environment.LEARNING_RESOURCES = join(current, "learning", "resources");
    environment.PWA_RESOURCES = join(current, "pwa");
    environment.MEETING_AUDIO_HELPER = join(current, "bin", "meeting-audio");
  } else {
    program = [source.bun, "run", join(source.root, "server", "app", "main.ts")];
  }
  if (requirement !== undefined && requirement !== "") environment.SOGUEM_CLIENT_REQUIREMENT = requirement;
  return { label: serverLabel(home), program, environment, home, log: serverLogPath(home) };
}

export async function ensureService(options: EnsureOptions, seams: ServiceSeams = realSeams()): Promise<EnsureResult> {
  const build = options.source.kind === "bundle" ? installRuntime(options.source.resources, options.home).build : undefined;
  if (options.source.kind === "repo") ensureRepoPostgres(options.source.root, options.home, seams);
  installCliLauncher(options.home, options.source);
  const label = serverLabel(options.home);
  const plist = join(seams.launchAgents, `${label}.plist`);
  const previous = existsSync(plist) ? readFileSync(plist, "utf8") : undefined;
  const requirement = options.clientRequirement ?? (previous === undefined ? undefined : plistEnvironmentValue(previous, "SOGUEM_CLIENT_REQUIREMENT"));
  const spec = serviceSpec(options, requirement);
  const text = plistText(spec);
  mkdirSync(dirname(spec.log), { recursive: true });
  mkdirSync(seams.launchAgents, { recursive: true });
  const domain = `gui/${seams.uid}`;
  const loaded = await isLoaded(seams, `${domain}/${label}`);
  let reloaded = false;
  if (text !== previous || !loaded) {
    writeFileSync(plist, text);
    if (loaded) await bootoutAndWait(seams, `${domain}/${label}`);
    await bootstrap(seams, domain, plist);
    reloaded = true;
  } else if (options.fresh) {
    await seams.runner.run("/bin/launchctl", ["kickstart", "-k", `${domain}/${label}`], { timeout: 30 });
  } else {
    await seams.runner.run("/bin/launchctl", ["kickstart", `${domain}/${label}`], { timeout: 30 });
  }
  if (options.source.kind === "bundle") rmSync(legacyRuntimeBun(options.home), { force: true });
  return { label, plist, ...(build === undefined ? {} : { build }), reloaded };
}

const UNLOAD_POLL_MS = 200;
const UNLOAD_WAIT_MS = 30_000;
const BOOTSTRAP_ATTEMPTS = 6;
const BOOTSTRAP_RETRY_MS = 500;
const BOOTSTRAP_EIO = 5;

async function isLoaded(seams: ServiceSeams, target: string): Promise<boolean> {
  return succeeded(await seams.runner.run("/bin/launchctl", ["print", target], { timeout: 10 }));
}

function pause(seams: ServiceSeams, ms: number): Promise<void> {
  return seams.sleep ? seams.sleep(ms) : new Promise((resolve) => setTimeout(resolve, ms));
}

async function bootoutAndWait(seams: ServiceSeams, target: string): Promise<void> {
  await seams.runner.run("/bin/launchctl", ["bootout", target], { timeout: 30 });
  for (let waited = 0; waited < UNLOAD_WAIT_MS; waited += UNLOAD_POLL_MS) {
    if (!(await isLoaded(seams, target))) return;
    await pause(seams, UNLOAD_POLL_MS);
  }
}

async function bootstrap(seams: ServiceSeams, domain: string, plist: string): Promise<void> {
  for (let attempt = 1; ; attempt += 1) {
    const result = await seams.runner.run("/bin/launchctl", ["bootstrap", domain, plist], { timeout: 30 });
    if (succeeded(result)) return;
    if (result.exitCode !== BOOTSTRAP_EIO || attempt >= BOOTSTRAP_ATTEMPTS) {
      throw new Error(`서버 에이전트를 싣지 못했습니다: ${result.stderr.trim() || `종료 코드 ${result.exitCode}`}`);
    }
    await pause(seams, BOOTSTRAP_RETRY_MS);
  }
}

function ensureRepoPostgres(root: string, home: string, seams: ServiceSeams): void {
  const find = seams.findPostgres ?? ((at: string) => findPostgres(at));
  if (find(home) !== undefined) return;
  const script = join(root, "scripts", "build-postgres.sh");
  const build = seams.buildPostgres ?? ((path: string) => Bun.spawnSync(["/bin/bash", path], { stdin: "ignore", stdout: 2, stderr: "inherit" }).exitCode ?? 1);
  const result = build(script);
  if (result !== 0 || find(home) === undefined) throw new Error(`PostgreSQL 실행본을 짓지 못했습니다(${script}, 종료 ${result})`);
}

export async function removeService(home: string, seams: ServiceSeams = realSeams()): Promise<void> {
  const label = serverLabel(home);
  await bootoutAndWait(seams, `gui/${seams.uid}/${label}`);
  rmSync(join(seams.launchAgents, `${label}.plist`), { force: true });
}

export async function runServiceCommand(args: string[], home: string): Promise<number> {
  const [command, ...rest] = args;
  const flag = (name: string) => {
    const at = rest.indexOf(name);
    return at < 0 ? undefined : rest[at + 1];
  };
  try {
    switch (command) {
      case "ensure": {
        const bundle = flag("--from-bundle");
        const repo = flag("--from-repo");
        const source: RuntimeSource | undefined = bundle !== undefined ? { kind: "bundle", resources: bundle }
          : repo !== undefined ? { kind: "repo", root: repo, bun: process.execPath } : undefined;
        if (source === undefined) throw new Error("--from-bundle <Resources> 나 --from-repo <레포> 가 필요합니다");
        const requirement = flag("--client-requirement");
        const result = await ensureService({
          home, source, ...(requirement === undefined ? {} : { clientRequirement: requirement }), fresh: rest.includes("--fresh"),
        });
        console.log(JSON.stringify(result));
        return 0;
      }
      case "remove":
        await removeService(home);
        console.log(JSON.stringify({ removed: serverLabel(home) }));
        return 0;
      default:
        throw new Error(`모르는 명령입니다: service ${command ?? ""} — ensure·remove`);
    }
  } catch (error) {
    console.log(JSON.stringify({ error: errorMessage(error) }));
    return 1;
  }
}
