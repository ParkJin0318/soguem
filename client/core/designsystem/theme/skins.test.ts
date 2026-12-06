import { describe, expect, test } from "bun:test";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const tokensCSS = readFileSync(join(import.meta.dir, "tokens.css"), "utf8");
const skinsCSS = readFileSync(join(import.meta.dir, "skins.css"), "utf8");

function declarations(body: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [, name, value] of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) out[name!] = value!.trim();
  return out;
}

const theme = declarations(/@theme static\s*\{([\s\S]*?)\n\}/.exec(tokensCSS)?.[1] ?? "");
const skins = new Map([...skinsCSS.matchAll(/\[data-skin="([a-z]+)"\]\s*\{([^}]*)\}/g)].map(([, id, body]) => [id!, declarations(body!)]));

const SKINNED = Object.keys(theme).filter((name) => (name.startsWith("--color-") && name !== "--color-*") || name === "--shadow-menu" || name === "--shadow-modal" || name === "--shadow-float");

interface RGBA { r: number; g: number; b: number; a: number }

function hex(value: string): RGBA | null {
  const text = value.trim().replace(/^#/, "");
  if (!/^[0-9a-f]{3,8}$/i.test(text)) return null;
  const full = text.length <= 4 ? [...text].map((c) => c + c).join("") : text;
  const at = (i: number) => parseInt(full.slice(i, i + 2), 16);
  return { r: at(0), g: at(2), b: at(4), a: full.length === 8 ? at(6) / 255 : 1 };
}

function flatten(fg: RGBA, bg: RGBA): RGBA {
  return { r: fg.r * fg.a + bg.r * (1 - fg.a), g: fg.g * fg.a + bg.g * (1 - fg.a), b: fg.b * fg.a + bg.b * (1 - fg.a), a: 1 };
}

function luminance({ r, g, b }: RGBA): number {
  const channel = (v: number) => {
    const s = v / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

function ratio(fg: RGBA, bg: RGBA): number {
  const [hi, lo] = [luminance(flatten(fg, bg)), luminance(bg)].sort((a, b) => b - a) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

const SURFACES = ["--color-app", "--color-panel", "--color-raised", "--color-raised-hover", "--color-card", "--color-inset", "--color-composer", "--color-menu"];
const PAIRS: [string, string, number][] = [
  ...SURFACES.map((s) => ["--color-ink", s, 4.5] as [string, string, number]),
  ...SURFACES.map((s) => ["--color-ink-secondary", s, 4.5] as [string, string, number]),
  ...SURFACES.map((s) => ["--color-ink-tertiary", s, 4.5] as [string, string, number]),
  ["--color-bubble-user-ink", "--color-bubble-user", 4.5],
  ["--color-accent-ink", "--color-accent", 4.5],
  ["--color-danger-ink", "--color-danger", 4.5],
  ["--color-success-ink", "--color-success", 4.5],
  ["--color-warning-ink", "--color-warning", 4.5],
  ["--color-info-ink", "--color-info", 4.5],
  ["--color-accent-text", "--color-app", 4.5],
  ["--color-accent-text", "--color-panel", 4.5],
  ["--color-accent-text", "--color-card", 4.5],
  ...["danger", "success", "warning", "info"].flatMap((s) => [
    [`--color-${s}`, "--color-app", 4.5], [`--color-${s}`, "--color-card", 4.5], [`--color-${s}`, "--color-menu", 4.5],
    [`--color-${s}`, `--color-${s}-muted`, 4.5],
  ] as [string, string, number][]),
  ["--color-hairline", "--color-app", 1.5],
  ["--color-accent", "--color-app", 3],
  ["--color-scrollbar", "--color-app", 1.5],
  ...["--color-app", "--color-panel", "--color-card", "--color-inset", "--color-raised", "--color-control"].map((s) => ["--color-focus", s, 3] as [string, string, number]),
  ["--color-control", "--color-card", 1.06],
  ["--color-control", "--color-panel", 1.06],
  ["--color-control", "--color-app", 1.04],
  ["--color-raised-hover", "--color-card", 1.04],
  ["--color-inset", "--color-card", 1.04],
  ["--color-card", "--color-app", 1.04],
  ["--color-panel", "--color-app", 1.03],
];

const UNDER_SELECTED = ["--color-app", "--color-panel", "--color-card", "--color-inset", "--color-control", "--color-menu", "--color-composer"];
const UNDER_ROWS = ["--color-app", "--color-panel", "--color-card", "--color-menu", "--color-composer"];
const SELECTED_MIN = 1.15;

describe("skin", () => {
  test("기준 skin 둘이 있다", () => {
    expect([...skins.keys()].sort()).toEqual(["daylight", "midnight"]);
  });

  for (const [id, tokens] of skins) {
    test(`${id} 가 모든 토큰을 적는다`, () => {
      expect(SKINNED.filter((name) => tokens[name] === undefined)).toEqual([]);
      const identities = Object.keys(skins.get("daylight")!).filter((name) => name.startsWith("--identity-"));
      expect(identities.filter((name) => tokens[name] === undefined)).toEqual([]);
    });

    test(`${id} 의 글자와 면이 대비를 넘긴다`, () => {
      const card = hex(tokens["--color-card"]!)!;
      const failing = PAIRS.flatMap(([fgName, bgName, min]) => {
        const fg = hex(tokens[fgName] ?? "");
        const raw = hex(tokens[bgName] ?? "");
        if (fg === null || raw === null) return [`${fgName} on ${bgName}: 값을 읽지 못했다`];
        const bg = raw.a === 1 ? raw : flatten(raw, card);
        const measured = ratio(fg, bg);
        return measured + 1e-9 >= min ? [] : [`${fgName} on ${bgName}: ${measured.toFixed(2)} < ${min}`];
      });
      expect(failing).toEqual([]);
    });

    test(`${id} 의 고름이 놓이는 모든 면 위에서 보인다`, () => {
      const raised = hex(tokens["--color-raised"]!)!;
      const hover = hex(tokens["--color-raised-hover"]!)!;
      const failing = UNDER_SELECTED.flatMap((name) => {
        const surface = hex(tokens[name]!)!;
        const [rest, over] = [ratio(raised, surface), ratio(hover, surface)];
        return [
          ...(rest + 1e-9 >= SELECTED_MIN ? [] : [`--color-raised on ${name}: ${rest.toFixed(2)} < ${SELECTED_MIN}`]),
          ...(over > rest ? [] : [`--color-raised-hover on ${name}: ${over.toFixed(2)} <= ${rest.toFixed(2)}`]),
        ];
      });
      expect(failing).toEqual([]);
    });

    test(`${id} 의 고른 행 위 글자가 행이 놓이는 모든 면 위에서 읽힌다`, () => {
      const failing = UNDER_ROWS.flatMap((name) => ["--color-raised", "--color-raised-hover"].flatMap((fillName) => {
        const fill = flatten(hex(tokens[fillName]!)!, hex(tokens[name]!)!);
        return ["--color-ink", "--color-ink-secondary", "--color-ink-tertiary"].flatMap((inkName) => {
          const measured = ratio(hex(tokens[inkName]!)!, fill);
          return measured + 1e-9 >= 4.5 ? [] : [`${inkName} on ${fillName} on ${name}: ${measured.toFixed(2)} < 4.5`];
        });
      }));
      expect(failing).toEqual([]);
    });

    test(`${id} 의 갈래 색이 카드 위에서 읽힌다`, () => {
      const card = hex(tokens["--color-card"]!)!;
      const failing = Object.entries(tokens).filter(([name]) => name.startsWith("--identity-")).flatMap(([name, value]) => {
        const measured = ratio(hex(value)!, card);
        return measured >= 3 ? [] : [`${name}: ${measured.toFixed(2)}`];
      });
      expect(failing).toEqual([]);
    });
  }

  test("글자 단계의 이름이 색 토큰의 이름과 겹치지 않는다", () => {
    const sizes = Object.keys(theme).filter((name) => /^--text-[a-z]+$/.test(name)).map((name) => name.slice("--text-".length));
    expect(sizes.filter((name) => theme[`--color-${name}`] !== undefined)).toEqual([]);
  });

  test("화면이 `ring-inset` 을 쓰지 않는다", () => {
    const client = join(import.meta.dir, "..", "..", "..");
    const walk = (folder: string): string[] => readdirSync(folder, { withFileTypes: true }).flatMap((entry) => {
      if (entry.isDirectory()) return ["node_modules", "dist", "vendor"].includes(entry.name) ? [] : walk(join(folder, entry.name));
      return /\.(tsx?|css)$/.test(entry.name) ? [join(folder, entry.name)] : [];
    });
    expect(walk(client).filter((path) => !path.endsWith("skins.test.ts") && /\bring-inset\b/.test(readFileSync(path, "utf8"))).map((path) => path.slice(client.length + 1))).toEqual([]);
  });

  test("기본값(@theme)이 Daylight 와 같다 — skin 을 걸기 전에 그려도 같은 색이다", () => {
    const daylight = skins.get("daylight")!;
    expect(SKINNED.filter((name) => theme[name] !== daylight[name])).toEqual([]);
  });

  test("번들의 강조색이 skin 의 강조색과 같다", () => {
    const path = join(import.meta.dir, "..", "..", "..", "shell", "resources", "Assets.xcassets", "AccentColor.colorset", "Contents.json");
    const set = JSON.parse(readFileSync(path, "utf8")) as {
      colors: { appearances?: { appearance: string; value: string }[]; color: { components: Record<"red" | "green" | "blue", string> } }[];
    };
    const bundled = Object.fromEntries(set.colors.map((entry) => {
      const { red, green, blue } = entry.color.components;
      const dark = entry.appearances?.some((a) => a.appearance === "luminosity" && a.value === "dark") ?? false;
      return [dark ? "midnight" : "daylight", `#${[red, green, blue].map((c) => Number(c).toString(16).padStart(2, "0")).join("")}`];
    }));
    expect(bundled).toEqual({ daylight: skins.get("daylight")!["--color-accent"]!, midnight: skins.get("midnight")!["--color-accent"]! });
  });
});
