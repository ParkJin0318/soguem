import { describe, expect, test } from "bun:test";
import type { DoctorCheck } from "../src/app/gateway/system.ts";
import { renderChecks } from "../src/commands/system.ts";

describe("renderChecks", () => {
  const RESULTS: DoctorCheck[] = [
    { name: "runtime", status: "ok", detail: "bun 1.3.6" },
    { name: "tls", status: "warn", detail: "검증 꺼짐", hint: "해제하세요" },
    { name: "calendar.feeds", status: "skip", detail: "피드 없음" },
  ];

  test("이름 폭을 맞추고 hint 는 다음 줄에 화살표로, 끝에 결과 한 줄을 단다", () => {
    expect(renderChecks(RESULTS)).toBe(
      [
        "✔ runtime         bun 1.3.6",
        "! tls             검증 꺼짐",
        "                  → 해제하세요",
        "– calendar.feeds  피드 없음",
        "",
        "모든 검사 통과 (건너뜀 1)",
      ].join("\n"),
    );
  });

  test("실패가 하나라도 있으면 실패 수를 센다", () => {
    const failed: DoctorCheck[] = [...RESULTS, { name: "paths", status: "fail", detail: "x" }];
    expect(renderChecks(failed)).toEndWith("✖ paths           x\n\n실패 1건 · 건너뜀 1");
  });
});
