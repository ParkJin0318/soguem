import { describe, expect, test } from "bun:test";
import { sessionComposerTopic } from "../../../../shared/protocol/sessions.ts";
import { CoreClient } from "../../data/client.ts";
import { ComposerState, composerState, filtersByDraft, retainComposerInjections } from "../composer-state.ts";
import { IMAGE_LIMIT, preparedImage, sortIncoming } from "../attachments.ts";

describe("ComposerState", () => {
  test("↑↓ 회상 — 입력란이 비었거나 불러온 글 위에서만", () => {
    const composer = new ComposerState();
    expect(composer.recall(true)).toBe(false);
    composer.remember("하나");
    composer.remember("");
    composer.remember("둘");
    composer.edit("쓰던 글");
    expect(composer.recall(true)).toBe(false);
    composer.edit("");
    expect(composer.recall(true)).toBe(true);
    expect(composer.draft).toBe("둘");
    expect(composer.recall(true)).toBe(true);
    expect(composer.draft).toBe("하나");
    expect(composer.recall(true)).toBe(true);
    expect(composer.draft).toBe("하나");
    expect(composer.recall(false)).toBe(true);
    expect(composer.draft).toBe("둘");
    expect(composer.recall(false)).toBe(true);
    expect(composer.draft).toBe("");
  });

  test("사람이 고치면 회상 위치를 잊는다", () => {
    const composer = new ComposerState();
    composer.remember("하나");
    composer.recall(true);
    composer.edit("하나 고침");
    expect(composer.recall(true)).toBe(false);
    expect(composer.draft).toBe("하나 고침");
  });

  test("최근 100개만 기억한다", () => {
    const composer = new ComposerState();
    for (let index = 0; index < 110; index += 1) composer.remember(`글 ${index}`);
    for (let index = 0; index < 120; index += 1) composer.recall(true);
    expect(composer.draft).toBe("글 10");
  });

  test("입력 이력을 앞에 한 번만 깔고 이 입력란에서 보낸 글은 그 뒤에 둔다", () => {
    const composer = new ComposerState();
    composer.remember("앱에서 보낸 글");
    composer.seedHistory([{ display: "터미널 1" }, { display: "터미널 2" }]);
    composer.seedHistory([{ display: "터미널 1" }, { display: "터미널 2" }]);
    const recalled: string[] = [];
    for (let index = 0; index < 4; index += 1) {
      composer.recall(true);
      recalled.push(composer.draft);
    }
    expect(recalled).toEqual(["앱에서 보낸 글", "터미널 2", "터미널 1", "터미널 1"]);
  });

  test("주입 — 갈아끼우거나 앞에 붙이고 포커스를 요청한다", () => {
    const composer = new ComposerState();
    let notified = 0;
    composer.subscribe(() => { notified += 1; });
    composer.inject({ draft: "제안" });
    expect(composer.snapshot().draft).toBe("제안");
    expect(composer.snapshot().focusRequest).toBe(1);
    composer.inject({ draft: "대기하던 글", prepend: true });
    expect(composer.snapshot().draft).toBe("대기하던 글\n제안");
    composer.setDraft("");
    composer.inject({ draft: "빈 입력란에", prepend: true });
    expect(composer.snapshot().draft).toBe("빈 입력란에");
    expect(notified).toBe(4);
  });

  test("첨부 미리보기는 data URL 이다 — 고른 파일도, 코어가 돌려준 첨부도", async () => {
    const bytes = Uint8Array.from([137, 80, 78, 71, 13, 10, 26, 10]);
    const base64 = Buffer.from(bytes).toString("base64");
    const picked = await preparedImage(new File([bytes], "shot.png", { type: "image/png" }));
    expect(picked.data).toEqual(bytes);
    expect(picked.previewURL).toBe(`data:image/png;base64,${base64}`);

    const composer = new ComposerState();
    composer.inject({ draft: "", images: [{ id: "i1", mediaType: "image/jpeg", data: base64 }] });
    expect(composer.snapshot().images.map((image) => image.previewURL)).toEqual([`data:image/jpeg;base64,${base64}`]);
    composer.removeImage("i1");
    expect(composer.snapshot().images).toEqual([]);
  });

  test("경로 칩은 같은 경로를 한 번만, 그림은 상한까지만 붙고 보관함·주입이 칩째 옮긴다", () => {
    const composer = new ComposerState();
    expect(composer.isEmpty).toBe(true);
    composer.addFiles([{ path: "/a/x.pdf", directory: false }, { path: "/a/x.pdf", directory: false }, { path: "/a/dir", directory: true }]);
    composer.addFiles([{ path: "/a/dir", directory: true }]);
    expect(composer.snapshot().files.map((file) => file.path)).toEqual(["/a/x.pdf", "/a/dir"]);
    composer.addSnippet({ label: "Claude 의 답", text: "인용" });
    composer.addSnippet({ text: "  " });
    expect(composer.snapshot().snippets.map((snippet) => snippet.text)).toEqual(["인용"]);
    expect(composer.isEmpty).toBe(false);

    expect(composer.toggleStash()).toBe(true);
    expect(composer.snapshot()).toMatchObject({ files: [], snippets: [], stashed: true });
    expect(composer.restoreStash()).toBe(true);
    expect(composer.snapshot().files).toHaveLength(2);

    composer.removeFile("/a/x.pdf");
    composer.removeSnippet(composer.snapshot().snippets[0]!.id);
    expect(composer.snapshot().files.map((file) => file.path)).toEqual(["/a/dir"]);
    composer.inject({ draft: "꺼낸 글", prepend: true, files: [{ path: "/a/dir", directory: true }, { path: "/b.txt", directory: false }], snippets: [{ text: "q" }] });
    expect(composer.snapshot().files.map((file) => file.path)).toEqual(["/a/dir", "/b.txt"]);
    expect(composer.snapshot().snippets.map((snippet) => snippet.text)).toEqual(["q"]);
    composer.setDraft("");
    composer.inject({ draft: "되돌릴 글", ifEmpty: true });
    expect(composer.draft).toBe("");
    composer.clearAttachments();
    expect(composer.isEmpty).toBe(true);

    const image = { id: "i", mediaType: "image/png", data: new Uint8Array(), previewURL: "" };
    composer.addImages(Array.from({ length: IMAGE_LIMIT + 3 }, (_, index) => ({ ...image, id: `i${index}` })));
    expect(composer.snapshot().images).toHaveLength(IMAGE_LIMIT);
  });

  test("들어온 파일은 실을 그림과 경로로 가른다 — 경로가 없으면 까닭을 남긴다", () => {
    const file = (name: string, type: string, size = 4) => new File([new Uint8Array(size)], name, { type });
    const paths = new Map<File, string>();
    const withPath = (made: File, path: string) => { paths.set(made, path); return made; };
    const png = file("a.png", "image/png");
    const heic = withPath(file("b.heic", "image/heic"), "/p/b.heic");
    const svg = file("c.svg", "image/svg+xml");
    const pdf = withPath(file("d.pdf", "application/pdf"), "/p/d.pdf");
    const blob = file("e.txt", "text/plain");
    const folder = withPath(file("src", ""), "/p/src");
    const sorted = sortIncoming(
      [png, heic, svg, pdf, blob].map((made) => ({ file: made, directory: false })).concat([{ file: folder, directory: true }]),
      (made) => paths.get(made) ?? "",
    );
    expect(sorted.images).toEqual([png]);
    expect(sorted.files).toEqual([
      { path: "/p/b.heic", directory: false }, { path: "/p/d.pdf", directory: false }, { path: "/p/src", directory: true },
    ]);
    expect(sorted.failures).toEqual([
      "PNG·JPEG·GIF·WebP 가 아닌 그림은 붙일 수 없습니다 · c.svg",
      "디스크 경로가 없는 파일은 붙일 수 없습니다. Finder 에서 끌어 놓으십시오 · e.txt",
    ]);
  });

  test("패널을 열면 막대 메뉴는 닫힌다", () => {
    const composer = new ComposerState();
    composer.setMenu("model");
    composer.setPicker({ kind: "resume" });
    expect(composer.snapshot().menu).toBeNull();
    expect(filtersByDraft({ kind: "resume" })).toBe(true);
    expect(filtersByDraft({ kind: "historySearch" })).toBe(true);
  });
});

describe("retainComposerInjections", () => {
  test("같은 세션을 여럿이 봐도 한 번만 주입한다", () => {
    const client = new CoreClient();
    const id = `test-${crypto.randomUUID()}`;
    const first = retainComposerInjections(client, id);
    const second = retainComposerInjections(client, id);
    const emit = (draft: string) => client.receive({ type: "event", topic: sessionComposerTopic(id), value: { draft, prepend: true } });
    emit("하나");
    expect(composerState(id).draft).toBe("하나");
    first();
    first();
    emit("둘");
    expect(composerState(id).draft).toBe("둘\n하나");
    second();
    emit("셋");
    expect(composerState(id).draft).toBe("둘\n하나");
  });
});
