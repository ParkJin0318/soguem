import { describe, expect, test } from "bun:test";
import type { SessionItemsPatch, SessionItemsSnapshot } from "../../../../shared/protocol/sessions.ts";
import type { ConversationItem } from "../../../../shared/session/conversation-model.ts";
import { applyPatch, EMPTY_ITEMS, fromSnapshot, SessionItemsStore, settle } from "../items-store.ts";

const item = (id: string, text = id): ConversationItem => ({ id, imageCount: 0, content: { kind: "assistant", text, isStreaming: false } });
const texts = (items: readonly ConversationItem[]) => items.map((entry) => (entry.content.kind === "assistant" ? entry.content.text : ""));
const ids = (items: readonly ConversationItem[]) => items.map((entry) => entry.id);

describe("applyPatch", () => {
  const base = fromSnapshot({ seq: 4, items: [item("a"), item("b")] });

  test("새 항목은 순서대로 뒤에 붙는다", () => {
    const result = applyPatch(base, { seq: 5, upsert: [item("c"), item("d")] });
    expect(result.kind).toBe("applied");
    if (result.kind !== "applied") return;
    expect(ids(result.state.items)).toEqual(["a", "b", "c", "d"]);
    expect(result.state.seq).toBe(5);
  });

  test("있던 항목은 제자리에서 갈아 끼우고 나머지는 같은 객체로 둔다", () => {
    const result = applyPatch(base, { seq: 5, upsert: [item("a", "고친 글")] });
    if (result.kind !== "applied") throw new Error(result.kind);
    expect(texts(result.state.items)).toEqual(["고친 글", "b"]);
    expect(result.state.items[1]).toBe(base.items[1]!);
    expect(texts(base.items)).toEqual(["a", "b"]);
  });

  test("고침과 추가가 한 변경분에 섞여 온다", () => {
    const result = applyPatch(base, { seq: 5, upsert: [item("c"), item("b", "b2")] });
    if (result.kind !== "applied") throw new Error(result.kind);
    expect(texts(result.state.items)).toEqual(["a", "b2", "c"]);
  });

  test("ids 가 오면 그 순서·멤버십이 정본이다", () => {
    const result = applyPatch(base, { seq: 5, ids: ["c", "a"], upsert: [item("c")] });
    if (result.kind !== "applied") throw new Error(result.kind);
    expect(ids(result.state.items)).toEqual(["c", "a"]);
    expect(result.state.items[1]).toBe(base.items[0]!);
  });

  test("ids 가 비면 대화를 비운다", () => {
    const result = applyPatch(base, { seq: 5, ids: [], upsert: [] });
    if (result.kind !== "applied") throw new Error(result.kind);
    expect(result.state.items).toEqual([]);
  });

  test("ids 에 손에 없는 항목이 있으면 끊긴 것으로 본다", () => {
    expect(applyPatch(base, { seq: 5, ids: ["a", "zz"], upsert: [] }).kind).toBe("gap");
  });

  test("순번을 건너뛰면 끊긴 것이다", () => {
    expect(applyPatch(base, { seq: 7, upsert: [item("c")] }).kind).toBe("gap");
  });

  test("이미 반영한 순번은 버린다", () => {
    expect(applyPatch(base, { seq: 4, upsert: [item("a", "옛 글")] }).kind).toBe("stale");
    expect(applyPatch(base, { seq: 2, upsert: [] }).kind).toBe("stale");
  });

  test("전체를 받기 전에는 얹을 자리가 없다", () => {
    expect(applyPatch(EMPTY_ITEMS, { seq: 1, upsert: [item("a")] }).kind).toBe("gap");
  });
});

describe("settle", () => {
  const snapshot: SessionItemsSnapshot = { seq: 10, items: [item("a")] };

  test("기다리는 동안 모인 변경분 가운데 전체 뒤에 이어지는 것만 얹는다", () => {
    const { state, gap } = settle(snapshot, [
      { seq: 12, upsert: [item("c")] }, { seq: 9, upsert: [item("a", "옛 글")] }, { seq: 11, upsert: [item("b")] }, { seq: 10, upsert: [item("a", "옛 글")] },
    ]);
    expect(gap).toBe(false);
    expect(ids(state.items)).toEqual(["a", "b", "c"]);
    expect(texts(state.items)[0]).toBe("a");
    expect(state.seq).toBe(12);
  });

  test("이어지지 않으면 끊겼다고 알린다", () => {
    const { state, gap } = settle(snapshot, [{ seq: 13, upsert: [item("z")] }]);
    expect(gap).toBe(true);
    expect(state.seq).toBe(10);
  });
});

describe("SessionItemsStore", () => {
  function harness() {
    const waiting: ((snapshot: SessionItemsSnapshot) => void)[] = [];
    const failing: ((error: Error) => void)[] = [];
    const store = new SessionItemsStore(() => new Promise<SessionItemsSnapshot>((resolve, reject) => {
      waiting.push(resolve);
      failing.push(reject);
    }));
    const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
    return { store, waiting, failing, flush };
  }
  const patch = (seq: number, ...upsert: ConversationItem[]): SessionItemsPatch => ({ seq, upsert });

  test("처음 전체를 받고 이어지는 변경분을 얹는다 — 같은 세대는 같은 배열이다", async () => {
    const { store, waiting, flush } = harness();
    let notified = 0;
    store.subscribe(() => { notified += 1; });
    store.refetch();
    waiting.shift()!({ seq: 1, items: [item("a")] });
    await flush();
    expect(ids(store.snapshot().items)).toEqual(["a"]);
    const before = store.snapshot();
    store.receive(patch(1, item("a", "옛 글")));
    expect(store.snapshot()).toBe(before);
    store.receive(patch(2, item("b")));
    expect(ids(store.snapshot().items)).toEqual(["a", "b"]);
    expect(notified).toBe(2);
    store.dispose();
  });

  test("받는 동안 온 변경분은 모았다가 얹는다", async () => {
    const { store, waiting, flush } = harness();
    store.refetch();
    store.receive(patch(3, item("c")));
    store.receive(patch(2, item("b")));
    waiting.shift()!({ seq: 1, items: [item("a")] });
    await flush();
    expect(ids(store.snapshot().items)).toEqual(["a", "b", "c"]);
    expect(waiting.length).toBe(0);
    store.dispose();
  });

  test("순번이 끊기면 전체를 다시 묻는다", async () => {
    const { store, waiting, flush } = harness();
    store.refetch();
    waiting.shift()!({ seq: 1, items: [item("a")] });
    await flush();
    store.receive(patch(4, item("d")));
    expect(waiting.length).toBe(1);
    expect(ids(store.snapshot().items)).toEqual(["a"]);
    store.receive(patch(5, item("e")));
    waiting.shift()!({ seq: 4, items: [item("a"), item("d")] });
    await flush();
    expect(ids(store.snapshot().items)).toEqual(["a", "d", "e"]);
    store.dispose();
  });

  test("머리의 순번이 앞서 있으면 놓친 것이다", async () => {
    const { store, waiting, flush } = harness();
    store.refetch();
    waiting.shift()!({ seq: 3, items: [item("a")] });
    await flush();
    store.reconcile(3);
    expect(waiting.length).toBe(0);
    store.reconcile(5);
    expect(waiting.length).toBe(1);
    store.dispose();
  });

  test("받는 중에 다시 묻으면 끝난 뒤 한 번 더 받는다", async () => {
    const { store, waiting, flush } = harness();
    store.refetch();
    store.refetch();
    expect(waiting.length).toBe(1);
    waiting.shift()!({ seq: 1, items: [item("a")] });
    await flush();
    expect(waiting.length).toBe(1);
    waiting.shift()!({ seq: 2, items: [item("a"), item("b")] });
    await flush();
    expect(ids(store.snapshot().items)).toEqual(["a", "b"]);
    store.dispose();
  });

  test("조회가 실패하면 조금 뒤에 다시 묻는다", async () => {
    const { store, waiting, failing } = harness();
    store.refetch();
    failing.shift()!(new Error("모르는 세션"));
    waiting.shift();
    await new Promise((resolve) => setTimeout(resolve, 350));
    expect(waiting.length).toBe(1);
    store.dispose();
  });
});
