import { describe, expect, test } from "bun:test";
import { extractPDF, htmlToText, joinPdfLines, pdfTitle, splitText, tidy } from "../ingest.ts";
import { LearningPlaces, unitFileName } from "../places.ts";
import { tempFolders } from "../../../tests/support/temp.ts";

const temp = tempFolders("soguem-learning-ingest-");

function pdf(pages: readonly string[]): Uint8Array {
  const objects: string[] = [];
  const kids = pages.map((_page, index) => `${4 + index * 2} 0 R`).join(" ");
  objects.push("<< /Type /Catalog /Pages 2 0 R >>");
  objects.push(`<< /Type /Pages /Kids [${kids}] /Count ${pages.length} >>`);
  objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
  for (const [index, text] of pages.entries()) {
    const stream = `BT /F1 18 Tf 72 720 Td (${text}) Tj ET`;
    objects.push(`<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents ${5 + index * 2} 0 R >>`);
    objects.push(`<< /Length ${stream.length} >>\nstream\n${stream}\nendstream`);
  }
  let body = "%PDF-1.4\n";
  const offsets: number[] = [];
  objects.forEach((object, index) => {
    offsets.push(body.length);
    body += `${index + 1} 0 obj\n${object}\nendobj\n`;
  });
  const start = body.length;
  body += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((offset) => `${String(offset).padStart(10, "0")} 00000 n \n`).join("")}`;
  body += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${start}\n%%EOF\n`;
  return new TextEncoder().encode(body);
}

describe("읽을거리 나누기", () => {
  test("PDF 글의 제어 문자는 빈칸으로 바꾼다", () => {
    expect(tidy("벡터와\u0001내적\u0000\n크기와\u0001\u0001방향 \n")).toBe("벡터와 내적\n크기와 방향");
  });

  test("PDF 의 접힌 줄은 한 문단으로 잇고 문단과 제목은 가른다", () => {
    const line = (text: string, y: number, right = 500, height = 14) => ({ text, left: 50, right, y, height });
    expect(joinPdfLines([
      line("벡터와 내적", 760, 160, 28),
      line("벡터는 크기와 방향을 함께 가진 양입니다. 내적은 이렇게 정의합니", 700),
      line("다. 내적이 0 이면 직교합니다.", 678, 240),
      line("The dot product of two vectors is a ", 640),
      line("scalar.", 618, 90),
      line("끝 문단", 560, 100),
    ])).toBe([
      "벡터와 내적",
      "벡터는 크기와 방향을 함께 가진 양입니다. 내적은 이렇게 정의합니다. 내적이 0 이면 직교합니다.",
      "The dot product of two vectors is a scalar.",
      "끝 문단",
    ].join("\n"));
  });

  test("PDF 제목은 만든 프로그램 머리말과 자리표를 뺀다", () => {
    expect(pdfTitle("Microsoft PowerPoint - 선형대수 2주차.pptx")).toBe("선형대수 2주차");
    expect(pdfTitle("Untitled")).toBe("");
    expect(pdfTitle(" 벡터와\u0001내적 ")).toBe("벡터와 내적");
  });

  test("PDF 는 쪽마다 한 단위로 글을 뽑는다", async () => {
    const document = await extractPDF(pdf(["Vectors have magnitude", "Dot product"]));
    expect(document.units).toEqual(["Vectors have magnitude", "Dot product"]);
    expect(document.outline).toEqual([]);
  });

  test("글은 2400자쯤의 단위로 나누고, 제목은 뒤따르는 글과 같은 단위에 둔다", () => {
    const long = "문장 하나를 적는다. ".repeat(250);
    const document = splitText(`# 머리\r\n\r\n${long}\n\n## 다음\n\n짧은 글.\n\n### 작은 제목\n\n끝.`);
    expect(document.title).toBe("머리");
    expect(document.units.length).toBeGreaterThan(1);
    expect(document.units[0]!.startsWith("# 머리\n\n문장 하나를")).toBe(true);
    expect(document.units.every((unit) => unit.length <= 3_700)).toBe(true);
    expect(document.outline.map((entry) => [entry.title, entry.level])).toEqual([["머리", 1], ["다음", 2], ["작은 제목", 3]]);
    const last = document.units.length - 1;
    expect(document.outline[1]!.unit).toBe(last);
    expect(document.units[last]).toBe("## 다음\n\n짧은 글.\n\n### 작은 제목\n\n끝.");
    expect(splitText("  \n\n ").units).toEqual([]);
  });

  test("HTML 은 제목을 #으로, 문단을 빈 줄로 옮기고 스크립트를 버린다", () => {
    const text = htmlToText("<html><head><title>x</title></head><body><h2>장 &amp; 절</h2><p>첫&nbsp;문단<br>둘째 줄</p><script>alert(1)</script><ul><li>하나</li><li>둘</li></ul></body></html>");
    expect(text).toContain("## 장 & 절");
    expect(text).toContain("첫 문단");
    expect(text).toContain("- 하나");
    expect(text).not.toContain("alert");
    expect(text).not.toContain("<");
  });
});

describe("학습 작업 폴더", () => {
  test("폴더 이름에서 어느 경로·읽을거리의 세션인지 되짚는다", () => {
    const places = new LearningPlaces(temp());
    const mastery = places.workDirectory({ kind: "mastery", pathID: "p-1", conversationID: "c9" });
    const reading = places.workDirectory({ kind: "reading", materialID: "abc123" });
    expect(places.binding(mastery)).toEqual({ kind: "mastery", pathID: "p-1", conversationID: "c9" });
    expect(places.binding(`${reading}/`)).toEqual({ kind: "reading", materialID: "abc123" });
    expect(places.binding(`${mastery}/sources`)).toBeUndefined();
    expect(places.binding(places.root)).toBeUndefined();
    expect(places.binding(undefined)).toBeUndefined();
    places.removeMastery("p-1");
    expect(places.binding(mastery)).toEqual({ kind: "mastery", pathID: "p-1", conversationID: "c9" });
    expect(unitFileName(0)).toBe("0001.txt");
    expect(unitFileName(1233)).toBe("1234.txt");
  });
});
