import { forceScheme } from "../core/designsystem/theme/theme.ts";
import type { CoreClient } from "../core/data/client.ts";
import type { ServerMessage } from "../../shared/protocol/daemon.ts";
import type {
  KnowledgeHitValue, KnowledgeSearchArgs, KnowledgeSearchValue, KnowledgeSourceName, KnowledgeStateValue, KnowledgeTextPart,
} from "../../shared/protocol/knowledge.ts";

const installed = new WeakSet<CoreClient>();

interface Doc {
  source: KnowledgeSourceName;
  id: string;
  title: string;
  heading?: string;
  meta: string;
  text: string;
  description?: string;
}

const SECTION: Record<KnowledgeSourceName, string> = { wiki: "wiki", meeting: "meetings", session: "session", library: "library" };
const LABEL: Record<KnowledgeSourceName, string> = { wiki: "위키", meeting: "미팅", session: "세션", library: "라이브러리" };
const ARG: Record<KnowledgeSourceName, string> = { wiki: "pageID", meeting: "meetingID", session: "pastSessionID", library: "documentID" };
const DOCS: Doc[] = [
  { source: "wiki", id: "wiki/concepts/rag.html", title: "RAG 검색 파이프라인", heading: "재순위", meta: "wiki/concepts", description: "bigram BM25 와 벡터를 섞고 앞쪽을 재순위 모델로 다시 매기는 검색의 정리", text: "하이브리드 검색은 bigram BM25 와 EmbeddingGemma 2 벡터를 가중 RRF 로 섞는다. 재순위 모델은 앞 10문서의 조각 둘씩을 다시 읽어 순서를 바꾼다. 재순위 한 번이 GPU 를 0.33초 쓴다." },
  { source: "meeting", id: "M-1", title: "주간 제품 싱크", heading: "결정 사항", meta: "11월 3일 10:30", text: "알림 설정 화면은 다음 스프린트에 넣는다. 검색 개선은 재순위 모델을 붙인 뒤 다시 본다. 배포는 화요일." },
  { source: "wiki", id: "wiki/sources/kure.html", title: "KURE 재순위 모델 메모", meta: "wiki/sources", text: "KURE 는 한국어 재순위 모델이다. 각 맥에서 GGUF 로 만들어 sha256 을 맞춘다. 재순위 점수는 원래 순서와 1:1 RRF 로 섞는다." },
  { source: "meeting", id: "M-2", title: "검색 스크럼", heading: "전사", meta: "11월 7일 14:00", text: "그래서 검색은 낱말이 달라도 뜻으로 찾게 하고, 미팅 탭이랑 위키 그래프도 같은 검색을 쓰자는 얘기였어요." },
  { source: "wiki", id: "wiki/concepts/spotlight.html", title: "Spotlight 화면 정리", heading: "가장 맞는 결과", meta: "wiki/concepts", text: "Spotlight 는 가장 맞는 결과를 맨 위에 세우고 나머지를 분류로 묶는다. 창은 화면 위쪽에 붙어 아래로만 자란다." },
  { source: "session", id: "aaaa1111-0000-0000-0000-000000000001", title: "지난 세션을 지식 검색에 싣기", heading: "11월 23일 14:05 사람", meta: "soguem · 11월 23일 15:20", description: "/Users/me/Documents/GitHub/soguem", text: "최근 2~3주 세션 기록 읽고 재순위까지 되는 검색에 세션도 넣어 줘. 계기가 된 스레드 링크도 바로 찾게." },
];

function terms(query: string): string[] {
  return query.toLowerCase().split(/\s+/u).filter((word) => Array.from(word).length >= 2).sort((a, b) => b.length - a.length);
}

function mark(text: string, words: readonly string[]): KnowledgeTextPart[] {
  if (words.length === 0) return [{ text }];
  const pattern = new RegExp(words.map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|"), "giu");
  const parts: KnowledgeTextPart[] = [];
  let last = 0;
  for (const match of text.matchAll(pattern)) {
    if (match.index > last) parts.push({ text: text.slice(last, match.index) });
    parts.push({ text: match[0], mark: true });
    last = match.index + match[0].length;
  }
  if (last < text.length) parts.push({ text: text.slice(last) });
  return parts;
}

function answer(args: KnowledgeSearchArgs, lexical: boolean): KnowledgeSearchValue {
  const words = terms(args.query);
  const scored = DOCS
    .filter((doc) => (args.sources === undefined ? doc.source !== "session" : args.sources.includes(doc.source)))
    .map((doc, order) => ({ doc, order, score: words.filter((word) => `${doc.title} ${doc.text}`.toLowerCase().includes(word)).length }))
    .filter((entry) => !lexical || entry.score > 0);
  const ranked = scored.sort((a, b) => b.score - a.score || (args.rerank === false ? a.order - b.order : b.order - a.order));
  const hits: KnowledgeHitValue[] = ranked.map(({ doc }) => ({
    id: `${doc.source}:${doc.id}`, source: doc.source, sourceLabel: LABEL[doc.source], title: doc.title,
    ...(doc.heading !== undefined ? { heading: doc.heading } : {}), meta: doc.meta,
    snippet: mark(doc.text.slice(0, 160), words), excerpt: mark(doc.text, words),
    ...(doc.description !== undefined ? { description: doc.description } : {}),
    target: { section: SECTION[doc.source], args: { [ARG[doc.source]]: doc.id } },
  }));
  const narrowed = args.sources?.length === 1;
  const top = narrowed ? undefined : hits[0];
  const groups: KnowledgeSearchValue["groups"] = [];
  for (const hit of top === undefined ? hits : hits.slice(1)) {
    let group = groups.find((entry) => entry.source === hit.source);
    if (group === undefined) {
      group = { source: hit.source, label: hit.sourceLabel, section: SECTION[hit.source], hits: [] };
      groups.push(group);
    }
    group.hits.push(hit);
  }
  return {
    ...(top !== undefined ? { top } : {}), groups,
    modeLabel: lexical ? "낱말로만 찾음" : args.rerank === false ? "뜻으로 찾음" : "뜻으로 찾고 다시 매김",
    ...(lexical ? { note: "임베딩 모델이 없어 낱말로만 찾았습니다." } : {}),
  };
}

export function install(client: CoreClient, hash: string): void {
  if (installed.has(client)) return;
  installed.add(client);
  const [, , , scene = "results", scheme] = hash.split("/");
  forceScheme(scheme);
  const lexical = scene === "lexical";

  const receive = client.receive.bind(client);
  client.receive = (message: ServerMessage) => {
    if (message.type === "state" && message.topic === "knowledge" && message.rev < 1_000_000) return;
    receive(message);
  };
  const state: KnowledgeStateValue = {
    available: true,
    status: {
      sources: [
        { name: "wiki", label: "위키", documents: 570, section: "wiki" },
        { name: "meeting", label: "미팅", documents: 107, section: "meetings" },
        { name: "session", label: "세션", documents: 475, section: "session", onRequest: true },
      ],
      chunks: 8000, denseChunks: 6600, embeddedChunks: lexical ? 0 : 6600, embedding: !lexical, rerank: !lexical, indexing: { running: false },
    },
  };
  receive({ type: "state", topic: "knowledge", rev: 1_000_001, value: state });

  const intent = client.intent.bind(client);
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> => {
    if (name !== "knowledge.search") return intent<T>(name, args, options);
    const request = args as KnowledgeSearchArgs;
    return new Promise((resolve) => setTimeout(() => resolve(answer(request, lexical) as T), request.rerank === false ? 150 : 600));
  }) as CoreClient["intent"];
}
