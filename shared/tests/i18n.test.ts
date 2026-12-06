import { afterEach, describe, expect, test } from "bun:test";
import { currentLocale, dateFormatter, format, intlLocale, isLocale, messageKey, registerCatalog, setLocale, t, tParts } from "../i18n.ts";
import { integrationSettingsSchema, newIntegrationSettings } from "../models/integration-settings.ts";
import { MODULE_CATALOG, SECTION_GROUPS } from "../catalog.ts";

const before = currentLocale();
afterEach(() => setLocale(before));

registerCatalog("ko", {
  "i18n-test|Open": "열기(시험)",
  "i18n-test|Save {name}": "{name} 저장(시험)",
  "i18n-test|{from} to {until}": "{from} 부터 {until} 까지(시험)",
  "i18n-test|{count, plural, one {# file} other {# files}}": "파일 {count}개(시험)",
});

describe("언어 — t 는 영어 원문을 열쇠로 지금 언어의 카탈로그에서 글을 찾는다", () => {
  test("영어는 원문 그대로, 한국어는 카탈로그 글을 내고 Intl 태그도 따라간다", () => {
    setLocale("en");
    expect(t({ message: "Open", context: "i18n-test" })).toBe("Open");
    expect(intlLocale()).toBe("en-US");
    setLocale("ko");
    expect(t({ message: "Open", context: "i18n-test" })).toBe("열기(시험)");
    expect(intlLocale()).toBe("ko-KR");
  });

  test("카탈로그에 없는 글은 영어 원문으로 돌아간다", () => {
    setLocale("ko");
    expect(t("A sentence no catalog has {n}", { n: 3 })).toBe("A sentence no catalog has 3");
  });

  test("문맥은 같은 영어를 다른 열쇠로 가른다", () => {
    expect(messageKey("Open")).toBe("Open");
    expect(messageKey({ message: "Open", context: "i18n-test" })).toBe("i18n-test|Open");
  });

  test("자리표시자는 언어마다 다른 자리에 들어간다", () => {
    setLocale("en");
    expect(t({ message: "Save {name}", context: "i18n-test" }, { name: "a.txt" })).toBe("Save a.txt");
    setLocale("ko");
    expect(t({ message: "Save {name}", context: "i18n-test" }, { name: "a.txt" })).toBe("a.txt 저장(시험)");
  });

  test("복수형은 언어의 규칙으로 고르고 한국어는 한 꼴이다", () => {
    const message = { message: "{count, plural, one {# file} other {# files}}", context: "i18n-test" };
    setLocale("en");
    expect(t(message, { count: 1 })).toBe("1 file");
    expect(t(message, { count: 3 })).toBe("3 files");
    setLocale("ko");
    expect(t(message, { count: 1 })).toBe("파일 1개(시험)");
  });

  test("서수와 정확한 값 선택은 영어 규칙을 따른다", () => {
    setLocale("en");
    const ordinal = "{n, selectordinal, =1 {first} one {#st} two {#nd} few {#rd} other {#th}}";
    expect(format(ordinal, { n: 1 })).toBe("first");
    expect(format(ordinal, { n: 21 })).toBe("21st");
    expect(format(ordinal, { n: 22 })).toBe("22nd");
    expect(format(ordinal, { n: 13 })).toBe("13th");
  });

  test("모르는 자리표시자와 짝이 맞지 않는 중괄호는 글자 그대로 둔다", () => {
    expect(format("{known} {unknown}", { known: "a" })).toBe("a {unknown}");
    expect(format("{ not a placeholder }", {})).toBe("{ not a placeholder }");
    expect(format("{n, plural, one {#", { n: 1 })).toBe("{n, plural, one {#");
  });

  test("tParts 는 번역 글을 자리마다 잘라 글자가 아닌 값을 사이에 끼운다", () => {
    const message = { message: "{from} to {until}", context: "i18n-test" };
    const slots = { from: { slot: "from" }, until: { slot: "until" } };
    setLocale("en");
    expect(tParts(message, slots)).toEqual([slots.from, " to ", slots.until]);
    setLocale("ko");
    expect(tParts(message, slots)).toEqual([slots.from, " 부터 ", slots.until, " 까지(시험)"]);
  });

  test("날짜 서식은 지금 언어의 Intl 로 만든다", () => {
    const day = Date.UTC(2026, 2, 5);
    setLocale("en");
    expect(dateFormatter({ month: "short", day: "numeric", timeZone: "UTC" }).format(day)).toBe("Mar 5");
    setLocale("ko");
    expect(dateFormatter({ month: "short", day: "numeric", timeZone: "UTC" }).format(day)).toBe("3월 5일");
  });

  test("모르는 값은 언어가 아니다", () => {
    expect(isLocale("en")).toBe(true);
    expect(isLocale("ko")).toBe(true);
    expect(isLocale("ja")).toBe(false);
    expect(isLocale(undefined)).toBe(false);
  });
});

describe("언어 설정 — 기본은 영어다", () => {
  test("새 설정과 언어가 없는 옛 설정은 영어, 고른 언어는 그대로, 모르는 값은 영어로 돌린다", () => {
    expect(newIntegrationSettings().locale).toBe("en");
    expect(integrationSettingsSchema.parse({}).locale).toBe("en");
    expect(integrationSettingsSchema.parse({ locale: "ko" }).locale).toBe("ko");
    expect(integrationSettingsSchema.parse({ locale: "ja" }).locale).toBe("en");
  });
});

describe("내장 명세 — 이름은 읽는 때의 언어를 따른다", () => {
  test("같은 명세 객체가 언어를 바꾸면 다른 이름을 낸다", () => {
    const sessions = MODULE_CATALOG.find((spec) => spec.id === "sessions")!;
    setLocale("en");
    expect(sessions.title).toBe("Sessions");
    expect(SECTION_GROUPS.map((group) => group.title)).toEqual(["Development", "Tools"]);
    setLocale("ko");
    expect(sessions.title).toBe("세션");
    expect(SECTION_GROUPS.map((group) => group.title)).toEqual(["개발", "도구"]);
  });
});
