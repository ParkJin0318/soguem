import { describe, expect, test } from "bun:test";
import { VaultIndexWatcher, touchesVaultIndex } from "../vault-index-watcher.ts";

function rig(quietMs = 20) {
  const refresher = { roots: [] as string[] };
  const watchers: { root: string; emit: (relative: string | null) => void; closed: boolean }[] = [];
  const watcher = new VaultIndexWatcher({
    quietMs, onQuiet: (root) => { refresher.roots.push(root); },
    watch: (root, onChange) => {
      const entry = { root, emit: onChange, closed: false };
      watchers.push(entry);
      return { close: () => { entry.closed = true; } };
    },
  });
  return { refresher, watchers, watcher };
}

const wait = (ms: number) => new Promise<void>((resolve) => { setTimeout(resolve, ms); });

describe("VaultIndexWatcher", () => {
  test("wikimap 이 쓰는 자리와 git·편집기 폴더는 색인 변경이 아니다", () => {
    expect(touchesVaultIndex("wiki/concepts/a.md")).toBe(true);
    expect(touchesVaultIndex("raw/slides.pdf")).toBe(true);
    expect(touchesVaultIndex(".wikimap/index.db")).toBe(false);
    expect(touchesVaultIndex("MAP.md")).toBe(false);
    expect(touchesVaultIndex(".git/index")).toBe(false);
    expect(touchesVaultIndex(".cache/kb.sqlite")).toBe(false);
    expect(touchesVaultIndex("wiki/.obsidian/workspace.json")).toBe(false);
    expect(touchesVaultIndex("wiki/.DS_Store")).toBe(false);
    expect(touchesVaultIndex(null)).toBe(false);
  });

  test("여러 파일이 바뀌어도 잠잠해진 뒤 한 번만 돈다", async () => {
    const { refresher, watchers, watcher } = rig();
    watcher.start("/vault");
    const emit = watchers[0]!.emit;
    emit("wiki/a.md");
    emit("wiki/b.md");
    emit(".wikimap/index.db");
    await wait(60);
    expect(refresher.roots).toEqual(["/vault"]);
    emit(".wikimap/index.db");
    emit("MAP.md");
    await wait(60);
    expect(refresher.roots).toEqual(["/vault"]);
    watcher.stop();
  });

  test("같은 볼트는 다시 걸지 않고, 볼트가 바뀌면 옛 감시를 내린다", () => {
    const { watchers, watcher } = rig();
    watcher.start("/vault");
    watcher.start("/vault");
    expect(watchers.length).toBe(1);
    watcher.start("/other");
    expect(watchers.map((entry) => [entry.root, entry.closed])).toEqual([["/vault", true], ["/other", false]]);
    watcher.stop();
    expect(watchers[1]!.closed).toBe(true);
  });

  test("멈추면 기다리던 갱신도 돌지 않는다", async () => {
    const { refresher, watchers, watcher } = rig();
    watcher.start("/vault");
    watchers[0]!.emit("wiki/a.md");
    watcher.stop();
    await wait(60);
    expect(refresher.roots).toEqual([]);
  });

  test("알림이 던져도 감시는 이어 간다", async () => {
    const roots: string[] = [];
    const watchers: ((relative: string | null) => void)[] = [];
    const watcher = new VaultIndexWatcher({
      quietMs: 20,
      onQuiet: (root) => { roots.push(root); throw new Error("실패"); },
      watch: (_root, onChange) => { watchers.push(onChange); return { close: () => {} }; },
    });
    watcher.start("/vault");
    watchers[0]!("wiki/a.md");
    await wait(60);
    watchers[0]!("wiki/b.md");
    await wait(60);
    expect(roots).toEqual(["/vault", "/vault"]);
    watcher.stop();
  });
});
