import { useEffect, useRef, useState, type ReactNode } from "react";
import { Blocks, Monitor, Moon, Sun, type LucideIcon } from "lucide-react";
import { List, ListItem } from "../../core/designsystem/ui/index.ts";
import { SelectableCard } from "../../core/designsystem/ui/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import { VStack } from "../../core/designsystem/ui/index.ts";
import { StatusDot } from "../../core/designsystem/ui/index.ts";
import type {
  AppModuleValue, ModuleID, SettingsCheckItem, SettingsCheckValue,
  SettingsSetupOffer, SettingsSetupStateValue, SettingsStateValue, SettingsSuggestValue,
  SettingsFormStateValue,
} from "../../../shared/protocol/app.ts";
import type { FeatureNode } from "../../../shared/sidebar.ts";
import { Button, CopyButton, Spinner, Tooltip } from "../../core/designsystem/index.ts";
import { useIntent, useQuery, useTopic } from "../../core/data/hooks.ts";
import { isSectionID, sectionInfo } from "../../core/ui/sections.ts";
import { SettingRow } from "./group.tsx";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

type Settings = SettingsStateValue;

export function toggled(modules: readonly AppModuleValue[], selected: readonly ModuleID[], id: ModuleID, on: boolean): ModuleID[] {
  const next = new Set(selected);
  const requires = new Map(modules.map((module) => [module.id, module.requires]));
  const add = (target: ModuleID): void => {
    if (next.has(target)) return;
    next.add(target);
    for (const required of requires.get(target) ?? []) add(required);
  };
  const remove = (target: ModuleID): void => {
    if (!next.delete(target)) return;
    for (const module of modules) if (module.requires.includes(target)) remove(module.id);
  };
  if (on) add(id);
  else remove(id);
  return modules.map((module) => module.id).filter((candidate) => next.has(candidate));
}

export interface FeatureLook {
  title: string;
  icon: LucideIcon;
  description: string;
  needs: string;
}

export function featureLook(feature: Pick<FeatureNode, "module" | "section">, modules: readonly AppModuleValue[]): FeatureLook {
  const module = modules.find((candidate) => candidate.id === feature.module);
  const tab = feature.section !== undefined && isSectionID(feature.section) ? sectionInfo(feature.section) : undefined;
  const titles = new Map(modules.map((each) => [each.id, each.title]));
  return {
    title: tab?.title ?? module?.title ?? feature.module,
    icon: tab?.icon ?? Blocks,
    description: module?.description ?? "",
    needs: (module?.requires ?? []).map((id) => titles.get(id) ?? id).join(t(", ")),
  };
}

export function ThemeMiniWindow(props: { scheme: "light" | "dark" }) {
  return (
    <span className="theme-mini" data-skin={props.scheme === "dark" ? "midnight" : "daylight"}>
      <span className="theme-mini-side">
        <span className="theme-mini-dot" /><span className="theme-mini-line" data-w="70" /><span className="theme-mini-line" data-w="50" data-on /><span className="theme-mini-line" data-w="60" />
      </span>
      <span className="theme-mini-body">
        <span className="theme-mini-line" data-w="45" data-strong />
        <span className="theme-mini-line" data-w="90" /><span className="theme-mini-line" data-w="75" />
        <span className="theme-mini-pill" />
      </span>
    </span>
  );
}

export function ThemePreview(props: { mode: string }) {
  return (
    <span className="theme-preview" aria-hidden>
      {props.mode === "dark" ? <ThemeMiniWindow scheme="dark" /> : <ThemeMiniWindow scheme="light" />}
      {props.mode === "system" && <span className="theme-preview-half"><ThemeMiniWindow scheme="dark" /></span>}
    </span>
  );
}

const MODE_ICONS: Record<string, LucideIcon> = { system: Monitor, light: Sun, dark: Moon };

function ModeCards(props: { value: Settings["theme"]; form: SettingsFormStateValue | undefined; onChange: (value: Settings["theme"]) => void }) {
  const { value } = props;
  return (
    <div className="theme-modes" role="radiogroup" aria-label={t("Appearance mode")}>
      {(props.form?.themeModeOptions ?? []).map((option) => {
        const selected = value.mode === option.value;
        const Icon = MODE_ICONS[option.value] ?? Monitor;
        return (
          <SelectableCard
            key={option.value} label={option.label} isSelected={selected} padding={2}
            onChange={() => { if (!selected) props.onChange({ ...value, mode: option.value as Settings["theme"]["mode"] }); }}
          >
            <VStack gap={1.5}>
              <ThemePreview mode={option.value} />
              <span className="theme-mode-name">
                <Icon size={12} aria-hidden />
                <Text type="supporting" {...(selected ? { weight: "medium" as const, color: "primary" as const } : {})}>{option.label}</Text>
              </span>
            </VStack>
          </SelectableCard>
        );
      })}
    </div>
  );
}

export function ThemePicker(props: { value: Settings["theme"]; form: SettingsFormStateValue | undefined; onChange: (value: Settings["theme"]) => void; size?: "sm" }) {
  return (
    <>
      <SettingRow title={t("Mode")} description={t("System follows the Mac's appearance setting.")} detail={<ModeCards value={props.value} form={props.form} onChange={props.onChange} />} />
    </>
  );
}

export type Suggestions = SettingsSuggestValue;

const NO_LOCAL: SettingsSuggestValue = { skills: [], claudeExecutable: [], agyExecutable: [] };

export function useSuggestions(settings: Settings | null): Suggestions {
  const local = useQuery<SettingsSuggestValue>("settings.suggest", settings === null ? null : { modules: settings.modules });
  const lastLocal = useRef(NO_LOCAL);
  if (local.data) lastLocal.current = local.data;
  return lastLocal.current;
}

export const SKILL_LIST_HELP = t("Suggestions are global skills (~/.claude/skills, ~/.agents/skills) and skills from the packs bundled with the app. For a skill not in the list (such as one in a repo's .claude), enter the name the session calls it by.");

export function pickPath(kind: "directory" | "file", current: string, apply: (path: string) => void): ReactNode {
  const shell = window.soguemShell;
  if (!shell) return null;
  const choose = kind === "directory" ? shell.chooseDirectory : shell.chooseFile;
  return <Button onClick={() => void choose(current === "" ? undefined : current).then((path) => { if (path) apply(path); })}>{t("Choose…")}</Button>;
}

export function useReadiness(settings: Settings | null) {
  const setup = JSON.stringify(useTopic<SettingsSetupStateValue>("settings.setup") ?? null);
  const check = useQuery<SettingsCheckValue>("settings.check", settings === null ? null : { settings }, [setup]);
  const { refetch } = check;
  useEffect(() => {
    window.addEventListener("focus", refetch);
    return () => window.removeEventListener("focus", refetch);
  }, [refetch]);
  const last = useRef<SettingsCheckValue | undefined>(undefined);
  if (settings === null) last.current = undefined;
  else if (check.data) last.current = check.data;
  return { ...check, data: last.current };
}

export function ReadinessRows(props: { items: readonly SettingsCheckItem[]; settings: Settings }) {
  return (
    <>
      <List density="balanced" edge="flush" className="readiness-list">
        {props.items.map((item) => {
          const running = item.setup?.state === "running";
          const failed = item.setup?.state === "failed";
          return (
            <ListItem
              key={`${item.label}:${item.modules.join(",")}`} align="first-line" className="readiness-row" data-ok={item.ok}
              startContent={(
                <span className="readiness-mark">
                  {running
                    ? <Spinner size={12} />
                    : <StatusDot variant={item.ok ? "success" : failed ? "error" : "warning"} label={item.ok ? t("Ready") : failed ? t("Install failed") : t("Missing")} />}
                </span>
              )}
              label={item.label}
              description={(
                <span className="readiness-body">
                  <span className="selectable readiness-detail">{item.detail}</span>
                  {item.command !== undefined && (
                    <span className="readiness-command">
                      <code className="selectable">{item.command}</code>
                      <CopyButton text={item.command} />
                    </span>
                  )}
                </span>
              )}
              endContent={(item.setup !== undefined || item.command !== undefined) && (
                <span className="readiness-actions">
                  {item.setup !== undefined && <SetupButton offer={item.setup} />}
                  {item.command !== undefined && <TerminalButton settings={props.settings} command={item.command} />}
                </span>
              )}
            />
          );
        })}
      </List>
    </>
  );
}

function TerminalButton(props: { settings: Settings; command: string }) {
  const start = useIntent("settings.terminal", `settings.terminal:${props.command}`);
  const [failure, setFailure] = useState<string>();
  return (
    <Tooltip label={failure ?? t("Opens a Terminal window to run this command. When you come back to this window, it checks again.")}>
      <Button
        size="sm" pending={start.pending}
        onClick={() => {
          setFailure(undefined);
          start.run({ settings: props.settings, command: props.command }).catch((error: unknown) => setFailure(errorMessage(error)));
        }}
      >
        {t("Run in Terminal")}
      </Button>
    </Tooltip>
  );
}

function SetupButton(props: { offer: SettingsSetupOffer }) {
  const { offer } = props;
  const start = useIntent("settings.setup", `settings.setup:${offer.id}`);
  const running = offer.state === "running";
  return (
    <Tooltip label={offer.note}>
      <Button size="sm" pending={start.pending || running} onClick={() => void start.run({ id: offer.id })}>
        {running ? t("Installing") : offer.state === "failed" ? t("Try again") : t("Install")}
      </Button>
    </Tooltip>
  );
}
