import { describe, expect, test } from "bun:test";
import { mkdirSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { stableKey } from "../../../core/data/wiki/paths.ts";
import { temporarySchema } from "../../../core/data/postgres/temporary.ts";
import { WikiStore } from "../../../core/data/wiki/store.ts";
import { WikiIndex, environmentLocale } from "../../../core/data/wiki/wiki-index.ts";

const remove = (path: string) => rmSync(path, { recursive: true, force: true });

describe("WikiVaultBoundaryTests", () => {
  function makeVault(): { root: string; wiki: WikiIndex } {
    const root = join(tmpdir(), `wiki-boundary-${crypto.randomUUID()}`);
    mkdirSync(join(root, "wiki"), { recursive: true });
    return { root, wiki: new WikiIndex(root, null) };
  }

  test("rejectsParentTraversal", () => {
    const { root, wiki } = makeVault();
    try {
      expect(wiki.filePath("../../../etc/passwd")).toBeNull();
      expect(wiki.filePath("wiki/../../outside.md")).toBeNull();
      expect(wiki.filePath("../Applications/Calculator.app")).toBeNull();
    } finally {
      remove(root);
    }
  });

  test("allowsPathsInsideVault", () => {
    const { root, wiki } = makeVault();
    try {
      const url = wiki.filePath("wiki/note.md");
      expect(url).not.toBeNull();
      expect(url!.endsWith("wiki/note.md")).toBe(true);
      expect(wiki.filePath("wiki/sub/../note.md")).not.toBeNull();
    } finally {
      remove(root);
    }
  });

  test("rejectsSymlinkEscape", () => {
    const { root, wiki } = makeVault();
    const outside = join(dirname(root), `outside-${crypto.randomUUID()}.md`);
    try {
      writeFileSync(outside, "비밀", "utf8");
      symlinkSync(outside, join(root, "wiki/escape.md"));

      expect(wiki.filePath("wiki/escape.md")).toBeNull();
    } finally {
      remove(root);
      remove(outside);
    }
  });

  test("contentRefusesEscapingPath", () => {
    const { root, wiki } = makeVault();
    try {
      expect(() => wiki.content("../../../etc/passwd")).toThrow();
    } finally {
      remove(root);
    }
  });
});

describe("WikiStoreFallbackTests", () => {
  test("corruptCacheFallsBackToMemoryWithoutCrashing", () => {
    const dir = join(tmpdir(), `wiki-corrupt-${crypto.randomUUID()}`);
    mkdirSync(dir, { recursive: true });
    try {
      const vault = join(dir, "vault/wiki");
      mkdirSync(vault, { recursive: true });
      writeFileSync(join(vault, "a.md"), "# 문서", "utf8");

      const { connection } = temporarySchema();
      const closed = Object.create(connection) as typeof connection;
      closed.script = () => { throw new Error("닫힌 연결입니다"); };

      const wiki = new WikiIndex(join(dir, "vault"), { connection: closed });
      wiki.refresh();

      expect(wiki.pageCount()).toBe(1);
    } finally {
      remove(dir);
    }
  });

  test("temporaryStoreOpensCleanly", () => {
    const { connection, schema } = temporarySchema("wiki");
    const store = new WikiStore(connection, "default", schema);
    expect(store.loadAll().length).toBe(0);
  });
});

describe("경로 해석·정렬·캐시 키", () => {
  test("brokenConnectionMakesStoreThrow", () => {
    const { connection } = temporarySchema();
    const broken = Object.create(connection) as typeof connection;
    broken.script = () => { throw new Error("연결이 끊겼습니다"); };
    expect(() => new WikiStore(broken)).toThrow();
  });

  test("filePathReturnsResolvedPathUnderResolvedRoot", () => {
    const root = join(tmpdir(), `wiki-boundary-${crypto.randomUUID()}`);
    mkdirSync(join(root, "wiki"), { recursive: true });
    try {
      const wiki = new WikiIndex(root, null);
      const real = realpathSync(root);
      expect(wiki.vaultRoot).toBe(real);
      expect(wiki.filePath("wiki/note.md")).toBe(`${real}/wiki/note.md`);
      expect(wiki.filePath("")).toBe(real);
      expect(wiki.filePath("/etc/passwd")).toBe(`${real}/etc/passwd`);
      expect(wiki.filePath(`../${real.split("/").at(-1)}-evil/x.md`)).toBeNull();
    } finally {
      remove(root);
    }
  });

  test("symlinkedDirectoryEscapeIsRejected", () => {
    const root = join(tmpdir(), `wiki-boundary-${crypto.randomUUID()}`);
    const outside = join(tmpdir(), `wiki-outside-${crypto.randomUUID()}`);
    mkdirSync(join(root, "wiki"), { recursive: true });
    mkdirSync(join(outside, "deep"), { recursive: true });
    writeFileSync(join(outside, "secret.md"), "비밀", "utf8");
    try {
      symlinkSync(join(outside, "deep"), join(root, "wiki/link"));
      const wiki = new WikiIndex(root, null);
      expect(wiki.filePath("wiki/link/x.md")).toBeNull();
      expect(wiki.filePath("wiki/link/../secret.md")).toBeNull();
      writeFileSync(join(outside, "deep/in.md"), "# 밖", "utf8");
      wiki.refresh();
      expect(wiki.pageCount()).toBe(0);
    } finally {
      remove(root);
      remove(outside);
    }
  });

  test("symlinkedVaultRootIsResolved", () => {
    const real = join(tmpdir(), `wiki-real-${crypto.randomUUID()}`);
    const link = join(tmpdir(), `wiki-link-${crypto.randomUUID()}`);
    mkdirSync(join(real, "wiki"), { recursive: true });
    writeFileSync(join(real, "wiki/a.md"), "# A", "utf8");
    try {
      symlinkSync(real, link);
      const wiki = new WikiIndex(link, null);
      wiki.refresh();
      expect(wiki.pageCount()).toBe(1);
      expect(wiki.pageID(join(link, "wiki/a.md"))).toBe("wiki/a.md");
      expect(wiki.pageID(join(tmpdir(), "elsewhere.md"))).toBeNull();
    } finally {
      remove(link);
      remove(real);
    }
  });

  test("treeSortFollowsGivenLocale", () => {
    const root = join(tmpdir(), `wiki-locale-${crypto.randomUUID()}`);
    mkdirSync(join(root, "wiki"), { recursive: true });
    writeFileSync(join(root, "wiki/a.md"), "# week10", "utf8");
    writeFileSync(join(root, "wiki/b.md"), "# 녹음 전사", "utf8");
    writeFileSync(join(root, "wiki/c.md"), "# week2", "utf8");
    try {
      const titles = (locale: string) => {
        const wiki = new WikiIndex(root, null, { locale });
        wiki.refresh();
        return wiki.tree().folders[0]!.pages.map((page) => page.title);
      };
      expect(titles("ko-KR")).toEqual(["녹음 전사", "week2", "week10"]);
      expect(titles("en-US")).toEqual(["week2", "week10", "녹음 전사"]);
    } finally {
      remove(root);
    }
    expect(environmentLocale({ LANG: "ko_KR.UTF-8" })).toBe("ko-KR");
    expect(environmentLocale({ LANG: "C" })).toBeUndefined();
    expect(environmentLocale({})).toBeUndefined();
    expect(environmentLocale({ LANG: "en_US.UTF-8", LC_ALL: "ko_KR.UTF-8" })).toBe("ko-KR");
  });

  test("stableKeyIsFNV1a64", () => {
    expect(stableKey("")).toBe("cbf29ce484222325");
    expect(stableKey("a")).toBe("af63dc4c8601ec8c");
    expect(stableKey("foobar")).toBe("85944171f73967e8");
  });
});
