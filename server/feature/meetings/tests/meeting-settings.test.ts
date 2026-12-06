import { describe, expect, test } from "bun:test";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { MeetingAssembly, type MeetingServices } from "../meeting-assembly.ts";
import { newMeetingSettings, summarizes } from "../meeting-settings.ts";
import { SilentMeetingNotifier } from "../ports.ts";
import {
  FakeCallSignals, FakeRecorder, FakeTranscriber, PassthroughMixer, absentFileProbe, makeStore, meetingProfile,
} from "./fakes.ts";

describe("MeetingAssemblySettingsTests", () => {
  const idleRunner = { run: async () => ({ text: "", exitCode: 0, stderr: "" }) };
  const services = (claude: string, withRunner = true): MeetingServices => {
    const base = join(tmpdir(), `meeting-assembly-${crypto.randomUUID()}`);
    const settings = newMeetingSettings();
    settings.summaryExecutable = claude;
    return MeetingAssembly.assemble({
      settings,
      profile: meetingProfile(base),
      store: makeStore().store,
      notifier: new SilentMeetingNotifier(),
      transcriber: new FakeTranscriber(),
      recorder: new FakeRecorder(), mixer: new PassthroughMixer(), probe: absentFileProbe, signals: new FakeCallSignals(),
      ...(withRunner ? { summaryRunner: idleRunner } : {}),
    });
  };

  test("skipsSummarizerWhenRunnerIsNotPlugged", () => {
    expect(services("claude", false).summaryNotice).toContain("요약 러너");
  });

  test("skipsSummarizerWhenExecutableIsBlank", () => {
    const off = services("   ");
    expect(off.summaryNotice).toBeDefined();

    const on = services("claude");
    expect(on.summaryNotice).toBeUndefined();
  });

  test("summarizesMatchesWhetherAssemblyPlugsSummarizer", () => {
    const settings = newMeetingSettings();
    for (const blank of ["", "   ", "\n\t "]) {
      settings.summaryExecutable = blank;
      expect(summarizes(settings)).toBe(false);
      expect(services(blank).summaryNotice).toBeDefined();
    }
    settings.summaryExecutable = "claude";
    expect(summarizes(settings)).toBe(true);
    expect(services("claude").summaryNotice).toBeUndefined();
  });
});
