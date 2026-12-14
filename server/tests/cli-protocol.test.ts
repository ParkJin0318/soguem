import { describe, expect, test } from "bun:test";
import { createHash } from "node:crypto";
import { readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { CLI_PROTOCOL } from "../../shared/protocol/daemon.ts";
import { gatewayOn } from "../core/gateway/gateway.ts";
import { GATEWAY_NAMESPACES } from "../core/gateway/module.ts";
import type { AppHost } from "../core/host/host.ts";

const FINGERPRINTS: Record<number, string> = {
  1: "5a61e9d1fc300b21",
  2: "62c11b58ca6c0857",
  3: "bd89ec30c138987a",
  4: "38ad314a247bd7a0",
  5: "38ad314a247bd7a0",
  6: "24f43dbc919278ff",
  7: "24f43dbc919278ff",
  8: "b0f6885d3c9ba363",
  9: "f81f4ec5ad5454b2",
  10: "f81f4ec5ad5454b2",
  11: "7d0a8beaf9723ad2",
  12: "775be1928dcda855",
  13: "775be1928dcda855",
  14: "775be1928dcda855",
  15: "f2ee690536918d38",
  16: "d8da678f18652948",
  17: "0bd14f7bdce681fe",
  18: "1f456de04fb07f1b",
  19: "6921c3c8362235c4",
  20: "c748fdac2db19965",
};

const app = resolve(import.meta.dir, "..", "..", "tools", "src", "app");

async function operations(): Promise<string[]> {
  const files = [join(app, "protocol.ts"), ...readdirSync(join(app, "gateway")).filter((name) => name.endsWith(".ts")).map((name) => join(app, "gateway", name))];
  const names = new Set<string>();
  for (const file of files) {
    const module = (await import(file)) as Record<string, unknown>;
    for (const [key, value] of Object.entries(module)) {
      if (!key.endsWith("_OPERATIONS") || typeof value !== "object" || value === null) continue;
      for (const name of Object.values(value)) if (typeof name === "string") names.add(name);
    }
  }
  return [...names].sort();
}

describe("CLI 계약 판", () => {
  test("연산 이름이 바뀌면 CLI_PROTOCOL 을 올리고 그 판의 지문을 더한다", async () => {
    const fingerprint = createHash("sha256").update((await operations()).join("\n")).digest("hex").slice(0, 16);
    expect({ protocol: CLI_PROTOCOL, fingerprint: FINGERPRINTS[CLI_PROTOCOL] }).toEqual({ protocol: CLI_PROTOCOL, fingerprint });
  });

  test("게이트웨이가 꽂는 연산은 전부 계약 파일에 이름이 있다 — 지문이 빠뜨리는 연산이 없다", async () => {
    const registered: string[] = [];
    const gateway = gatewayOn({ cli: (name) => void registered.push(name) });
    for (const register of GATEWAY_NAMESPACES) register(gateway, {} as AppHost);
    const names = new Set(await operations());
    expect(registered.length).toBeGreaterThan(5);
    expect(registered.filter((name) => !names.has(name))).toEqual([]);
    expect(names.has("wiki.check")).toBe(true);
  });
});
