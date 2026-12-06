import { describe, expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { Markdown, type MarkdownProps } from "./markdown.tsx";
import { allowedHtml } from "./markdown-html.ts";

const render = (source: string, props: Partial<MarkdownProps> = {}): string =>
  renderToStaticMarkup(createElement(Markdown, { source, ...props }));

describe("마크다운에 섞인 HTML", () => {
  test("펼침 상자는 빈 줄을 사이에 둔 마크다운 본문까지 감싼다", () => {
    const html = render("<details>\n<summary>요약</summary>\n\n본문 **굵게**\n\n</details>");
    expect(html).toContain("<details>\n<summary>요약</summary>\n<p>본문 <strong>굵게</strong></p>\n</details>");
    expect(html).not.toContain("&lt;");
  });

  test("표 칸의 줄바꿈과 인라인 태그를 그린다", () => {
    const html = render("| 키 | 값 |\n| --- | --- |\n| 위<br>아래 | <kbd>Ctrl</kbd> |");
    expect(html).toContain("위<br/>아래");
    expect(html).toContain("<kbd>Ctrl</kbd>");
  });

  test("산문 속 제네릭은 글자 그대로 남는다", () => {
    expect(render("반환형은 List<Item> 이고 Foo<B> 도 있다")).toContain("List&lt;Item&gt; 이고 Foo&lt;B&gt; 도 있다");
    expect(render("<Item>\n\n다음 문단")).toContain("&lt;Item&gt;");
  });

  test("허용 태그 안의 모르는 태그는 글자로 둔다", () => {
    const html = render("<details>\n<summary>Map<String> 정리</summary>\n\n</details>");
    expect(html).toContain("<summary>Map&lt;String&gt; 정리</summary>");
  });

  test("HTML 주석은 보이지 않는다", () => {
    const html = render("<!-- 변경 사항을 적어 주세요 -->\n\n본문");
    expect(html).not.toContain("변경 사항");
    expect(html).toContain("<p>본문</p>");
  });

  test("스크립트·이벤트 속성·허용 밖 주소는 그리지 않는다", () => {
    const html = render('<div onclick="x()">글</div>\n\n<a href="javascript:alert(1)">링크</a> <img src="file:///etc/hosts">\n\n<script>alert(1)</script>');
    expect(html).not.toContain("onclick");
    expect(html).not.toContain("javascript:");
    expect(html).not.toContain("file:");
    expect(html).not.toContain("<script");
  });

  test("마크다운이 만드는 할 일 상자·코드 언어·앱 안 링크는 그대로다", () => {
    const languages: (string | undefined)[] = [];
    const html = render("- [x] 끝\n\n[문서](#wiki:/a.md)\n\n```ts\nconst a = 1\n```", {
      renderCode: (code, language) => {
        languages.push(language);
        return code;
      },
    });
    expect(html).toContain('<li class="task-list-item"><input type="checkbox" disabled="" checked=""/> 끝</li>');
    expect(html).toContain('href="#wiki:/a.md"');
    expect(languages).toEqual(["ts"]);
  });

  test("각주 참조와 되돌아가기가 같은 문서의 아이디를 가리킨다", () => {
    const html = render("계획서대로다.[^plan]\n\n[^plan]: 2026-2 강의계획서");
    const opening = (href: string) => html.match(new RegExp(`<a [^>]*href="${href}"[^>]*>`))?.[0] ?? "";
    expect(opening("#fn-plan")).toContain('id="user-content-fnref-plan"');
    expect(opening("#fn-plan")).not.toContain("target");
    expect(html).toContain('<li id="user-content-fn-plan">');
    expect(opening("#fnref-plan")).toContain('aria-label="본문 1 자리로 돌아가기"');
    expect(html).toContain(">각주</h2>");
    expect(html).not.toContain("user-content-user-content");
  });

  test("문장부호로 끝난 굵게 뒤에 조사가 붙어도 닫힌다", () => {
    expect(render("계획서에 없던 **환경조사(3주)·기반기술조사(6주)**가 새로 들어왔다"))
      .toContain("<strong>환경조사(3주)·기반기술조사(6주)</strong>가");
    expect(render('인재상은 **"답을 찾아가는 능력"**이다')).toContain("<strong>&quot;답을 찾아가는 능력&quot;</strong>이다");
    expect(render("정확도가 약 **95%**라고 밝혔다")).toContain("<strong>95%</strong>라고");
  });

  test("살릴 태그가 없는 조각은 통째로 글자다", () => {
    expect(allowedHtml("<Item>")).toBeUndefined();
    expect(allowedHtml("<input>")).toBeUndefined();
    expect(allowedHtml("<!DOCTYPE html>")).toBeUndefined();
    expect(allowedHtml("<details>")).toBe("<details>");
    expect(allowedHtml("<DETAILS>")).toBeUndefined();
  });
});
