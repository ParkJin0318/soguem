import { describe, expect, test } from "bun:test";
import { folderKey } from "../protocol/server.ts";
import { SHELL_DATA_FOLDER, shellDataFolder } from "../shell/contract.ts";

describe("창 데이터 폴더", () => {
  const live = "/Users/a/Library/Application Support/soguem";

  test("실데이터 서버에 붙는 창만 맨 이름을 쓴다 — 설치본의 창 상태를 그대로 잇는다", () => {
    expect(shellDataFolder(live, live)).toBe(SHELL_DATA_FOLDER);
  });

  test("다른 데이터 폴더의 창은 폴더 열쇠를 붙여 설치본의 단일 실행 잠금과 저장소를 나눈다", () => {
    const dev = "/Users/a/Library/Application Support/soguem-ts";
    const sandbox = "/tmp/sandbox-home";
    expect(shellDataFolder(dev, live)).toBe(`${SHELL_DATA_FOLDER}.${folderKey(dev)}`);
    expect(shellDataFolder(sandbox, live)).not.toBe(shellDataFolder(dev, live));
  });
});
