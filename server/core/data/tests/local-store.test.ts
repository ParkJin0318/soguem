import { describe, expect, test } from "bun:test";
import { z } from "zod";
import { Field, LocalStore } from "../local-store.ts";
import { toISO } from "../../../../shared/time.ts";

const rowSchema = z.object({ id: z.string(), status: z.string().optional(), createdAt: z.string().optional(), title: z.string().optional() });
type Row = z.infer<typeof rowSchema>;
const row = (init: Row): Row => init;

describe("StoreQueryTests", () => {
  test("statusQueryMatchesInMemoryFilter", () => {
    const store = LocalStore.temporary();
    ["pending", "pending", "approved", "rejected"].forEach((status, index) => store.upsert("addon", row({ id: `r${index}`, status })));
    const pending = store.fetchAll("addon", rowSchema, { field: Field.status, equals: "pending" });
    const expected = store.fetchAll("addon", rowSchema).filter((each) => each.status === "pending");

    expect(pending.length).toBe(2);
    expect(new Set(pending.map((each) => each.id))).toEqual(new Set(expected.map((each) => each.id)));
    expect(store.count("addon", { field: Field.status, equals: "pending" })).toBe(2);
  });

  test("deleteAllRemovesRowsOutsideAllowedValues", () => {
    const store = LocalStore.temporary();
    store.upsert("addon", { id: "keep", kind: "current" });
    store.upsert("addon", { id: "draft", kind: "commDraft" });
    store.upsert("addon", { id: "stage", kind: "development" });

    const removed = store.deleteAll("addon", "kind", ["current"]);
    expect(removed).toBe(2);
    expect(store.count("addon")).toBe(1);
  });

  test("rangeQueryIncludesBoundaryAndSkipsOlderRows", () => {
    const store = LocalStore.temporary();
    const cutoff = new Date(1_770_000_000 * 1000);
    const at = (offset: number) => toISO(new Date(cutoff.getTime() + offset * 1000));
    store.upsert("addon", row({ id: "before", createdAt: at(-1) }));
    store.upsert("addon", row({ id: "at", createdAt: at(0) }));
    store.upsert("addon", row({ id: "after", createdAt: at(1) }));

    const rows = store.fetchAll("addon", rowSchema, { field: Field.createdAt, atOrAfter: cutoff });
    expect(new Set(rows.map((each) => each.id))).toEqual(new Set(["at", "after"]));
  });

  test("rangeQueryOnOptionalFieldSkipsNullRows", () => {
    const store = LocalStore.temporary();
    const cutoff = new Date(1_770_000_000 * 1000);
    store.upsert("addon", row({ id: "dated", createdAt: toISO(cutoff) }));
    store.upsert("addon", row({ id: "undated" }));

    const rows = store.fetchAll("addon", rowSchema, { field: Field.createdAt, atOrAfter: cutoff });
    expect(rows.map((each) => each.id)).toEqual(["dated"]);
  });

  test("rangeQueryPartitionsByDayBoundary", () => {
    const store = LocalStore.temporary();
    const current = new Date();
    const dayStart = new Date(current.getFullYear(), current.getMonth(), current.getDate());
    store.upsert("addon", row({ id: "yesterday", createdAt: toISO(new Date(dayStart.getTime() - 3600_000)) }));
    store.upsert("addon", row({ id: "today", createdAt: toISO(current) }));

    const rows = store.fetchAll("addon", rowSchema, { field: Field.createdAt, atOrAfter: dayStart });
    expect(rows.map((each) => each.id)).toEqual(["today"]);
  });

  test("unmatchedValueReturnsEmpty", () => {
    const store = LocalStore.temporary();
    store.upsert("addon", row({ id: "x", status: "pending" }));
    expect(store.fetchAll("addon", rowSchema, { field: Field.status, equals: "없는상태" })).toEqual([]);
  });
});

describe("StoreStampTests", () => {
  test("sameLengthEditInSameMillisecondStillChangesStamp", () => {
    const store = LocalStore.temporary();
    store.upsert("meeting", { id: "m1", title: "옛 제목" });
    const before = store.stamps("meeting");

    store.upsert("meeting", { id: "m1", title: "새 제목" });

    const after = store.stamps("meeting");
    expect(before.m1).not.toBe(after.m1);
  });

  test("stampsTrackInsertAndDelete", () => {
    const store = LocalStore.temporary();
    expect(store.stamps("meeting")).toEqual({});

    store.upsert("meeting", { id: "m1", title: "하나" });
    expect(Object.keys(store.stamps("meeting")).sort()).toEqual(["m1"]);

    store.upsert("meeting", { id: "m2", title: "둘" });
    expect(Object.keys(store.stamps("meeting")).sort()).toEqual(["m1", "m2"]);

    store.delete("meeting", "m1");
    expect(Object.keys(store.stamps("meeting")).sort()).toEqual(["m2"]);
  });

  test("untouchedRowKeepsItsStamp", () => {
    const store = LocalStore.temporary();
    store.upsert("meeting", { id: "m1", title: "그대로" });
    store.upsert("meeting", { id: "m2", title: "바뀔 것" });
    const before = store.stamps("meeting");

    store.upsert("meeting", { id: "m2", title: "바뀜" });

    const after = store.stamps("meeting");
    expect(before.m1).toBe(after.m1);
    expect(before.m2).not.toBe(after.m2);
  });
});

describe("LocalStore", () => {
  const row = z.object({ id: z.string(), n: z.number() });

  test("mutate 는 없는 행에 쓰지 않는다", () => {
    const store = LocalStore.temporary();
    expect(store.mutate("addon", "없음", row, (value) => { value.n = 1; return true; })).toBeNull();
    expect(store.count("addon")).toBe(0);
  });

  test("mutate 의 apply 가 false 면 쓰지 않는다 (test-and-set)", () => {
    const store = LocalStore.temporary();
    store.upsert("addon", { id: "a", n: 0 });
    const claim = () => store.mutate("addon", "a", row, (value) => { if (value.n !== 0) return false; value.n = 1; return true; });
    expect(claim()).not.toBeNull();
    expect(claim()).toBeNull();
    expect(store.fetch("addon", "a", row)?.n).toBe(1);
  });

  test("스키마를 통과하지 못한 행은 결과에서 빠지고 알림이 간다", () => {
    const store = LocalStore.temporary();
    store.upsert("addon", { id: "good", n: 1 });
    store.upsert("addon", { id: "bad", n: "문자열" });
    const failures: string[] = [];
    store.onDecodeFailure = (_kind, id) => failures.push(id);
    expect(store.fetchAll("addon", row).map((value) => value.id)).toEqual(["good"]);
    expect(failures).toEqual(["bad"]);
  });
});

describe("LocalStoreTests", () => {
  test("crudRoundTrip", () => {
    const store = LocalStore.temporary();
    store.upsert("addon", row({ id: "r1", title: "테스트 행" }));
    expect(store.fetch("addon", "r1", rowSchema)?.title).toBe("테스트 행");

    store.upsert("addon", row({ id: "r1", title: "수정됨" }));
    const all = store.fetchAll("addon", rowSchema);
    expect(all.length).toBe(1);
    expect(all[0]?.title).toBe("수정됨");

    store.delete("addon", "r1");
    expect(store.count("addon")).toBe(0);
  });

  test("mutateAppliesToStoredRow", () => {
    const store = LocalStore.temporary();
    store.upsert("addon", row({ id: "r1", title: "원본" }));
    const saved = store.mutate("addon", "r1", rowSchema, (live) => {
      live.title = "수정됨";
      return true;
    });
    expect(saved?.title).toBe("수정됨");
    expect(store.fetch("addon", "r1", rowSchema)?.title).toBe("수정됨");
  });

  test("mutateOnDeletedRowWritesNothing", () => {
    const store = LocalStore.temporary();
    expect(store.mutate("addon", "사라진-행", rowSchema, (live) => {
      live.title = "되살아남";
      return true;
    })).toBeNull();
    expect(store.count("addon")).toBe(0);

    store.upsert("addon", row({ id: "r1", title: "도중에 지워짐" }));
    store.delete("addon", "r1");
    expect(store.mutate("addon", "r1", rowSchema, (live) => {
      live.title = "결과";
      return true;
    })).toBeNull();
    expect(store.count("addon")).toBe(0);
  });

  test("mutateVetoLeavesRowUntouched", () => {
    const store = LocalStore.temporary();
    store.upsert("addon", row({ id: "r1", title: "원본" }));
    expect(store.mutate("addon", "r1", rowSchema, (live) => {
      live.title = "덮어씀";
      return false;
    })).toBeNull();
    expect(store.fetch("addon", "r1", rowSchema)?.title).toBe("원본");
  });
});
