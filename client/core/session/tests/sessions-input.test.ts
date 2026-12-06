import { describe, expect, test } from "bun:test";
import { CommandCatalog } from "../../../../shared/session/command-catalog.ts";
import { keymap, lookupKeys, normalizeSequence, pressName } from "../../../../shared/session/keybindings.ts";
import { ComposerState } from "../composer-state.ts";
import { mentionAt } from "../local.ts";
import { expandPastes, normalizePaste, pastePlaceholder, referencedPastes, renumberPastes, shouldCollapse } from "../pastes.ts";
import { newVimState, vimKey, type VimResult, type VimState } from "../vim.ts";

const press = (key: string, modifiers: Partial<{ ctrlKey: boolean; shiftKey: boolean; altKey: boolean; metaKey: boolean; code: string }> = {}) =>
  pressName({ key, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...modifiers });

describe("단축키 표", () => {
  test("키 표기를 터미널과 같게 읽는다", () => {
    expect(normalizeSequence("Ctrl+X  ctrl+K")).toBe("ctrl+x ctrl+k");
    expect(normalizeSequence("alt+p")).toBe("meta+p");
    expect(normalizeSequence("shift+ctrl+B")).toBe("ctrl+shift+b");
    expect(normalizeSequence("hyper+x")).toBeUndefined();
    expect(press("Enter")).toBe("enter");
    expect(press("B", { ctrlKey: true, shiftKey: true })).toBe("ctrl+shift+b");
    expect(press("_", { ctrlKey: true, shiftKey: true })).toBe("ctrl+_");
    expect(press("π", { altKey: true, code: "KeyP" })).toBe("meta+p");
    expect(press("Shift", { shiftKey: true })).toBeUndefined();
    expect(press("m", { metaKey: true, shiftKey: true })).toBe("shift+cmd+m");
    expect(press("ƒ", { metaKey: true, altKey: true, code: "KeyF" })).toBe("meta+cmd+f");
  });

  test("데스크톱 앱의 입력란 키가 기본 묶음에 든다 — 메뉴 열기와 턴 도중 쌓기", () => {
    const map = keymap([]);
    const action = (keys: string) => lookupKeys(map, ["Chat", "Global"], [normalizeSequence(keys)!]);
    expect(action("cmd+enter")).toEqual({ kind: "action", action: "chat:queueSubmit" });
    expect(action("shift+cmd+m")).toEqual({ kind: "action", action: "chat:modeMenu" });
    expect(action("shift+cmd+i")).toEqual({ kind: "action", action: "chat:modelPicker" });
    expect(action("shift+cmd+e")).toEqual({ kind: "action", action: "chat:effortMenu" });
    expect(action("meta+cmd+f")).toEqual({ kind: "action", action: "chat:fastMode" });
    expect(action("cmd+u")).toEqual({ kind: "action", action: "chat:attachFiles" });
    expect(action("shift+tab")).toEqual({ kind: "action", action: "chat:cycleMode" });
    expect(action("ctrl+enter")).toEqual({ kind: "action", action: "chat:sendNow" });
  });

  test("기본 묶음 뒤에 사람의 묶음이 붙고 뒤의 것이 이긴다 — null 은 푼다, 예약 키는 못 바꾼다", () => {
    const map = keymap([
      { context: "Chat", bindings: { "ctrl+e": "chat:externalEditor", "ctrl+g": null, "ctrl+c": "chat:stash" } },
      { context: "Chat", bindings: { "ctrl+k": "command:compact" } },
    ]);
    expect(lookupKeys(map, ["Chat", "Global"], ["ctrl+e"])).toEqual({ kind: "action", action: "chat:externalEditor" });
    expect(lookupKeys(map, ["Chat", "Global"], ["ctrl+g"])).toEqual({ kind: "none" });
    expect(lookupKeys(map, ["Chat", "Global"], ["ctrl+c"])).toEqual({ kind: "action", action: "app:interrupt" });
    expect(lookupKeys(map, ["Chat"], ["ctrl+k"])).toEqual({ kind: "action", action: "command:compact" });
  });

  test("여러 번 누르는 키는 앞부분에서 기다리고, 앞 문맥이 이긴다", () => {
    const map = keymap([]);
    expect(lookupKeys(map, ["Chat"], ["ctrl+x"])).toEqual({ kind: "pending" });
    expect(lookupKeys(map, ["Chat"], ["ctrl+x", "ctrl+e"])).toEqual({ kind: "action", action: "chat:externalEditor" });
    expect(lookupKeys(map, ["Autocomplete", "Chat"], ["escape"])).toEqual({ kind: "action", action: "autocomplete:dismiss" });
    expect(lookupKeys(map, ["Chat"], ["escape"])).toEqual({ kind: "action", action: "chat:cancel" });
    expect(lookupKeys(map, ["Chat", "Global"], ["ctrl+b"])).toEqual({ kind: "none" });
    expect(lookupKeys(map, ["Task", "Chat"], ["ctrl+b"])).toEqual({ kind: "action", action: "task:background" });
  });
});

describe("붙여넣기", () => {
  test("800자를 넘거나 줄바꿈이 셋 이상이면 접는다 — 줄바꿈과 탭을 먼저 고른다", () => {
    expect(normalizePaste("a\r\nb\rc\td")).toBe("a\nb\nc    d");
    expect(shouldCollapse("a\nb\nc")).toBe(false);
    expect(shouldCollapse("a\nb\nc\nd")).toBe(true);
    expect(shouldCollapse("x".repeat(801))).toBe(true);
    expect(pastePlaceholder(3, "한 줄")).toBe("[Pasted text #3]");
    expect(pastePlaceholder(4, "a\nb\nc")).toBe("[Pasted text #4 +2 lines]");
  });

  test("보낼 때 펼치고, 잃은 붙여넣기가 있으면 그 번호를 돌려준다", () => {
    const pastes = new Map([[1, "본문\n둘째"]]);
    expect(expandPastes("이것 [Pasted text #1 +1 lines] 봐", pastes)).toEqual({ text: "이것 본문\n둘째 봐" });
    expect(expandPastes("[Pasted text #2]", pastes)).toEqual({ missing: 2 });
    expect([...referencedPastes("[Pasted text #1 +1 lines]", new Map([[1, "a"], [2, "b"]]))]).toEqual([[1, "a"]]);
  });

  test("이력의 붙여넣기는 이 세션의 번호로 다시 매긴다", () => {
    let next = 7;
    const { display, pastes } = renumberPastes("[Pasted text #1 +1 lines] 와 [Pasted text #1 +1 lines]", { 1: "a\nb" }, () => next++);
    expect(display).toBe("[Pasted text #7 +1 lines] 와 [Pasted text #7 +1 lines]");
    expect([...pastes]).toEqual([[7, "a\nb"]]);
  });
});

describe("@ 자리", () => {
  test("캐럿 앞의 @조각 — 글 중간에서도, 단어 한가운데는 아니다", () => {
    expect(mentionAt("@src/a 그리고", 6)).toEqual({ start: 0, end: 6, query: "src/a" });
    expect(mentionAt("메일 a@b", 6)).toBeUndefined();
    expect(mentionAt("@srcx", 3)).toBeUndefined();
    expect(mentionAt("끝에 @", 4)).toEqual({ start: 3, end: 4, query: "" });
  });
});

describe("입력란 상태", () => {
  test("보관함 — 넣으면 비우고, 빈 입력란에서 다시 누르면 꺼낸다. 명령이 아닌 글을 보내면 저절로 돌아온다", () => {
    const composer = new ComposerState();
    composer.edit("쓰던 글");
    expect(composer.toggleStash()).toBe(true);
    expect(composer.draft).toBe("");
    expect(composer.snapshot().stashed).toBe(true);
    composer.edit("급한 질문");
    composer.edit("");
    expect(composer.toggleStash()).toBe(false);
    expect(composer.draft).toBe("쓰던 글");
    expect(composer.restoreStash()).toBe(false);
  });

  test("↑ 로 오르기 전에 쓰던 글은 가장 새 것 아래로 내려오면 돌아온다 — 이력의 붙여넣기는 본문과 함께", () => {
    const composer = new ComposerState();
    composer.seedHistory([{ display: "보낸 [Pasted text #1 +1 lines]", pastes: { 1: "a\nb" } }]);
    composer.recall(true);
    expect(composer.draft).toBe("보낸 [Pasted text #1 +1 lines]");
    expect(expandPastes(composer.draft, composer.pastes)).toEqual({ text: "보낸 a\nb" });
    composer.recall(false);
    expect(composer.draft).toBe("");
  });

  test("비었을 때만 넣는 주입은 쓰던 글을 덮지 않는다(멈춘 프롬프트 되돌리기)", () => {
    const composer = new ComposerState();
    composer.edit("새로 쓰는 중");
    composer.inject({ draft: "멈춘 프롬프트", ifEmpty: true });
    expect(composer.draft).toBe("새로 쓰는 중");
    composer.edit("");
    composer.inject({ draft: "멈춘 프롬프트", ifEmpty: true });
    expect(composer.draft).toBe("멈춘 프롬프트");
  });

  test("되돌린 접은 붙여넣기는 실려 온 본문을 이 입력란의 번호로 받는다 — 앞에 `!` 를 붙이면 줄바꿈 그대로 셸 명령이 된다", () => {
    const body = "gh pr create \\\n  --base a \\\n  --head b \\\n  --title \"t\"";
    const composer = new ComposerState();
    composer.pastes.set(1, "이 입력란이 먼저 쥔 다른 글");
    composer.inject({ draft: "[Pasted text #1 +3 lines]", ifEmpty: true, pastes: { 1: body } });
    expect(composer.draft).toBe("[Pasted text #2 +3 lines]");
    composer.edit(`!${composer.draft}`);
    const expanded = expandPastes(composer.draft, composer.pastes);
    expect(expanded).toEqual({ text: `!${body}` });
    expect(CommandCatalog.native("text" in expanded ? expanded.text : "")).toEqual({ kind: "shell", command: body });
  });

  test("여러 줄 셸 명령은 줄바꿈·들여쓰기를 지운 채 명령으로 읽지 않는다", () => {
    expect(CommandCatalog.native("! gh pr create \\\n  --base a \\\n  --head b\n")).toEqual({ kind: "shell", command: "gh pr create \\\n  --base a \\\n  --head b" });
  });
});

function type(start: { text: string; cursor: number; mode?: VimState["mode"] }, keys: string[]): { text: string; cursor: number; state: VimState; last: VimResult } {
  let state = newVimState(start.mode ?? "normal");
  let buffer = { text: start.text, cursor: start.cursor };
  let last: VimResult = { state, handled: true };
  for (const key of keys) {
    last = vimKey(state, buffer, key);
    state = last.state;
    if (last.buffer !== undefined) buffer = last.buffer;
    else if (!last.handled && state.mode === "insert" && key.length === 1) {
      buffer = { text: buffer.text.slice(0, buffer.cursor) + key + buffer.text.slice(buffer.cursor), cursor: buffer.cursor + 1 };
    }
  }
  return { ...buffer, state, last };
}

describe("vim", () => {
  test("이동 — 낱말·줄 끝·첫 글자·찾기와 그 반복", () => {
    expect(type({ text: "foo bar.baz qux", cursor: 0 }, ["w"]).cursor).toBe(4);
    expect(type({ text: "foo bar.baz qux", cursor: 4 }, ["W"]).cursor).toBe(12);
    expect(type({ text: "foo bar.baz qux", cursor: 4 }, ["w"]).cursor).toBe(7);
    expect(type({ text: "foo bar", cursor: 6 }, ["b"]).cursor).toBe(4);
    expect(type({ text: "foo bar", cursor: 0 }, ["e"]).cursor).toBe(2);
    expect(type({ text: "  foo bar", cursor: 7 }, ["^"]).cursor).toBe(2);
    expect(type({ text: "foo bar", cursor: 0 }, ["$"]).cursor).toBe(6);
    expect(type({ text: "a-b-c-d", cursor: 0 }, ["f", "-", ";", ";"]).cursor).toBe(5);
    expect(type({ text: "a\nbb\nccc", cursor: 0 }, ["G"]).cursor).toBe(5);
    expect(type({ text: "a\nbb\nccc", cursor: 6 }, ["g", "g"]).cursor).toBe(0);
  });

  test("연산자 — dw·cw·dd·d$·수와 텍스트 객체", () => {
    expect(type({ text: "foo bar baz", cursor: 0 }, ["d", "w"]).text).toBe("bar baz");
    expect(type({ text: "foo bar baz", cursor: 0 }, ["2", "d", "w"]).text).toBe("baz");
    const changed = type({ text: "foo bar", cursor: 0 }, ["c", "w", "x", "y", "escape"]);
    expect(changed.text).toBe("xy bar");
    expect(type({ text: "one\ntwo\nthree", cursor: 5 }, ["d", "d"]).text).toBe("one\nthree");
    expect(type({ text: "say(\"hi there\")", cursor: 7 }, ["d", "i", "\""]).text).toBe("say(\"\")");
    expect(type({ text: "f(a, b)", cursor: 3 }, ["d", "a", "("]).text).toBe("f");
    expect(type({ text: "foo bar", cursor: 4 }, ["D"]).text).toBe("foo ");
  });

  test("붙여 넣기·실행 취소·되풀이·대소문자·잇기", () => {
    expect(type({ text: "one\ntwo", cursor: 0 }, ["y", "y", "j", "p"]).text).toBe("one\ntwo\none");
    expect(type({ text: "abc", cursor: 0 }, ["x", "u"]).text).toBe("abc");
    expect(type({ text: "a b c", cursor: 0 }, ["x", "w", "."]).text).toBe("  c");
    expect(type({ text: "abc", cursor: 0 }, ["~", "~"]).text).toBe("ABc");
    expect(type({ text: "one\n  two", cursor: 0 }, ["J"]).text).toBe("one two");
    expect(type({ text: "abc", cursor: 1 }, ["r", "z"]).text).toBe("azc");
  });

  test("INSERT 로 들어가고 나온다 — o·A·esc, 두 글자 esc", () => {
    const opened = type({ text: "one", cursor: 0 }, ["o", "x", "escape"]);
    expect(opened.text).toBe("one\nx");
    expect(opened.state.mode).toBe("normal");
    let state = newVimState("insert");
    let buffer = { text: "abj", cursor: 3 };
    state = vimKey(state, buffer, "j", { remaps: { jk: "<Esc>" }, now: 1_000 }).state;
    const left = vimKey(state, buffer, "k", { remaps: { jk: "<Esc>" }, now: 1_500 });
    expect(left.state.mode).toBe("normal");
    expect(left.buffer?.text).toBe("ab");
    buffer = { text: "abj", cursor: 3 };
    state = vimKey(newVimState("insert"), buffer, "j", { remaps: { jk: "<Esc>" }, now: 1_000 }).state;
    expect(vimKey(state, buffer, "k", { remaps: { jk: "<Esc>" }, now: 2_500 }).handled).toBe(false);
  });

  test("VISUAL — 고른 범위를 지우고 줄 단위로 들여 쓴다", () => {
    expect(type({ text: "hello world", cursor: 0 }, ["v", "e", "d"]).text).toBe(" world");
    expect(type({ text: "a\nb\nc", cursor: 0 }, ["V", "j", "d"]).text).toBe("c");
    expect(type({ text: "a\nb", cursor: 0 }, ["V", "j", ">"]).text).toBe("  a\n  b");
  });

  test("앱의 키 — 첫 줄 k·끝 줄 j 는 이력, / 는 이력 찾기, ⏎ 는 보내기", () => {
    expect(type({ text: "a\nb", cursor: 0 }, ["k"]).last.effect).toBe("historyPrevious");
    expect(type({ text: "a\nb", cursor: 2 }, ["j"]).last.effect).toBe("historyNext");
    expect(type({ text: "a", cursor: 0 }, ["/"]).last.effect).toBe("historySearch");
    expect(type({ text: "a", cursor: 0 }, ["enter"]).last.effect).toBe("submit");
  });
});
