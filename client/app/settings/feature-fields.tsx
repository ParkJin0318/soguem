import type { ReactNode } from "react";
import { Text } from "../../core/designsystem/ui/index.ts";
import type { ModuleID } from "../../../shared/protocol/app.ts";
import { SESSION_TEXT_SIZE, summaryModelRef } from "../../../shared/models/integration-settings.ts";
import { WORKER_LIMIT } from "../../../shared/session/delegate.ts";
import { modelKey } from "../../../shared/session/agent-models.ts";
import { Slider, Tabs, TextField, Toggle } from "../../core/designsystem/index.ts";
import { GenuiSettingsForm } from "../../feature/genui/settings-form.tsx";
import { MeetingSettingsForm } from "../../feature/meetings/settings-form.tsx";
import { RemoteSettingsForm } from "../../feature/remote/settings-form.tsx";
import { SettingRow, SettingsGroup } from "./group.tsx";
import { PackList } from "./packs.tsx";
import { enabled, type PageContext, type Settings } from "./page.ts";
import { t } from "../../../shared/i18n.ts";

export function featureFields(page: PageContext): Partial<Record<ModuleID, () => ReactNode>> {
  const { settings, change, form } = page;

  return {
    sessions: () => (
      <>
        <SettingsGroup title={t("Appearance")}>
          <SettingRow
            title={t("Text size")}
            description={t("Set by the conversation text. The text and line spacing of the input box, tool lines and side panels change with it. The default is {default}px.", { default: SESSION_TEXT_SIZE.default })}
            width="field"
            control={(
              <>
                <Slider
                  label={t("Session text size")} min={SESSION_TEXT_SIZE.min} max={SESSION_TEXT_SIZE.max} step={1}
                  value={settings.sessionTextSize} onChange={(sessionTextSize) => change({ sessionTextSize })}
                />
                <Text type="body" color="secondary" hasTabularNumbers className="settings-value">{settings.sessionTextSize}px</Text>
              </>
            )}
          />
        </SettingsGroup>
        <SettingsGroup title={t("Behavior")}>
          <SettingRow
            title={t("Prepare the next new session")}
            description={t("The next new session in the folder you opened last starts without waiting. Uses the memory of one agent process.")}
            control={<Toggle label={t("Prepare the next new session")} checked={settings.sessionPrewarm} onChange={(sessionPrewarm) => change({ sessionPrewarm })} />}
          />
          <SettingRow
            title={t("Worker limit")}
            description={t("The most worker sessions one session can run at once by delegating to other agents. Each worker starts its own agent process. The default is {default}.", { default: WORKER_LIMIT.default })}
            width="field"
            control={(
              <>
                <Slider
                  label={t("Worker limit")} min={WORKER_LIMIT.min} max={WORKER_LIMIT.max} step={1}
                  value={settings.sessionWorkerLimit} onChange={(sessionWorkerLimit) => change({ sessionWorkerLimit })}
                />
                <Text type="body" color="secondary" hasTabularNumbers className="settings-value">{t("{sessionWorkerLimit, plural, one {# worker} other {# workers}}", { sessionWorkerLimit: settings.sessionWorkerLimit })}</Text>
              </>
            )}
          />
        </SettingsGroup>
        <SettingsGroup
          title={t("Notifications")}
          description={t("The session you're viewing doesn't notify. A badge only puts a count on the Dock icon; a banner also shows a system notification.")}
        >
          {(form?.sessionNotificationKinds ?? []).map((kind) => (
            <SettingRow
              key={kind.value} title={kind.label} {...(kind.help === undefined ? {} : { description: kind.help })}
              control={(
                <Tabs
                  variant="segmented" id={t("{label} notifications", { label: kind.label })} options={form?.sessionNotificationLevels ?? []}
                  value={settings.sessionNotifications[kind.value as keyof Settings["sessionNotifications"]]}
                  onChange={(level) => change({
                    sessionNotifications: { ...settings.sessionNotifications, [kind.value]: level as Settings["sessionNotifications"]["idle"] },
                  })}
                />
              )}
            />
          ))}
        </SettingsGroup>
      </>
    ),
    meetings: () => (
      <MeetingSettingsForm
        value={settings} languageOptions={form?.languageOptions ?? []} calendar={enabled(settings, "calendar")}
        modelOptions={form?.modelOptions ?? []} summaryModel={modelKey(summaryModelRef(settings))}
        leadOptions={form?.scheduledPromptLeadOptions ?? []} trailOptions={form?.scheduledPromptTrailOptions ?? []} onChange={change}
      />
    ),
    genui: () => <GenuiSettingsForm />,
    remote: () => <RemoteSettingsForm value={settings} onChange={change} />,
    calendar: () => (
      <SettingsGroup title={t("Feeds")}>
        <SettingRow
          title={t("Calendar ICS address")} description={t("The calendar tab reads this feed.")}
          help={t("The external sharing (ICS) address from NAVER WORKS calendar settings. The address contains a public key, so don't paste it anywhere else.")}
          detail={<TextField type="password" autoComplete="off" placeholder="https://…/calendar.ics" value={settings.calendarICSURL} onChange={(calendarICSURL) => change({ calendarICSURL })} />}
        />
        <SettingRow
          title={t("Holiday ICS address")} description={t("Leave empty to hide holidays.")}
          help={t("The default is Google's Holidays in South Korea calendar. Observances don't count as holidays.")}
          detail={<TextField type="password" autoComplete="off" placeholder="https://…/holidays.ics" value={settings.holidayICSURL} onChange={(holidayICSURL) => change({ holidayICSURL })} />}
        />
      </SettingsGroup>
    ),
  };
}

export function lastingFields(page: PageContext): Partial<Record<ModuleID, () => ReactNode>> {
  const { settings, change } = page;
  return {
    plugins: () => <PackList settings={settings} onChange={(packsOff) => change({ packsOff })} />,
  };
}
