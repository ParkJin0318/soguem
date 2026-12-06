import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { MessagesSquare, Palette } from "lucide-react";
import {
  Badge, Field, FormLayout, Grid, Heading, HStack, Layout, LayoutContent, LayoutFooter, LayoutHeader, List, ListItem, SelectableCard,
  StackItem, Step, Stepper, Switch, Text, VStack,
} from "../../core/designsystem/ui/index.ts";
import type {
  AppModuleValue, AppStateValue, ModuleID, SettingsStateValue,
  SettingsFormStateValue,
} from "../../../shared/protocol/app.ts";
import { SUGGESTED_MODULES } from "../../../shared/onboarding/defaults.ts";
import { categorySidebar, featureTree, type FeatureNode } from "../../../shared/sidebar.ts";
import { Button, ComboField, Dialog, InlineError, Spinner, TextField } from "../../core/designsystem/index.ts";
import { useTopic } from "../../core/data/hooks.ts";
import { ReadinessRows, ThemePicker, featureLook, toggled, useReadiness, useSuggestions } from "../settings/pickers.tsx";
import { pickPath } from "../settings/pickers.tsx";
import "../settings/settings.css";
import { useDraft } from "./draft.ts";
import { AppMark } from "./mark.tsx";
import { useStarter } from "./start.tsx";
import "./onboarding.css";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

type Settings = SettingsStateValue;

const SUGGESTED: Settings["modules"] = [...SUGGESTED_MODULES];

export type FormStepID = "features" | "values" | "check";
type StepID = FormStepID;

const STEPS: readonly { id: StepID; title: string; heading: string; lead: string }[] = [
  {
    id: "features", title: t("Choose features"), heading: t("Which features do you want to use?"),
    lead: t("Only the features you turn on get a tab in the sidebar and run in the background. Features you leave off have no tab and don't run."),
  },
  {
    id: "values", title: t("Connect"), heading: t("Check the values your chosen features use"),
    lead: t("Values found on this Mac are already filled in. You can fill in empty fields in Settings after you start."),
  },
  {
    id: "check", title: t("Check setup"), heading: t("Checking whether this Mac is ready"),
    lead: t("You can start even if something is missing. Once you start, the app installs the knowledge search, transcription, speaker separation and document extraction models in the background."),
  },
];

export const FEATURE_GROUPS = featureTree(categorySidebar());

const FOOT_ZONE = { flexBasis: 0, minWidth: 0 } as const;

export function OnboardingForm(props: {
  app: AppStateValue;
  onChat?: () => void;
  chatNote?: string;
  initialStep?: FormStepID;
}) {
  const form = useTopic<SettingsFormStateValue>("settings.form");
  const { draft, change: patchDraft, error: draftError } = useDraft();
  const [step, setStep] = useState(() => Math.max(0, STEPS.findIndex((each) => each.id === props.initialStep)));
  const [direction, setDirection] = useState<1 | -1>(1);
  const [customChoice, setCustom] = useState<boolean>();
  const custom = customChoice ?? (draft !== undefined && draft.modules.join(",") !== SUGGESTED.join(","));
  const [error, setError] = useState<string | undefined>();
  const [themeOpen, setThemeOpen] = useState(false);
  const starter = useStarter();
  const starting = starter.starting;
  const suggest = useSuggestions(draft ?? null);
  const readiness = useReadiness(draft ?? null);
  const scroll = useRef<HTMLDivElement>(null);

  useEffect(() => {
    scroll.current?.scrollTo({ top: 0 });
  }, [step]);

  if (draft === undefined) return <div className="ob-page ob-loading"><Spinner /></div>;
  const change = (patch: Partial<Settings>) => patchDraft(patch);
  const on = (...ids: Settings["modules"]) => ids.some((id) => draft.modules.includes(id));
  const none = draft.modules.length === 0;
  const current = STEPS[step]!;
  const last = step === STEPS.length - 1;

  const go = (next: number) => {
    if (next > 0 && none) return;
    setDirection(next > step ? 1 : -1);
    setStep(next);
  };
  const start = () => {
    setError(undefined);
    starter.start().catch((reason: unknown) => setError(errorMessage(reason)));
  };

  const items = readiness.data?.items;
  const missing = items?.filter((item) => !item.ok).length;
  const summaries: Record<StepID, string | undefined> = {
    features: none ? t("None chosen yet") : t("{modulesCount} on", { modulesCount: draft.modules.length }),
    values: undefined,
    check: missing === undefined || none ? undefined : missing === 0 ? t("All set") : t("{missing} missing", { missing }),
  };

  const bodies: Record<StepID, () => ReactNode> = {
    features: () => (
      <FeaturesStep
        modules={props.app.modules} value={draft.modules} custom={custom}
        onCustom={(next) => {
          setCustom(next);
          if (!next) change({ modules: SUGGESTED });
        }}
        onChange={(modules) => change({ modules })}
      />
    ),
    values: () => <ValuesStep draft={draft} on={on} suggest={suggest} change={change} />,
    check: () => (
      <Group title={t("Setup status")}>
        {items === undefined ? (
          readiness.error ? <Note>{readiness.error}</Note> : <Spinner size={14} />
        ) : items.length === 0 ? (
          <Note>{t("The features you chose need nothing extra.")}</Note>
        ) : (
          <>
            <Note>
              {missing === 0
                ? t("Everything is ready ({itemsCount, plural, one {# item} other {# items}}).", { itemsCount: items.length })
                : t("{missing} of {itemsCount} missing. Use the button at the end of a row to fill it in right there.", { missing, itemsCount: items.length })}
            </Note>
            <ReadinessRows items={items} settings={draft} />
          </>
        )}
      </Group>
    ),
  };

  const problem = error ?? draftError;
  return (
    <>
      <Layout
        height="fill" contentWidth={720} padding={5} defaultHasDividers className="ob-page"
        header={(
          <LayoutHeader hasDivider={false} className="ob-head">
            <VStack gap={4}>
              <HStack gap={3} vAlign="center">
                <AppMark size={28} />
                <StackItem size="fill">
                  <VStack gap={0.5}>
                    <Heading level={1}>{t("First-time setup")}</Heading>
                    {props.chatNote !== undefined && <Note>{props.chatNote}</Note>}
                  </VStack>
                </StackItem>
                <Button variant="ghost" onClick={() => setThemeOpen(true)}><Palette size={16} />{t("Appearance")}</Button>
                {props.onChat !== undefined && <Button onClick={props.onChat}><MessagesSquare size={16} />{t("Set up by chat")}</Button>}
              </HStack>
              <Stepper activeStep={step} onStepClick={go} label={t("Setup steps")} density="balanced" indicatorPosition="on-track">
                {STEPS.map((each, index) => (
                  <Step key={each.id} step={index} label={each.title} description={summaries[each.id]} isDisabled={index > 0 && none} />
                ))}
              </Stepper>
            </VStack>
          </LayoutHeader>
        )}
        content={(
          <LayoutContent ref={scroll}>
            <VStack gap={4}>
              {props.app.error && <InlineError message={props.app.error} />}
              <div key={current.id} className="ob-step" data-direction={direction > 0 ? "forward" : "back"}>
                <VStack gap={6}>
                  <VStack gap={1}>
                    <Heading level={2} className="ob-keep">{current.heading}</Heading>
                    <Note>{current.lead}</Note>
                  </VStack>
                  {bodies[current.id]()}
                </VStack>
              </div>
            </VStack>
          </LayoutContent>
        )}
        footer={(
          <LayoutFooter>
            <HStack gap={3} vAlign="center">
              <StackItem size="fill" style={FOOT_ZONE}>
                {problem !== undefined
                  ? <Text type="supporting" as="div" className="selectable ob-problem">{problem}</Text>
                  : <Note>
                      {last
                        ? t("Change the remaining values, such as skills, instructions and transcription language, in Settings after you start.")
                        : t("You can change everything you choose later in Settings.")}
                    </Note>}
              </StackItem>
              <Text type="supporting" color="secondary" hasTabularNumbers>{step + 1} / {STEPS.length}</Text>
              <StackItem size="fill" style={FOOT_ZONE}>
                <HStack gap={2} hAlign="end">
                  {step > 0 && <Button disabled={starting} onClick={() => go(step - 1)}>{t("Back")}</Button>}
                  {last ? (
                    <Button variant="primary" disabled={none || starting} pending={starter.pending || starting} onClick={start}>
                      {starter.pending || starting ? t("Starting…") : t("Start")}
                    </Button>
                  ) : (
                    <Button variant="primary" disabled={none} title={none ? t("Turn on at least one feature.") : undefined} onClick={() => go(step + 1)}>{t("Next")}</Button>
                  )}
                </HStack>
              </StackItem>
            </HStack>
          </LayoutFooter>
        )}
      />
      <Dialog open={themeOpen} onClose={() => setThemeOpen(false)} title={t("Appearance")} width={480} actions={<Button variant="primary" onClick={() => setThemeOpen(false)}>{t("Close")}</Button>}>
        <div className="dialog-form">
          <ThemePicker size="sm" value={draft.theme} form={form} onChange={(theme) => change({ theme })} />
        </div>
      </Dialog>
    </>
  );
}

function Note(props: { children: ReactNode }) {
  return <Text type="supporting" color="secondary" as="div" className="ob-keep">{props.children}</Text>;
}

function Group(props: { title: string; children: ReactNode }) {
  return (
    <VStack as="section" gap={2}>
      <Text as="h3" type="supporting" weight="medium" color="tertiary" className="m-0">{props.title}</Text>
      {props.children}
    </VStack>
  );
}

function FeaturesStep(props: {
  modules: readonly AppModuleValue[]; value: readonly ModuleID[]; custom: boolean;
  onCustom: (custom: boolean) => void; onChange: (value: ModuleID[]) => void;
}) {
  const { modules, value } = props;
  const look = (module: ModuleID) => {
    const feature = FEATURE_GROUPS.flatMap((group) => group.features).find((each) => each.module === module);
    return featureLook({ module, ...(feature?.section === undefined ? {} : { section: feature.section }) }, modules);
  };
  const flip = (id: ModuleID, next: boolean) => props.onChange(toggled(modules, value, id, next));
  return (
    <>
      <Grid columns={{ minWidth: 260 }} gap={3} role="group" aria-label={t("How to choose features")}>
        <SelectableCard label={t("Recommended set")} isSelected={!props.custom} padding={4} onChange={() => props.onCustom(false)}>
          <VStack gap={2}>
            <VStack gap={0.5}>
              <Text type="label">{t("Recommended set")}</Text>
              <Note>{t("Turns on only the features that work right away without outside accounts.")}</Note>
            </VStack>
            <HStack gap={1} wrap="wrap">
              {SUGGESTED.map((id) => {
                const { title, icon: Icon } = look(id);
                return <Badge key={id} variant="neutral" icon={<Icon size={12} />} label={title} />;
              })}
            </HStack>
          </VStack>
        </SelectableCard>
        <SelectableCard label={t("Pick your own")} isSelected={props.custom} padding={4} onChange={() => props.onCustom(true)}>
          <VStack gap={0.5}>
            <Text type="label">{t("Pick your own")}</Text>
            <Note>{t("Choose from {modulesCount} features, from sessions, meetings and wiki to developer tools.", { modulesCount: modules.length })}</Note>
          </VStack>
        </SelectableCard>
      </Grid>
      {!props.custom && (
        <Group title={t("Features to turn on")}>
          <List edge="flush">
            {SUGGESTED.map((id) => {
              const { title, icon, description } = look(id);
              return <FeatureRow key={id} icon={icon} title={title} description={description} />;
            })}
          </List>
        </Group>
      )}
      {props.custom && FEATURE_GROUPS.map((group) => (
        <Group key={group.id} title={group.title}>
          <List edge="flush">
            {group.features.map((feature) => (
              <FeatureItem key={feature.module} feature={feature} modules={modules} value={value} onFlip={flip} />
            ))}
          </List>
        </Group>
      ))}
    </>
  );
}

function FeatureRow(props: {
  icon?: FeatureLookIcon; title: string; description: ReactNode; checked?: boolean; disabled?: boolean; onFlip?: (on: boolean) => void;
}) {
  const switchID = useId();
  const Icon = props.icon;
  const flip = props.onFlip;
  return (
    <ListItem
      className="ob-feature" data-on={props.checked ?? true} align="first-line"
      startContent={<span className="ob-feature-icon">{Icon !== undefined && <Icon size={16} aria-hidden />}</span>}
      label={flip === undefined ? props.title : <label htmlFor={switchID} className="ob-feature-label">{props.title}</label>}
      description={<span className="ob-keep">{props.description}</span>}
      {...(flip === undefined ? {} : {
        endContent: <Switch id={switchID} size="sm" label={props.title} isLabelHidden value={props.checked === true} isDisabled={props.disabled === true} onChange={(next) => flip(next)} />,
      })}
    />
  );
}

type FeatureLookIcon = ReturnType<typeof featureLook>["icon"];

export function FeatureItem(props: {
  feature: FeatureNode; modules: readonly AppModuleValue[]; value: readonly ModuleID[]; onFlip: (id: ModuleID, on: boolean) => void;
  note?: string;
  disabled?: boolean;
}) {
  const { feature, modules, value } = props;
  const { title, icon, description, needs } = featureLook(feature, modules);
  return (
    <>
      <FeatureRow
        icon={icon} title={title} checked={value.includes(feature.module)} disabled={props.disabled === true}
        description={(
          <>
            {description}{needs === "" ? "" : t(" Also turns on {needs}.", { needs })}
            {props.note !== undefined && <span className="ob-feature-note">{props.note}</span>}
          </>
        )}
        onFlip={(next) => props.onFlip(feature.module, next)}
      />
      {feature.children.map((id) => {
        const child = featureLook({ module: id }, modules);
        return (
          <FeatureRow
            key={id} title={child.title} description={child.description} checked={value.includes(id)} disabled={props.disabled === true}
            onFlip={(next) => props.onFlip(id, next)}
          />
        );
      })}
    </>
  );
}

function Entry(props: { label: string; hint?: string; help?: string; children: (id: string) => ReactNode }) {
  const id = useId();
  return (
    <Field label={props.label} inputID={id} {...(props.hint === undefined ? {} : { description: props.hint })} {...(props.help === undefined ? {} : { labelTooltip: props.help })}>
      <HStack gap={2} vAlign="center" className="ob-entry">{props.children(id)}</HStack>
    </Field>
  );
}

function ValuesStep(props: {
  draft: Settings; on: (...ids: Settings["modules"]) => boolean;
  suggest: ReturnType<typeof useSuggestions>; change: (patch: Partial<Settings>) => void;
}) {
  const { draft, on, suggest, change } = props;
  const claude = on("sessions", "meetings");
  const vault = on("wiki");
  const repo = on("sessions");
  const any = claude || vault || repo || on("calendar");
  const groups: ReactNode[] = [];
  if (claude) {
    groups.push(
      <Group key="claude" title={t("Agents")}>
        <FormLayout>
          <Entry
            label={t("claude path")} hint={t("Sessions and meeting summaries use this executable.")}
            help={t("A bare name may not be found on the GUI app's PATH. Enter an absolute path. You only need one of Claude Code and Antigravity.")}
          >
            {(id) => (
              <>
                <ComboField id={id} placeholder="claude" value={draft.claudeExecutable} options={suggest.claudeExecutable} onChange={(claudeExecutable) => change({ claudeExecutable })} />
                {pickPath("file", draft.claudeExecutable.startsWith("/") ? draft.claudeExecutable : "", (claudeExecutable) => change({ claudeExecutable }))}
              </>
            )}
          </Entry>
          <Entry
            label={t("agy path")}
            hint={t("Choosing an Antigravity model uses this executable. Leave empty if you don't have it.")}
            help={t("A bare name may not be found on the GUI app's PATH. Enter an absolute path.")}
          >
            {(id) => (
              <>
                <ComboField id={id} placeholder="agy" value={draft.agyExecutable} options={suggest.agyExecutable} onChange={(agyExecutable) => change({ agyExecutable })} />
                {pickPath("file", draft.agyExecutable.startsWith("/") ? draft.agyExecutable : "", (agyExecutable) => change({ agyExecutable }))}
              </>
            )}
          </Entry>
        </FormLayout>
      </Group>,
    );
  }
  if (vault || repo) {
    groups.push(
      <Group key="folders" title={t("Folders")}>
        <FormLayout>
          {vault && (
            <Entry label={t("vault folder")} hint={t("The folder the wiki tab reads.")} help={t("Leave empty to use llm-wiki in the soguem repo.")}>
              {(id) => (
                <>
                  <TextField id={id} aria-label={t("vault folder")} value={draft.vaultPath} onChange={(vaultPath) => change({ vaultPath })} />
                  {pickPath("directory", draft.vaultPath, (vaultPath) => change({ vaultPath }))}
                </>
              )}
            </Entry>
          )}
          {repo && (
            <Entry label={t("soguem repo")} hint={t("The new session menu offers the folders next to this repo. You can leave it empty.")}>
              {(id) => (
                <>
                  <TextField id={id} aria-label={t("soguem repo")} value={draft.soguemRepoPath} onChange={(soguemRepoPath) => change({ soguemRepoPath })} />
                  {pickPath("directory", draft.soguemRepoPath, (soguemRepoPath) => change({ soguemRepoPath }))}
                </>
              )}
            </Entry>
          )}
        </FormLayout>
      </Group>,
    );
  }
  if (on("calendar")) {
    groups.push(
      <Group key="calendar" title={t("Calendar")}>
        <FormLayout>
          <Entry label={t("Calendar ICS URL")} hint={t("The calendar tab reads this feed.")}>
            {(id) => <TextField id={id} aria-label={t("Calendar ICS URL")} type="password" autoComplete="off" value={draft.calendarICSURL} onChange={(calendarICSURL) => change({ calendarICSURL })} />}
          </Entry>
        </FormLayout>
      </Group>,
    );
  }
  return (
    <>
      {!any && <Note>{t("The features you chose need no values. Go on to the next step.")}</Note>}
      {groups}
    </>
  );
}
