import { describe, expect, test } from "bun:test";
import { ExternalSendGuard } from "../../../core/engine/bridge/external-send-guard.ts";
import { callTool, listTools } from "../../../../drivers/tests/tool-helpers.ts";
import { mergeContributions } from "../../../core/session/extensions.ts";
import { GenuiExtension } from "../module.ts";
import { genuiMcpServer } from "../tools.ts";
import { commonsFilename, plainText, tripStopImages, validTripTitles } from "../trip-images.ts";

const json = (value: unknown, status = 200): Response => new Response(JSON.stringify(value), { status, headers: { "content-type": "application/json" } });

describe("세션 확장 합치기", () => {
  test("MCP 서버 이름이 겹치면 던진다", () => {
    const server = genuiMcpServer();
    expect(() => mergeContributions([{ mcpServers: { genui: server } }, { mcpServers: { genui: server } }])).toThrow("이미 실린 MCP 서버");
  });

  test("플러그인 폴더는 뒤에 잇고 같은 폴더는 한 번만", () => {
    const merged = mergeContributions([
      { pluginDirs: ["/packs/core"] }, { pluginDirs: ["/packs/soguem-genui", "/packs/core"] }, { pluginDirs: ["/packs/soguem-genui"] },
    ]);
    expect(merged.pluginDirs).toEqual(["/packs/core", "/packs/soguem-genui"]);
  });

  test("받은 몫을 건드리지 않는다", () => {
    const contribution = { pluginDirs: ["/packs/core"], autoAllow: ["mcp__genui__render_table"] };
    mergeContributions([contribution, { pluginDirs: ["/packs/x"], autoAllow: ["mcp__genui__generateSandboxedUi"] }]);
    expect(contribution).toEqual({ pluginDirs: ["/packs/core"], autoAllow: ["mcp__genui__render_table"] });
  });
});

describe("생성 UI 도구", () => {
  test("세 도구를 광고하고 인자는 원본 계약의 여섯 개다", async () => {
    const tools = listTools(genuiMcpServer());
    expect(tools.map((tool) => tool.name)).toEqual(["generateSandboxedUi", "render_table", "get_trip_stop_images"]);
    expect(tools.map((tool) => tool._meta?.["anthropic/alwaysLoad"])).toEqual([true, true, true]);
    const schema = tools[0]!.inputSchema as { properties: Record<string, unknown>; required?: string[] };
    expect(Object.keys(schema.properties)).toEqual(["initialHeight", "placeholderMessages", "css", "html", "jsFunctions", "jsExpressions"]);
    expect(schema.required ?? []).toEqual([]);
    expect(tools[0]!.description).toContain("PARAMETER ORDER IS CRITICAL");
  });

  test("화면 생성은 고정 문구를 돌려준다", async () => {
    expect(await callTool(genuiMcpServer(), "generateSandboxedUi", { css: "a{}", html: "<p>x</p>" })).toEqual({ text: "UI generated", isError: false });
  });

  test("표는 칸 수가 어긋나면 고칠 자리를 알려 거절한다", async () => {
    const server = genuiMcpServer();
    const bad = await callTool(server, "render_table", { title: "t", columns: ["a", "b"], rows: [["1"]], source: "예시" });
    expect(bad.isError).toBe(true);
    expect(bad.text).toContain("rows[0]");
    const good = await callTool(server, "render_table", { title: "t", columns: ["a", "b"], rows: [["1", 2]], source: "예시" });
    expect(good).toEqual({ text: "Table rendered", isError: false });
  });

  test("작업 세션의 발신 가드가 세 도구를 발신으로 보지 않는다", async () => {
    for (const tool of listTools(genuiMcpServer())) {
      expect(ExternalSendGuard.default.decision(`mcp__genui__${tool.name}`).kind).toBe("allow");
    }
  });

  test("사진 조회는 제목 수를 지키게 한다", async () => {
    const result = await callTool(genuiMcpServer(), "get_trip_stop_images", { wikipedia_titles: [] });
    expect(result.isError).toBe(true);
  });
});

describe("여정 사진", () => {
  const summary = (thumb: string, original: string) => ({ thumbnail: { source: thumb }, originalimage: { source: original } });
  const commons = (artist: string, license: string) => ({
    query: { pages: { "1": { imageinfo: [{ extmetadata: { Artist: { value: artist }, LicenseShortName: { value: license } } }] } } },
  });
  const ORIGINAL = "https://upload.wikimedia.org/wikipedia/commons/a/ab/Half_Moon_Bay.jpg";
  const THUMB = "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Half_Moon_Bay.jpg/320px-Half_Moon_Bay.jpg";

  test("Commons 파일 이름을 썸네일과 원본에서 같게 읽는다", () => {
    expect(commonsFilename(ORIGINAL)).toBe("Half_Moon_Bay.jpg");
    expect(commonsFilename(THUMB)).toBe("Half_Moon_Bay.jpg");
    expect(commonsFilename("https://upload.wikimedia.org/wikipedia/en/a/ab/X.jpg")).toBeUndefined();
  });

  test("메타데이터의 HTML 을 글자로 푼다", () => {
    expect(plainText('<a href="x">Jane &amp; Co</a> &#169;')).toBe("Jane & Co ©");
    expect(plainText(3)).toBe("");
  });

  test("제목은 1~8개이고 비어 있을 수 없다", () => {
    expect(validTripTitles([" Big Sur "])).toEqual(["Big Sur"]);
    expect(validTripTitles([])).toBeUndefined();
    expect(validTripTitles(Array.from({ length: 9 }, () => "x"))).toBeUndefined();
    expect(validTripTitles(["  "])).toBeUndefined();
    expect(validTripTitles("Big Sur")).toBeUndefined();
  });

  test("저작자와 라이선스가 갖춰진 사진만 돌려주고 나머지는 없음으로 남긴다", async () => {
    const fetcher = async (url: string): Promise<Response> => {
      if (url.includes("/page/summary/Half%20Moon%20Bay")) return json(summary(THUMB, ORIGINAL));
      if (url.includes("/page/summary/No%20License")) return json(summary(THUMB, ORIGINAL));
      if (url.includes("/page/summary/Foreign")) return json(summary("https://evil.example/x.jpg", ORIGINAL));
      if (url.includes("commons.wikimedia.org")) return json(commons("<b>Jane</b>", "CC BY-SA 4.0"));
      return json({}, 404);
    };
    const first = await tripStopImages(["Half Moon Bay", "Foreign", "Missing"], fetcher);
    expect(first.stops.map((stop) => stop.status)).toEqual(["available", "unavailable", "unavailable"]);
    expect(first.stops[0]).toMatchObject({
      image_url: THUMB, artist: "Jane", license: "CC BY-SA 4.0",
      credit_url: "https://commons.wikimedia.org/wiki/File:Half_Moon_Bay.jpg",
    });

    const restricted = async (url: string): Promise<Response> => (url.includes("commons") ? json(commons("Jane", "All rights reserved")) : json(summary(THUMB, ORIGINAL)));
    expect((await tripStopImages(["No License"], restricted)).stops[0]!.status).toBe("unavailable");
  });

  test("썸네일과 원본이 다른 파일이면 쓰지 않는다", async () => {
    const other = "https://upload.wikimedia.org/wikipedia/commons/thumb/c/cd/Other.jpg/320px-Other.jpg";
    const fetcher = async (url: string): Promise<Response> => (url.includes("commons.wikimedia.org") ? json(commons("Jane", "CC0")) : json(summary(other, ORIGINAL)));
    expect((await tripStopImages(["Mismatch"], fetcher)).stops[0]!.status).toBe("unavailable");
  });
});

describe("생성 UI 확장", () => {
  test("도구는 늘 싣고 묻지 않으며 팩은 있을 때만 싣는다. 관문은 얹지 않는다", () => {
    const bare = new GenuiExtension().contribute();
    expect(Object.keys(bare.mcpServers ?? {})).toEqual(["genui"]);
    expect(bare.autoAllow).toEqual(["mcp__genui__generateSandboxedUi", "mcp__genui__render_table", "mcp__genui__get_trip_stop_images"]);
    expect(bare.gates).toBeUndefined();
    expect(bare.pluginDirs).toBeUndefined();

    const full = new GenuiExtension({ pluginDirectory: "/repo/packs/soguem-genui" }).contribute();
    expect(full.gates).toBeUndefined();
    expect(full.pluginDirs).toEqual(["/repo/packs/soguem-genui"]);
  });

  test("세션마다 서버를 새로 만든다", () => {
    const extension = new GenuiExtension();
    expect(extension.contribute().mcpServers!.genui).not.toBe(extension.contribute().mcpServers!.genui);
  });
});
