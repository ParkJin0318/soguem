import { describe, expect, test } from "bun:test";
import { DEFAULT_SCHEDULED_PROMPT, SESSION_TEXT_SIZE, integrationSettingsSchema } from "../../models/integration-settings.ts";

describe("일정 위젯 설정", () => {
  test("키가 없는 옛 행은 켜진 채 기본 창(1분 전부터 3분 뒤까지)으로 읽는다", () => {
    const settings = integrationSettingsSchema.parse({ transcriptionLanguage: "en" });
    expect(settings.scheduledPromptEnabled).toBe(true);
    expect(settings.scheduledPromptLeadMinutes).toBe(DEFAULT_SCHEDULED_PROMPT.leadMinutes);
    expect(settings.scheduledPromptTrailMinutes).toBe(DEFAULT_SCHEDULED_PROMPT.trailMinutes);
    expect(settings.transcriptionLanguage).toBe("en");
  });

  test("저장된 값을 그대로 읽는다", () => {
    const settings = integrationSettingsSchema.parse({ scheduledPromptEnabled: false, scheduledPromptLeadMinutes: 0, scheduledPromptTrailMinutes: 15 });
    expect(settings).toMatchObject({ scheduledPromptEnabled: false, scheduledPromptLeadMinutes: 0, scheduledPromptTrailMinutes: 15 });
  });

  test("범위 밖이거나 모양이 어긋난 값은 행을 버리지 않고 기본값으로 떨어뜨린다", () => {
    const settings = integrationSettingsSchema.parse({
      transcriptionLanguage: "ja", scheduledPromptLeadMinutes: -1, scheduledPromptTrailMinutes: "5",
    });
    expect(settings.transcriptionLanguage).toBe("ja");
    expect(settings.scheduledPromptLeadMinutes).toBe(DEFAULT_SCHEDULED_PROMPT.leadMinutes);
    expect(settings.scheduledPromptTrailMinutes).toBe(DEFAULT_SCHEDULED_PROMPT.trailMinutes);
    expect(integrationSettingsSchema.parse({ scheduledPromptTrailMinutes: 0 }).scheduledPromptTrailMinutes).toBe(DEFAULT_SCHEDULED_PROMPT.trailMinutes);
  });
});

describe("세션 글자 크기", () => {
  test("키가 없는 옛 행은 기본 크기로 읽고 고른 크기는 남긴다", () => {
    expect(integrationSettingsSchema.parse({}).sessionTextSize).toBe(SESSION_TEXT_SIZE.default);
    expect(integrationSettingsSchema.parse({ sessionTextSize: 17 }).sessionTextSize).toBe(17);
  });

  test("범위 밖이거나 1px 단위가 아닌 값은 행을 버리지 않고 기본 크기로 떨어뜨린다", () => {
    for (const sessionTextSize of [SESSION_TEXT_SIZE.min - 1, SESSION_TEXT_SIZE.max + 1, 14.5, "15"]) {
      const settings = integrationSettingsSchema.parse({ transcriptionLanguage: "ja", sessionTextSize });
      expect(settings.transcriptionLanguage).toBe("ja");
      expect(settings.sessionTextSize).toBe(SESSION_TEXT_SIZE.default);
    }
  });
});

describe("끈 팩", () => {
  test("키가 없는 옛 행은 모든 팩을 켠 것으로 읽는다", () => {
    const settings = integrationSettingsSchema.parse({ transcriptionLanguage: "en" });
    expect(settings.packsOff).toEqual([]);
    expect(settings.transcriptionLanguage).toBe("en");
  });

  test("고른 팩은 겹침과 빈 이름만 떼고 남긴다 — 레포에 지금 없는 이름도 버리지 않는다", () => {
    expect(integrationSettingsSchema.parse({ packsOff: ["soguem-meeting", " soguem-meeting ", "", "acme-pack"] }).packsOff)
      .toEqual(["soguem-meeting", "acme-pack"]);
  });

  test("이름을 바꾸기 전에 끈 팩은 지금 이름(`soguem-<도메인>`)으로 읽는다", () => {
    expect(integrationSettingsSchema.parse({ packsOff: ["meeting", "soguem-meeting", "calendar", "soguem"] }).packsOff)
      .toEqual(["soguem-meeting", "soguem-calendar", "soguem"]);
  });

  test("모양이 어긋난 값은 행을 버리지 않고 빈 목록으로 떨어뜨린다", () => {
    const settings = integrationSettingsSchema.parse({ transcriptionLanguage: "ja", packsOff: "meeting" });
    expect(settings.transcriptionLanguage).toBe("ja");
    expect(settings.packsOff).toEqual([]);
  });
});
