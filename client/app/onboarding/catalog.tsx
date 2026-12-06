import { createContext, useContext, useId, useState, type ReactNode } from "react";
import { PenLine } from "lucide-react";
import { Banner, Field, HStack, List, StackItem, Text, VStack } from "../../core/designsystem/ui/index.ts";
import type { JSONValue } from "../../../shared/session/json-value.ts";
import type { A2UIComponent } from "../../../shared/genui/a2ui/messages.ts";
import type {
  AppStateValue, ModuleID, SettingsCheckItem, SettingsStateValue,
  SettingsFormStateValue,
} from "../../../shared/protocol/app.ts";
import type { OnboardingChecklistRow } from "../../../shared/protocol/onboarding.ts";
import { THEME_MODES } from "../../../shared/models/integration-settings.ts";
import { Button, Collapsible, Spinner, TextField } from "../../core/designsystem/index.ts";
import { useTopic } from "../../core/data/hooks.ts";
import { readPointer } from "../../../shared/genui/a2ui/pointer.ts";
import { isBinding } from "../../../shared/genui/a2ui/messages.ts";
import { applyTheme } from "../../core/designsystem/theme/theme.ts";
import { BASIC_RENDERERS, textOf, type A2UIRegistry, type A2UIRenderContext } from "../../core/genui/a2ui/index.ts";
import { ReadinessRows, ThemePicker, toggled, useReadiness, useSuggestions, type Suggestions } from "../settings/pickers.tsx";
import { pickPath } from "../settings/pickers.tsx";
import { FEATURE_GROUPS, FeatureItem } from "./form.tsx";
import { missingReadiness } from "../../../shared/onboarding/checklist.ts";
import { useStarter } from "./start.tsx";
import { ChecklistRows, ModuleChips } from "./summary.tsx";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

type Settings = SettingsStateValue;

export interface OnboardingCatalogValue {
  app: AppStateValue;
  draft: Settings;
  checklist: readonly OnboardingChecklistRow[];
  onForm: (step: "features" | "values" | "check") => void;
}

const CatalogContext = createContext<OnboardingCatalogValue | null>(null);

export function OnboardingCatalogProvider(props: { value: OnboardingCatalogValue; children: ReactNode }) {
  return <CatalogContext.Provider value={props.value}>{props.children}</CatalogContext.Provider>;
}

function useCatalog(): OnboardingCatalogValue & { suggest: Suggestions } {
  const value = useContext(CatalogContext);
  if (value === null) throw new Error("온보딩 부품은 OnboardingCatalogProvider 안에서 그린다");
  const suggest = useSuggestions(value.draft);
  return { ...value, suggest };
}

type Props = { component: A2UIComponent; ctx: A2UIRenderContext };

function current<T extends JSONValue>(ctx: A2UIRenderContext, component: A2UIComponent, fallback: T): JSONValue {
  return ctx.bound(component) ?? fallback;
}

function strings(value: JSONValue): string[] {
  return Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === "string") : [];
}

function ModulePicker({ component, ctx }: Props) {
  const { app, draft } = useCatalog();
  const value = strings(current(ctx, component, draft.modules)) as ModuleID[];
  const initial = isBinding(component.value) ? readPointer(ctx.surface.dataModel, component.value.path) : undefined;
  const featured = initial === undefined ? value : strings(initial) as ModuleID[];
  const reasons = component.reasons !== null && typeof component.reasons === "object" && !Array.isArray(component.reasons) ? component.reasons : {};
  const flip = (id: ModuleID, on: boolean) => ctx.bind(component, toggled(app.modules, value, id, on));
  const shown = (feature: (typeof FEATURE_GROUPS)[number]["features"][number]) =>
    featured.includes(feature.module) || feature.children.some((child) => featured.includes(child));
  const groups = FEATURE_GROUPS.map((group) => ({ ...group, features: group.features.filter((feature) => !shown(feature)) }))
    .filter((group) => group.features.length > 0);
  const chosen = FEATURE_GROUPS.flatMap((group) => group.features).filter(shown);
  const rest = groups.reduce((count, group) => count + group.features.length, 0);
  const restOn = groups.flatMap((group) => group.features).filter((feature) => value.includes(feature.module) || feature.children.some((child) => value.includes(child))).length;
  return (
    <VStack gap={3}>
      {chosen.length === 0 ? <Note>{t("No features turned on yet.")}</Note> : (
        <List edge="flush">
          {chosen.map((feature) => {
            const reason = reasons[feature.module];
            return (
              <FeatureItem
                key={feature.module} feature={feature} modules={app.modules} value={value} disabled={ctx.locked}
                onFlip={ctx.locked ? () => undefined : flip} {...(typeof reason === "string" ? { note: reason } : {})}
              />
            );
          })}
        </List>
      )}
      {!ctx.locked && rest > 0 && (
        <Collapsible
          title={restOn > 0
            ? t("{rest, plural, one {# other feature} other {# other features}} · {restOn} on", { rest, restOn })
            : t("{rest, plural, one {# other feature} other {# other features}}", { rest })}
        >
          <VStack gap={4} paddingBlockStart={2}>
            {groups.map((group) => (
              <VStack key={group.id} gap={1}>
                <Text type="label" color="secondary">{group.title}</Text>
                <List edge="flush">
                  {group.features.map((feature) => <FeatureItem key={feature.module} feature={feature} modules={app.modules} value={value} onFlip={flip} />)}
                </List>
              </VStack>
            ))}
          </VStack>
        </Collapsible>
      )}
    </VStack>
  );
}

function Note(props: { children: ReactNode }) {
  return <Text type="supporting" color="secondary" as="div" className="ob-keep">{props.children}</Text>;
}

const PATH_LABELS: Record<string, { label: string; hint: string; kind: "file" | "directory" }> = {
  claudeExecutable: {
    label: t("claude path"),
    hint: t("Sessions and meeting summaries use this executable. Enter an absolute path."),
    kind: "file",
  },
  agyExecutable: {
    label: t("agy path"),
    hint: t("Choosing an Antigravity model uses this executable. Enter an absolute path."),
    kind: "file",
  },
  vaultPath: {
    label: t("vault folder"),
    hint: t("The folder the wiki tab reads. Leave empty to use llm-wiki in the soguem repo."),
    kind: "directory",
  },
  soguemRepoPath: {
    label: t("soguem repo"),
    hint: t("The new session menu offers the folders next to this repo. You can leave it empty."),
    kind: "directory",
  },
};

function fieldName(component: A2UIComponent): string {
  return typeof component.field === "string" ? component.field : "";
}

function draftText(draft: Settings, field: string): string {
  const value = (draft as unknown as Record<string, unknown>)[field];
  return typeof value === "string" ? value : "";
}

function FieldShell(props: { component: A2UIComponent; ctx: A2UIRenderContext; label: string; hint: string; children: (id: string) => ReactNode }) {
  const id = useId();
  const label = textOf(props.ctx, props.component.label) || props.label;
  return (
    <Field label={label} inputID={id} {...(props.hint === "" ? {} : { description: props.hint })}>
      <HStack gap={2} vAlign="center" className="ob-entry">{props.children(id)}</HStack>
    </Field>
  );
}

function PathField({ component, ctx }: Props) {
  const { draft } = useCatalog();
  const field = fieldName(component);
  const look = PATH_LABELS[field] ?? { label: field, hint: "", kind: "directory" as const };
  const value = current(ctx, component, draftText(draft, field));
  const text = typeof value === "string" ? value : "";
  return (
    <FieldShell component={component} ctx={ctx} label={look.label} hint={look.hint}>
      {(id) => (
        <>
          <TextField id={id} aria-label={look.label} value={text} disabled={ctx.locked} onChange={(next) => ctx.bind(component, next)} />
          {!ctx.locked && pickPath(look.kind, text.startsWith("/") ? text : "", (path) => ctx.bind(component, path))}
        </>
      )}
    </FieldShell>
  );
}

function SecretField({ component, ctx }: Props) {
  const { draft } = useCatalog();
  const field = fieldName(component);
  const value = current(ctx, component, draftText(draft, field));
  return (
    <FieldShell
      component={component} ctx={ctx} label={t("Calendar ICS URL")}
      hint={t("The calendar tab reads this feed. What you enter isn't sent to the conversation.")}
    >
      {(id) => (
        <TextField
          id={id} aria-label={t("Calendar ICS URL")} type="password" autoComplete="off" value={typeof value === "string" ? value : ""} disabled={ctx.locked}
          onChange={(next) => ctx.bind(component, next)}
        />
      )}
    </FieldShell>
  );
}

function ReadinessList() {
  const { draft } = useCatalog();
  const readiness = useReadiness(draft);
  const items: readonly SettingsCheckItem[] | undefined = readiness.data?.items;
  if (items === undefined) return readiness.error ? <Note>{readiness.error}</Note> : <Spinner size={14} />;
  if (items.length === 0) return <Note>{t("The features you chose need nothing extra.")}</Note>;
  const missing = items.filter((item) => !item.ok).length;
  return (
    <VStack gap={2}>
      <Note>
        {missing === 0
          ? t("Everything is ready ({itemsCount, plural, one {# item} other {# items}}).", { itemsCount: items.length })
          : t("{missing} of {itemsCount} missing. You can start even if something is missing.", { missing, itemsCount: items.length })}
      </Note>
      <ReadinessRows items={items} settings={draft} />
    </VStack>
  );
}

function ThemeField({ component, ctx }: Props) {
  const { draft } = useCatalog();
  const form = useTopic<SettingsFormStateValue>("settings.form");
  const raw = current(ctx, component, { mode: draft.theme.mode });
  const object = raw !== null && typeof raw === "object" && !Array.isArray(raw) ? raw : {};
  const theme = {
    mode: (THEME_MODES as readonly unknown[]).includes(object.mode) ? object.mode as Settings["theme"]["mode"] : draft.theme.mode,
  };
  return (
    <div className="dialog-form ob-theme" aria-disabled={ctx.locked || undefined}>
      <ThemePicker
        size="sm" value={theme} form={form}
        onChange={(next) => {
          if (ctx.locked) return;
          applyTheme(next);
          ctx.bind(component, { mode: next.mode });
        }}
      />
    </div>
  );
}

function StartCard({ ctx }: Props) {
  const { app, draft, checklist, onForm } = useCatalog();
  const readiness = useReadiness(draft);
  const starter = useStarter();
  const [failure, setFailure] = useState<string>();
  const missing = readiness.data === undefined ? undefined : missingReadiness(readiness.data.items).length;
  const empty = checklist.filter((row) => row.state === "empty").length;
  const gaps = [
    empty > 0 ? t("{empty, plural, one {# empty field} other {# empty fields}}", { empty }) : "",
    missing !== undefined && missing > 0 ? t("{missing, plural, one {# missing requirement} other {# missing requirements}}", { missing }) : "",
  ].filter(Boolean).join(" · ");
  return (
    <VStack gap={4}>
      <VStack gap={2}>
        <Text type="label" color="secondary">{t("Features to turn on ({modulesCount})", { modulesCount: draft.modules.length })}</Text>
        <ModuleChips app={app} modules={draft.modules} />
      </VStack>
      {checklist.length > 0 && (
        <VStack gap={1}>
          <Text type="label" color="secondary">{t("Connections")}</Text>
          <ChecklistRows rows={checklist} />
        </VStack>
      )}
      {gaps !== "" && (
        <Banner
          status="warning" title={gaps} description={t("Fill them in now, or in Settings after you start.")}
          endContent={!ctx.locked && <Button size="sm" onClick={() => onForm(empty > 0 ? "values" : "check")}><PenLine size={12} />{t("Fill in form")}</Button>}
        />
      )}
      {failure !== undefined && <Text type="supporting" as="div" className="a2ui-failure selectable">{failure}</Text>}
      <HStack gap={3} vAlign="center">
        <StackItem size="fill"><Note>{t("You can change everything you choose later in Settings.")}</Note></StackItem>
        <Button
          variant="primary" disabled={draft.modules.length === 0 || ctx.locked || starter.starting} pending={starter.pending || starter.starting}
          onClick={() => {
            setFailure(undefined);
            starter.start().catch((error: unknown) => setFailure(errorMessage(error)));
          }}
        >
          {starter.pending || starter.starting ? t("Starting…") : t("Start")}
        </Button>
      </HStack>
    </VStack>
  );
}

export const ONBOARDING_RENDERERS: A2UIRegistry = {
  ...BASIC_RENDERERS,
  ModulePicker: (props) => <ModulePicker {...props} />,
  PathField: (props) => <PathField {...props} />,
  SecretField: (props) => <SecretField {...props} />,
  ReadinessList: () => <ReadinessList />,
  ThemePicker: (props) => <ThemeField {...props} />,
  StartCard: (props) => <StartCard {...props} />,
};

