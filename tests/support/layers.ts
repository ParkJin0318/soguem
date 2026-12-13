import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";

export interface LayerViolation {
  rule: string;
  from: string;
  to: string;
}

const SIDES = ["shared", "server", "client", "tools"] as const;
export const DRIVERS_PACKAGE = "@parkjin/agent-drivers";
const ROOTS = [...SIDES, "addons"] as const;
export const ADDON_JOINTS: readonly string[] = ["shared/catalog.ts", "server/app/modules.ts", "client/app/addons.ts", "tools/src/registry.ts"];
const ADDON_PARTS: Readonly<Record<string, string>> = {
  shared: "shared/addons", server: "server/feature/@addons", client: "client/feature/@addons", tools: "tools/addons",
};
type Side = (typeof SIDES)[number];
const RANK: Record<string, number> = { core: 1, feature: 2, app: 3, shell: 3, pwa: 3 };
const SERVER_CORE: readonly string[] = ["domain", "data", "engine"];
const SERVER_CORE_FLOOR: readonly string[] = ["domain", "data"];
const CLIENT_CORE_BASE: readonly string[] = ["designsystem", "data"];
const SPECIFIER = /(?:\bfrom|\bimport)\s+(["'])([^"'\n]+)\1|\bimport\(\s*(["'])([^"'\n]+)\3/g;

function walk(directory: string, out: string[] = []): string[] {
  for (const name of readdirSync(directory)) {
    if (name === "node_modules" || name === "dist" || name === "tests" || name === "scripts") continue;
    const path = join(directory, name);
    if (statSync(path).isDirectory()) walk(path, out);
    else if (/\.(ts|tsx)$/.test(name) && !/\.test\./.test(name) && !name.endsWith(".config.ts")) out.push(path);
  }
  return out;
}

type Runtime = "server" | "ui" | "shell" | "tools" | "pure";

interface Place {
  side: string;
  layer: string;
  part: string;
  runtime: Runtime;
}

function located(path: string): string {
  const [root = "", head = "", ...rest] = path.split("/");
  if (root !== "addons") return path;
  const part = ADDON_PARTS[head.replace(/\.tsx?$/, "")];
  return part === undefined ? path : [part, ...rest].join("/");
}

function place(raw: string): Place {
  const path = located(raw);
  const [side = "", layer = "", part = ""] = path.split("/");
  if (side === "shared") return { side, layer: "shared", part: layer, runtime: "pure" };
  if (side === "tools") return { side, layer: "tools", part: layer, runtime: "tools" };
  const runtime: Runtime = side === "server" ? "server" : layer === "shell" ? "shell" : "ui";
  return { side, layer, part: part.replace(/\.tsx?$/, ""), runtime };
}

function coreRank(side: string, part: string): number {
  if (side === "client") return CLIENT_CORE_BASE.includes(part) ? 0 : 1;
  const index = SERVER_CORE.indexOf(part);
  return index < 0 ? SERVER_CORE.length : index;
}

export function layerViolations(repoRoot: string): LayerViolation[] {
  const out: LayerViolation[] = [];
  for (const root of ROOTS) {
    for (const file of walk(join(repoRoot, root))) {
      const from = relative(repoRoot, file);
      const a = place(from);
      for (const match of readFileSync(file, "utf8").matchAll(SPECIFIER)) {
        const specifier = match[2] ?? match[4] ?? "";
        const fail = (rule: string, to = specifier) => out.push({ rule, from, to });
        if (!specifier.startsWith(".")) {
          if (specifier === DRIVERS_PACKAGE || specifier.startsWith(`${DRIVERS_PACKAGE}/`)) {
            const sub = specifier.slice(DRIVERS_PACKAGE.length);
            if (a.side === "shared") {
              if (!/^\/(protocol|locales)\//.test(sub)) fail("shared 는 drivers 의 계약(protocol)과 카탈로그만 본다");
            } else if (a.side !== "server") fail("drivers 는 서버와 shared 만 부른다");
            else if (sub !== "") fail("서버는 drivers 를 입구로만 가져온다 — 계약은 shared 를 거친다");
            else if (a.layer === "core" && SERVER_CORE_FLOOR.includes(a.part)) fail(`server/core/${a.part} 는 drivers 를 보지 않는다`);
            continue;
          }
          if (a.runtime === "pure" && specifier !== "zod") fail("shared 는 zod 와 drivers 의 계약 밖의 패키지를 가져오지 않는다");
          continue;
        }
        if (/\.(css|json)$/.test(specifier)) continue;
        const to = relative(repoRoot, resolve(dirname(file), specifier));
        const b = place(to);
        if (to.startsWith("addons/") && !from.startsWith("addons/") && !ADDON_JOINTS.includes(from)) {
          fail("애드온은 이음 자리에서만 싣는다", to);
          continue;
        }
        if (!(SIDES as readonly string[]).includes(b.side)) { fail("층 폴더 밖을 본다", to); continue; }
        if (b.side === "shared") continue;
        if (a.side === "shared") { fail("shared 는 shared 만 본다", to); continue; }
        if (b.side === "tools") {
          if (a.side !== "tools" && a.side !== "server") fail("tools 는 서버만 부른다", to);
          continue;
        }
        if (a.side === "tools") { fail("tools 는 tools 와 shared 만 본다", to); continue; }
        if (a.side !== b.side) { fail(`${a.side} 가 ${b.side as Side} 를 본다`, to); continue; }
        const ra = RANK[a.layer], rb = RANK[b.layer];
        if (ra === undefined || rb === undefined) { fail("층 폴더 밖을 본다", to); continue; }
        if (a.runtime !== b.runtime) { fail(`${a.runtime} 코드가 ${b.runtime} 코드를 본다`, to); continue; }
        if (rb > ra) { fail(`${a.side}/${a.layer} 가 위 층 ${b.layer} 를 본다`, to); continue; }
        if (ra === 3 && rb === 3 && a.layer !== b.layer) { fail(`${a.side}/${a.layer} 가 ${b.layer} 를 본다 — 앱 층끼리는 서로 모른다`, to); continue; }
        if (a.layer === "feature" && b.layer === "feature" && a.part !== b.part) {
          fail(`feature ${a.part} 가 feature ${b.part} 를 본다`, to);
        } else if (a.layer === "core" && b.layer === "core" && a.part !== b.part) {
          const x = coreRank(a.side, a.part), y = coreRank(b.side, b.part);
          if (y > x || (a.side === "client" && x === 0 && y === 0)) fail(`${a.side}/core/${a.part} 가 core/${b.part} 를 본다`, to);
        }
      }
    }
  }
  return out;
}

export function describeViolations(violations: readonly LayerViolation[]): string {
  return violations.map((violation) => `${violation.rule}: ${violation.from} → ${violation.to}`).join("\n");
}
