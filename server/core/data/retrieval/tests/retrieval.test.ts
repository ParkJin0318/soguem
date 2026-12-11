import { describe, expect, test } from "bun:test";
import { bigrams, bm25Query } from "../lexical.ts";
import { rrf } from "../fusion.ts";
import { htmlChunks, markdownChunks, splitText, textChunks } from "../chunk.ts";
import { FakeEmbedder, type Embedder } from "../embedder.ts";
import { KnowledgeIndex, type IndexDocument } from "../knowledge-index.ts";
import { search, snippet } from "../search.ts";
import { EmbeddingQueue, syncSource } from "../indexer.ts";
import { markParts, queryTerms } from "../marks.ts";

describe("bigram 토큰", () => {
  test("한글 덩어리는 겹치는 두 글자, 영문·숫자는 소문자 낱말", () => {
    expect(bigrams("검색은 API-v2")).toEqual(["검색", "색은", "api", "v2"]);
    expect(bigrams("가 A")).toEqual(["가", "a"]);
  });

  test("질의는 토큰을 공백으로 잇고 같은 토큰은 한 번", () => {
    expect(bm25Query("검색 검색 \"x")).toBe("검색 x");
    expect(bm25Query("!!")).toBe("");
  });
});

describe("RRF", () => {
  test("비중을 곱하고 같은 점수는 먼저 나온 것이 앞", () => {
    expect(rrf([["a", "b"], ["b", "a"]])).toEqual(["a", "b"]);
    expect(rrf([["a", "b"], ["b", "c"]], { weights: [0.5, 1] })).toEqual(["b", "c", "a"]);
    expect(rrf([["a", "b", "c"]], { limit: 2 })).toEqual(["a", "b"]);
  });
});

describe("청커", () => {
  const html = `<!doctype html><html><head><title>쪽 제목</title><meta name="description" content="요약 &amp; 설명">
    <meta name="kb:type" content="concept"></head><body><nav>차례</nav><article><h1>쪽 제목</h1><p>첫머리 문단</p>
    <nav>안 차례</nav><h2 id="one">첫 절</h2><p>본문 <b>하나</b></p><table><tr><td>칸1</td><td>칸2</td></tr></table>
    <figure><svg><text>그림글자</text></svg><figcaption>그림 설명</figcaption></figure><h2 id="two">둘째 절</h2><h3>작은 제목</h3><p>둘째<br/>본문</p>
    <script>if (a < b) { document.write("<h2>가짜</h2>") }</script></article></body></html>`;

  test("HTML 은 article 안을 h2 마다 자르고 nav·svg·script 는 뺀다", () => {
    const doc = htmlChunks(html);
    expect(doc.title).toBe("쪽 제목");
    expect(doc.meta).toEqual({ description: "요약 & 설명", "kb:type": "concept" });
    expect(doc.chunks).toEqual([
      { ord: 0, heading: "쪽 제목", text: "첫머리 문단" },
      { ord: 1, anchor: "one", heading: "쪽 제목 > 첫 절", text: "본문 하나\n| 칸1 | 칸2\n그림 설명" },
      { ord: 2, anchor: "two", heading: "쪽 제목 > 둘째 절", text: "작은 제목\n둘째\n본문" },
    ]);
  });

  test("article 이 없으면 body 를 읽고 제목이 없으면 h1", () => {
    const doc = htmlChunks("<html><body><h1>머리</h1><p>글</p></body></html>");
    expect(doc.title).toBe("머리");
    expect(doc.chunks).toEqual([{ ord: 0, heading: "머리", text: "글" }]);
  });

  test("마크다운은 frontmatter 를 빼고 # 이 제목, ## 마다 한 조각, 코드 블록 안의 # 은 글", () => {
    const doc = markdownChunks("---\ntags: x\n---\n# 제목\n머리말\n## 절\n본문\n```\n## 코드\n```\n", "파일");
    expect(doc.title).toBe("제목");
    expect(doc.chunks.map((c) => [c.heading, c.text])).toEqual([["제목", "머리말"], ["제목 > 절", "본문\n```\n## 코드\n```"]]);
  });

  test("한도를 넘는 절은 문단 경계에서, 문단 하나가 넘으면 글자로 나눈다(코드포인트)", () => {
    expect(splitText("가나\n다라\n마바", 5)).toEqual(["가나\n다라", "마바"]);
    expect(splitText("가나다라마", 2)).toEqual(["가나", "다라", "마"]);
    expect(splitText("😀😀😀", 2)).toEqual(["😀😀", "😀"]);
    expect(textChunks("미팅", [{ heading: "요약", text: "  내용  " }, { text: " " }])).toEqual([{ ord: 0, heading: "미팅 > 요약", text: "내용" }]);
  });
});

function doc(source: string, ref: string, chunks: { heading?: string; text: string; dense?: boolean }[], hash = ref): IndexDocument {
  return {
    source, ref, title: ref, hash, info: {},
    chunks: chunks.map((chunk, ord) => ({ ord, heading: chunk.heading ?? ref, text: chunk.text, dense: chunk.dense ?? true })),
  };
}

async function embedAll(index: KnowledgeIndex, embedder: Embedder): Promise<void> {
  await new EmbeddingQueue({ index, embedder: () => embedder, duty: 1, sleep: async () => {} }).kick();
}

describe("색인과 검색", () => {
  test("어휘 색인은 바로, 벡터는 줄이 채운다 — 글이 같은 조각은 한 번만 임베딩한다", async () => {
    const index = KnowledgeIndex.temporary();
    const embedder = new FakeEmbedder();
    index.put(doc("wiki", "a", [{ text: "회의록 정리 규칙" }, { text: "회의록 정리 규칙" }]));
    index.put(doc("meeting", "m", [{ text: "주간 회의 전사", dense: false }]));
    expect(index.stats()).toEqual({ documents: { wiki: 1, meeting: 1 }, chunks: 3, denseChunks: 2, embeddedChunks: 0 });
    expect(index.pendingEmbeddings(10).length).toBe(1);
    await embedAll(index, embedder);
    expect(index.stats().embeddedChunks).toBe(2);
    expect(index.pendingEmbeddings(10)).toEqual([]);
  });

  test("하이브리드는 조사가 붙은 낱말도 찾고 문서로 묶는다. 소스로 거른다", async () => {
    const index = KnowledgeIndex.temporary();
    const embedder = new FakeEmbedder();
    index.put(doc("wiki", "search", [{ heading: "검색", text: "검색은 bigram 으로 한다" }, { heading: "검색 > 재순위", text: "재순위 모델로 다시 매긴다" }]));
    index.put(doc("wiki", "ledger", [{ text: "가계부 지출 정리" }]));
    index.put(doc("meeting", "m1", [{ text: "검색 품질 회의", dense: false }]));
    await embedAll(index, embedder);
    const hits = await search(index, { embedder, reranker: embedder }, "검색");
    expect(hits.map((hit) => hit.docID).slice(0, 2).sort()).toEqual(["meeting:m1", "wiki:search"]);
    expect(new Set(hits.map((hit) => hit.docID)).size).toBe(hits.length);
    const wikiOnly = await search(index, { embedder }, "검색", { sources: ["wiki"] });
    expect(wikiOnly.every((hit) => hit.source === "wiki")).toBe(true);
    expect(wikiOnly[0]!.ref).toBe("search");
    expect(index.documentsOf("wiki")).toEqual([
      { id: "wiki:ledger", ref: "ledger", title: "ledger", info: {} },
      { id: "wiki:search", ref: "search", title: "search", info: {} },
    ]);
    expect(index.documentsOf("session")).toEqual([]);
  });

  test("문서 안(within)은 묶지 않고 그 문서의 조각만 매긴다 — 다른 문서가 더 맞아도 들지 않는다", async () => {
    const index = KnowledgeIndex.temporary();
    const embedder = new FakeEmbedder();
    const rows = Array.from({ length: 30 }, (_, at) => ({ heading: `D-${at} 결정`, text: at % 3 === 0 ? `배포 일정 ${at}번째 결정` : `화면 문구 ${at}` }));
    index.put({ ...doc("board", "card", rows), chunks: rows.map((row, ord) => ({ ord, anchor: `D-${ord}`, heading: row.heading, text: row.text, dense: true })) });
    index.put(doc("board", "other", [{ text: "배포 일정 배포 일정 배포 일정" }]));
    index.put(doc("wiki", "w", [{ text: "배포 일정 정리" }]));
    await embedAll(index, embedder);
    for (const models of [{}, { embedder }, { embedder, reranker: embedder }]) {
      const hits = await search(index, models, "배포 일정", { within: ["board:card"], k: 5 });
      expect(hits.length).toBe(5);
      expect(hits.every((hit) => hit.docID === "board:card")).toBe(true);
      expect(new Set(hits.map((hit) => hit.anchor)).size).toBe(5);
      expect(hits.slice(0, 3).every((hit) => hit.text.startsWith("배포 일정"))).toBe(true);
    }
    expect(await search(index, {}, "배포 일정", { within: ["board:none"] })).toEqual([]);
  });

  test("모델이 없으면 BM25 만으로 찾는다", async () => {
    const index = KnowledgeIndex.temporary();
    index.put(doc("wiki", "a", [{ text: "임베딩 모델 설치" }]));
    index.put(doc("wiki", "b", [{ text: "가계부" }]));
    const hits = await search(index, {}, "임베딩은");
    expect(hits.map((hit) => hit.ref)).toEqual(["a"]);
  });

  test("모델이 바뀌면 벡터만 버리고 어휘 색인은 남긴다", async () => {
    const index = KnowledgeIndex.temporary();
    index.put(doc("wiki", "a", [{ text: "글" }]));
    await embedAll(index, new FakeEmbedder());
    expect(index.useModel("other", 64)).toBe(true);
    expect(index.stats()).toMatchObject({ chunks: 1, embeddedChunks: 0 });
  });

  test("동기화는 해시가 다른 문서만 읽고 없어진 문서는 지운다", async () => {
    const index = KnowledgeIndex.temporary();
    const loaded: string[] = [];
    const load = (ref: string) => {
      loaded.push(ref);
      return doc("wiki", ref, [{ text: `${ref} 본문` }], `h-${ref}`);
    };
    expect(await syncSource(index, "wiki", [{ ref: "a", hash: "h-a" }, { ref: "b", hash: "h-b" }], load)).toEqual({ added: 2, changed: 0, removed: 0 });
    loaded.length = 0;
    expect(await syncSource(index, "wiki", [{ ref: "a", hash: "h-a" }, { ref: "c", hash: "h-c" }], load)).toEqual({ added: 1, changed: 0, removed: 1 });
    expect(loaded).toEqual(["c"]);
    expect(index.stats().documents).toEqual({ wiki: 2 });
  });

  test("발췌는 질의 낱말 둘레를 자른다", () => {
    expect(snippet("앞 ".repeat(100) + "목표 낱말 뒤", "목표", 20)).toBe("… 앞 앞 목표 낱말 뒤");
    expect(snippet("짧은 글", "없음")).toBe("짧은 글");
  });
});

describe("임베딩 줄", () => {
  test("배치마다 걸린 시간만큼 쉬어 GPU 를 쓰는 시간을 절반 아래로 둔다", async () => {
    const index = KnowledgeIndex.temporary();
    for (let i = 0; i < 5; i += 1) index.put(doc("wiki", `d${i}`, [{ text: `문서 ${i} 본문` }]));
    let clock = 0;
    const slept: number[] = [];
    const inner = new FakeEmbedder();
    const slow: Embedder = {
      modelID: inner.modelID, dim: inner.dim, query: (q) => inner.query(q),
      documents: async (items) => { clock += 100 * items.length; return inner.documents(items); },
    };
    const queue = new EmbeddingQueue({ index, embedder: () => slow, batch: 2, duty: 0.5, now: () => clock, sleep: async (ms) => { slept.push(ms); } });
    await queue.kick();
    expect(slept).toEqual([200, 200, 100]);
    expect(queue.progress()).toMatchObject({ running: false, embedded: 5 });
  });

  test("멈출 까닭이 있으면 보내지 않고 기다린다", async () => {
    const index = KnowledgeIndex.temporary();
    index.put(doc("wiki", "a", [{ text: "본문" }]));
    let paused = 2;
    const embedder = new FakeEmbedder();
    const queue = new EmbeddingQueue({
      index, embedder: () => embedder, duty: 1,
      pauseReason: () => (paused-- > 0 ? "녹음 중" : undefined),
      sleep: async () => {},
    });
    await queue.kick();
    expect(embedder.calls).toBe(1);
    expect(index.stats().embeddedChunks).toBe(1);
  });
});

describe("낱말 표시", () => {
  test("낱말 그대로와 조사를 뗀 말을 칠하고, 긴 말이 먼저다. 한 글자는 칠하지 않는다", () => {
    expect(queryTerms("회의는 API 앱")).toEqual(["회의는", "api", "회의"]);
    expect(markParts("주간 회의록과 Api 정리", queryTerms("회의록 api"))).toEqual([
      { text: "주간 " }, { text: "회의록", mark: true }, { text: "과 " }, { text: "Api", mark: true }, { text: " 정리" },
    ]);
    expect(markParts("회의", [])).toEqual([{ text: "회의" }]);
    expect(markParts("", ["회의"])).toEqual([]);
    expect(markParts("a.b (c)", queryTerms("(c)"))).toEqual([{ text: "a.b " }, { text: "(c)", mark: true }]);
  });
});
