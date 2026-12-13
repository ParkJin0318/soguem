import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { TRANSLATED_LOCALES, type TranslatedLocale } from "../shared/i18n.ts";
import { CATALOG_PARTS, type CatalogPart } from "../shared/locales/index.ts";
import { bracesBalanced, hasHangul, messageCalls, placeholderNames, sourceFiles, type MessageCall } from "./support/i18n-scan.ts";

const ROOT = join(import.meta.dir, "..");

// 파일이 도는 곳이 그 파일의 t 가 찾을 수 있는 카탈로그를 정한다.
function partsOf(file: string): readonly CatalogPart[] {
  if (file.startsWith("client/shell/")) return [];
  if (file.startsWith("shared/") || file === "addons/shared.ts") return ["shared"];
  if (file.startsWith("client/") || file === "addons/client.tsx") return ["shared", "ui"];
  return ["shared", "server"];
}

const calls: MessageCall[] = sourceFiles(ROOT, ["shared", "client", "server", "addons"])
  .flatMap((path) => messageCalls(ROOT, path));

const catalogs = new Map<TranslatedLocale, Map<CatalogPart, Record<string, string>>>(
  TRANSLATED_LOCALES.map((locale) => [locale, new Map(CATALOG_PARTS.map((part) => [
    part, JSON.parse(readFileSync(join(ROOT, "shared/locales", locale, `${part}.json`), "utf8")) as Record<string, string>,
  ]))]),
);
const driverCatalogs = new Map<TranslatedLocale, Record<string, string>>(TRANSLATED_LOCALES.map((locale) => [
  locale, JSON.parse(readFileSync(require.resolve(`@parkjin/agent-drivers/locales/${locale}.json`), "utf8")) as Record<string, string>,
]));

function translation(locale: TranslatedLocale, call: MessageCall): string | undefined {
  for (const part of partsOf(call.file)) {
    const value = catalogs.get(locale)?.get(part)?.[call.key!];
    if (value !== undefined) return value;
  }
  return undefined;
}

const where = (call: MessageCall) => `${call.file}: ${call.snippet}`;

describe("화면 글 — t 는 영어 원문을 열쇠로 카탈로그에서 글을 찾는다", () => {
  test("검사가 소스의 t 호출을 찾는다", () => {
    expect(calls.length).toBeGreaterThan(1000);
  });

  test("t 의 첫 인자는 글자 그대로의 영어 문장이거나 { message, context } 다", () => {
    const bad = calls.filter((call) => call.key === undefined || call.message === "" || hasHangul(call.key)).map(where);
    expect(bad).toEqual([]);
  });

  test("t 에 넘기는 값에 한국어 글이 없다(언어마다 다른 글은 카탈로그에 둔다)", () => {
    expect(calls.filter((call) => hasHangul(call.source)).map(where)).toEqual([]);
  });

  test("Electron 메인 프로세스는 카탈로그를 불러오지 않으니 t 를 부르지 않는다", () => {
    expect(calls.filter((call) => partsOf(call.file).length === 0).map(where)).toEqual([]);
  });

  test("서버·공용 코드는 모듈 최상위에서 t 를 부르지 않는다", () => {
    const bad = calls.filter((call) => call.topLevel && !partsOf(call.file).includes("ui")).map(where);
    expect(bad).toEqual([]);
  });

  test("영어 원문의 자리표시자는 호출이 모두 넘긴다", () => {
    const bad = calls
      .filter((call) => call.message !== undefined && call.params !== undefined)
      .filter((call) => [...placeholderNames(call.message!)].some((name) => !call.params!.has(name)))
      .map(where);
    expect(bad).toEqual([]);
  });
});

describe.each(TRANSLATED_LOCALES)("카탈로그 %s", (locale) => {
  const parts = catalogs.get(locale)!;

  test("소스의 모든 문장이 그 파일이 쓰는 카탈로그에 있다", () => {
    const missing = calls.filter((call) => call.key !== undefined && partsOf(call.file).length > 0 && translation(locale, call) === undefined);
    expect(missing.map(where)).toEqual([]);
  });

  test("번역 글의 자리표시자는 호출이 넘기는 값 안에 있다", () => {
    const bad = calls.flatMap((call) => {
      if (call.key === undefined || call.params === undefined) return [];
      const text = translation(locale, call);
      if (text === undefined) return [];
      const unknown = [...placeholderNames(text)].filter((name) => !call.params!.has(name));
      return unknown.length === 0 ? [] : [`${where(call)} -> {${unknown.join("}, {")}}`];
    });
    expect(bad).toEqual([]);
  });

  test("쓰지 않는 문장이 카탈로그에 남지 않는다", () => {
    const used = new Map<CatalogPart, Set<string>>(CATALOG_PARTS.map((part) => [part, new Set()]));
    for (const call of calls) {
      if (call.key === undefined) continue;
      for (const part of partsOf(call.file)) used.get(part)!.add(call.key);
    }
    const unused = CATALOG_PARTS.flatMap((part) => Object.keys(parts.get(part)!).filter((key) => !used.get(part)!.has(key)).map((key) => `${part}: ${key}`));
    expect(unused).toEqual([]);
  });

  test("같은 열쇠가 카탈로그마다 다른 글이 되지 않는다", () => {
    const shared = parts.get("shared")!;
    const ui = parts.get("ui")!;
    const server = parts.get("server")!;
    const drivers = driverCatalogs.get(locale)!;
    const clashes = [
      ...Object.keys(shared).filter((key) => key in ui || key in server).map((key) => `shared 와 겹침: ${key}`),
      ...Object.keys(ui).filter((key) => key in server && ui[key] !== server[key]).map((key) => `ui·server 가 다름: ${key}`),
      ...Object.keys(drivers).filter((key) => [shared, ui, server].some((catalog) => key in catalog && catalog[key] !== drivers[key]))
        .map((key) => `드라이버 카탈로그와 다름: ${key}`),
    ];
    expect(clashes).toEqual([]);
  });

  test("번역 글은 비어 있지 않고 중괄호와 복수형의 짝이 맞는다", () => {
    const bad = CATALOG_PARTS.flatMap((part) => Object.entries(parts.get(part)!).filter(([, value]) => {
      if (value.trim() === "" || !bracesBalanced(value)) return true;
      const forms = [...value.matchAll(/\{[\w$]+\s*,\s*(?:plural|selectordinal)\s*,/g)].length;
      return forms > 0 && [...value.matchAll(/(?:^|[\s}])other\s*\{/g)].length < forms;
    }).map(([key]) => `${part}: ${key}`));
    expect(bad).toEqual([]);
  });
});
