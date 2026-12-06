import { describe, expect, test } from "bun:test";
import {
  attachedFileLabel, attachedFileName, attachedFileTarget, attachedSummary, composeAttachments, fileMention, snippetBlock, splitAttachments,
} from "../session/attachments.ts";
import { mergedQueued, newConversationModel, newQueuedMessage } from "../session/conversation-model.ts";
import { ConversationReducer } from "../session/conversation-reducer.ts";

describe("첨부 — 보낼 글", () => {
  test("파일은 `@\"경로\"` 를 공백으로 이어 한 줄, 폴더는 `/` 로 끝난다(데스크톱 앱과 같다)", () => {
    expect(fileMention({ path: "/a/b c.pdf", directory: false })).toBe('@"/a/b c.pdf"');
    expect(fileMention({ path: "/a/dir/", directory: true })).toBe('@"/a/dir/"');
    expect(fileMention({ path: '/a/"q".txt', directory: false })).toBe('@"/a/q.txt"');
    expect(composeAttachments("봐 줘", [{ path: "/a/x.ts", directory: false }, { path: "/b", directory: true }]))
      .toBe('@"/a/x.ts" @"/b/"\n봐 줘');
    expect(composeAttachments("그대로", [])).toBe("그대로");
  });

  test("인용은 `<!-- attach: 이름 -->` 다음 `> ` 줄 — 이름의 줄바꿈·`-->`·`|` 는 지운다", () => {
    expect(snippetBlock({ label: "Claude 의 답", text: "하나\n\n셋" })).toBe("<!-- attach: Claude 의 답 -->\n> 하나\n> \n> 셋");
    expect(snippetBlock({ label: "a-->b|c\nd", text: "x" })).toBe("<!-- attach: abc d -->\n> x");
    expect(snippetBlock({ text: "x" })).toBe("<!-- attach -->\n> x");
    expect(composeAttachments("본문", [{ path: "/f", directory: false }], [{ text: "인용" }]))
      .toBe('@"/f"\n<!-- attach -->\n> 인용\n\n본문');
    expect(composeAttachments("", [], [{ text: "a" }, { text: "b" }])).toBe("<!-- attach -->\n> a\n\n<!-- attach -->\n> b");
  });

  test("뗄 때는 지은 모양으로 되돌린다 — 본문 한가운데의 멘션과 첨부 없는 글은 건드리지 않는다", () => {
    const files = [{ path: "/a/b c.pdf", directory: false }, { path: "/dir", directory: true }];
    const snippets = [{ label: "보낸 메시지", text: "첫 줄\n\n> 인용 속 인용" }, { text: "둘" }];
    for (const body of ["본문\n> 본문의 인용", ""]) {
      expect(splitAttachments(composeAttachments(body, files, snippets))).toEqual({ text: body, files, snippets });
    }
    expect(splitAttachments("@src/a.ts 이거 봐")).toEqual({ text: "@src/a.ts 이거 봐", files: [], snippets: [] });
    expect(splitAttachments('이거 @"/a/b.ts" 봐')).toEqual({ text: '이거 @"/a/b.ts" 봐', files: [], snippets: [] });
    expect(splitAttachments('@"/only.txt"')).toEqual({ text: "", files: [{ path: "/only.txt", directory: false }], snippets: [] });
  });

  test("이름·꼬리표·여는 곳·한 줄 요약", () => {
    expect(attachedFileName({ path: "/a/b/report.final.PDF", directory: false })).toBe("report.final.PDF");
    expect(attachedFileLabel({ path: "/a/b/report.final.PDF", directory: false })).toBe("PDF");
    expect(attachedFileLabel({ path: "/a/Makefile", directory: false })).toBe("");
    expect(attachedFileLabel({ path: "/a/.env", directory: false })).toBe("");
    expect(attachedFileLabel({ path: "/a/src", directory: true })).toBe("폴더");
    expect(attachedFileTarget({ path: "/repo/src/a.ts", directory: false }, "/repo/")).toEqual({ kind: "panel", path: "src/a.ts" });
    expect(attachedFileTarget({ path: "/repository/a.ts", directory: false }, "/repo")).toEqual({ kind: "reveal" });
    expect(attachedFileTarget({ path: "/repo/src", directory: true }, "/repo")).toEqual({ kind: "reveal" });
    expect(attachedSummary({ text: "본문", files: [{ path: "/a.txt", directory: false }], snippets: [] })).toBe("본문");
    expect(attachedSummary({ text: "", files: [{ path: "/a.txt", directory: false }], snippets: [{ text: "x" }] })).toBe("a.txt, 인용");
  });

  test("쌓인 글을 합치면 첨부는 모아 한 번만 앞에 단다", () => {
    const merged = mergedQueued([
      newQueuedMessage({ text: composeAttachments("하나", [{ path: "/a", directory: false }]) }),
      newQueuedMessage({ text: "둘" }),
      newQueuedMessage({ text: composeAttachments("셋", [{ path: "/c", directory: true }], [{ text: "q" }]) }),
    ]);
    expect(merged.text).toBe('@"/a" @"/c/"\n<!-- attach -->\n> q\n\n하나\n\n둘\n\n셋');
  });
});

describe("첨부 — 대화 항목", () => {
  const sent = composeAttachments("이 둘을 견줘 줘", [{ path: "/w/spec.pdf", directory: false }], [{ label: "Claude 의 답", text: "앞서 한 말" }]);

  test("지금 보낸 턴은 글머리를 떼어 칩으로 싣는다", () => {
    const model = newConversationModel();
    ConversationReducer.apply({ kind: "localUser", id: "u1", text: sent }, model);
    expect(model.items[0]).toMatchObject({
      content: { kind: "user", text: "이 둘을 견줘 줘" },
      files: [{ path: "/w/spec.pdf", directory: false }],
      snippets: [{ label: "Claude 의 답", text: "앞서 한 말" }],
    });
  });

  test("기록에서 다시 읽은 턴도 같다 — 인용만 보낸 글도 사람 말이다", () => {
    const model = ConversationReducer.replay([
      { kind: "userText", text: sent },
      { kind: "agentText", text: "답" },
      { kind: "userText", text: "<!-- attach -->\n> 꺾쇠로 끝나는 인용>" },
    ]);
    expect(model.items.flatMap((item) => (item.content.kind === "user" ? [[item.content.text, item.files?.length ?? 0, item.snippets?.length ?? 0]] : [])))
      .toEqual([["이 둘을 견줘 줘", 1, 1], ["", 0, 1]]);
  });

  test("다시 흘린 첨부(`userFile`)도 칩이다 — 드라이버가 그 에이전트의 꼴에서 옮겨 준다", () => {
    const model = ConversationReducer.replay([
      { kind: "userText", text: "이 파일 봐 줘" },
      { kind: "userFile", path: "/w/a b.txt", directory: false },
      { kind: "userFile", path: "/w/src", directory: true },
      { kind: "agentText", text: "답" },
    ]);
    expect(model.items.flatMap((item) => (item.content.kind === "user" ? [{ text: item.content.text, files: item.files }] : [])))
      .toEqual([{ text: "이 파일 봐 줘", files: [{ path: "/w/a b.txt", directory: false }, { path: "/w/src", directory: true }] }]);
  });
});
