import { useState, type ReactNode } from "react";
import { CircleAlert, CircleCheck, CircleDashed } from "lucide-react";
import { Badge, Heading, HStack, List, ListItem, StackItem, Text, VStack } from "../../core/designsystem/ui/index.ts";
import type {
  AppStateValue, SettingsStateValue,
  SettingsFormStateValue,
} from "../../../shared/protocol/app.ts";
import type { OnboardingChecklistRow } from "../../../shared/protocol/onboarding.ts";
import { Button, Dialog, InlineError, Spinner } from "../../core/designsystem/index.ts";
import { useTopic } from "../../core/data/hooks.ts";
import { ReadinessRows, ThemePicker, featureLook, useReadiness } from "../settings/pickers.tsx";
import { FEATURE_GROUPS } from "./form.tsx";
import { missingReadiness } from "../../../shared/onboarding/checklist.ts";
import { useStarter } from "./start.tsx";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

type Settings = SettingsStateValue;

const STATE_TEXT: Record<OnboardingChecklistRow["state"], string> = {
  filled: t("Filled"), empty: t("Empty"), optional: t("Left empty"), fallback: t("Default"),
};

function StateMark(props: { state: "filled" | "empty" | "idle" }) {
  const Icon = props.state === "filled" ? CircleCheck : props.state === "empty" ? CircleAlert : CircleDashed;
  return <Icon size={16} className="ob-state-mark" data-state={props.state} aria-hidden />;
}

export function ChecklistRows(props: { rows: readonly OnboardingChecklistRow[] }) {
  return (
    <List density="compact" edge="flush" className="ob-checklist">
      {props.rows.map((row) => {
        const note = row.note ?? (row.value === undefined || row.state !== "filled" ? STATE_TEXT[row.state] : "");
        return (
          <ListItem
            key={row.field} align="first-line"
            startContent={<StateMark state={row.state === "filled" ? "filled" : row.state === "empty" ? "empty" : "idle"} />}
            label={<span className="truncate" title={row.uses === "" ? undefined : t("Used by: {uses}", { uses: row.uses })}>{row.label}</span>}
            description={(
              <span className="ob-check-value" data-state={row.state}>
                {row.value !== undefined && <span className="mono selectable ob-check-text">{row.value}</span>}
                {note !== "" && <span className="ob-check-note">{note}</span>}
              </span>
            )}
          />
        );
      })}
    </List>
  );
}

export function ModuleChips(props: { app: AppStateValue; modules: readonly Settings["modules"][number][] }) {
  const features = FEATURE_GROUPS.flatMap((group) => group.features);
  return (
    <HStack gap={1} wrap="wrap" className="ob-chips">
      {props.modules.map((id) => {
        const feature = features.find((each) => each.module === id);
        const { title, icon: Icon } = featureLook({ module: id, ...(feature?.section === undefined ? {} : { section: feature.section }) }, props.app.modules);
        return <Badge key={id} variant="neutral" icon={<Icon size={12} />} label={title} />;
      })}
    </HStack>
  );
}

function Part(props: { title: string; trailing?: ReactNode; children: ReactNode }) {
  return (
    <VStack as="section" gap={2}>
      <HStack gap={2} vAlign="center" className="ob-part-head">
        <StackItem size="fill"><Heading level={4} accessibilityLevel={3}>{props.title}</Heading></StackItem>
        {props.trailing}
      </HStack>
      {props.children}
    </VStack>
  );
}

function Note(props: { children: ReactNode }) {
  return <Text type="supporting" color="secondary" as="div" className="ob-keep">{props.children}</Text>;
}

export function SetupSummary(props: {
  app: AppStateValue;
  draft: Settings;
  checklist: readonly OnboardingChecklistRow[];
  onForm: (step: "features" | "values" | "check") => void;
  onTheme: (theme: Settings["theme"]) => void;
}) {
  const { app, draft, checklist } = props;
  const readiness = useReadiness(draft);
  const form = useTopic<SettingsFormStateValue>("settings.form");
  const starter = useStarter();
  const [failure, setFailure] = useState<string>();
  const [dialog, setDialog] = useState<"readiness" | "theme" | null>(null);
  const items = readiness.data?.items ?? [];
  const machine = items.filter((item) => item.field === undefined);
  const missing = missingReadiness(items);
  const empty = checklist.filter((row) => row.state === "empty").length;
  const mode = form?.themeModeOptions.find((option) => option.value === draft.theme.mode)?.label ?? draft.theme.mode;
  const none = draft.modules.length === 0;
  return (
    <VStack as="aside" height="100%" className="ob-summary" aria-label={t("Setup summary")}>
      <StackItem size="fill" className="ob-summary-scroll">
        <VStack gap={6} padding={4}>
          <VStack gap={0.5}>
            <Heading level={3} accessibilityLevel={2}>{t("Setup summary")}</Heading>
            <Note>{t("What you choose in the conversation collects here")}</Note>
          </VStack>
          <Part
            title={t("Features to turn on ({modulesCount})", { modulesCount: draft.modules.length })}
            trailing={<Button variant="link" size="sm" onClick={() => props.onForm("features")}>{t({ message: "Edit", context: "onboarding" })}</Button>}
          >
            {none ? <Note>{t("No features turned on yet.")}</Note> : <ModuleChips app={app} modules={draft.modules} />}
          </Part>
          {checklist.length > 0 && (
            <Part
              title={t("Connections")}
              trailing={<Button variant="link" size="sm" onClick={() => props.onForm("values")}>{t("Edit in form")}</Button>}
            >
              <ChecklistRows rows={checklist} />
              {empty > 0 && (
                <Note>
                  {t("You can fill in the {empty, plural, one {# empty field} other {# empty fields}} in Settings after you start.", { empty })}
                </Note>
              )}
            </Part>
          )}
          <Part
            title={t("Requirements")}
            trailing={items.length > 0 ? <Button variant="link" size="sm" onClick={() => setDialog("readiness")}>{t("View")}</Button> : undefined}
          >
            {readiness.data === undefined
              ? <Spinner size={12} />
              : (
                <Note>
                  {machine.length === 0 ? t("Nothing extra is needed.")
                    : missing.length === 0 ? t("Everything is ready ({machineCount, plural, one {# item} other {# items}}).", { machineCount: machine.length })
                    : t("{missingCount} of {machineCount} missing.", { missingCount: missing.length, machineCount: machine.length })}
                </Note>
              )}
          </Part>
          <Part title={t("Appearance")} trailing={<Button variant="link" size="sm" onClick={() => setDialog("theme")}>{t("Change")}</Button>}>
            <Note>{mode}</Note>
          </Part>
        </VStack>
      </StackItem>
      <VStack gap={2} padding={4} className="ob-summary-foot">
        {failure !== undefined && <InlineError message={failure} />}
        <Button
          variant="primary" disabled={none || starter.starting} pending={starter.pending || starter.starting}
          onClick={() => {
            setFailure(undefined);
            starter.start().catch((error: unknown) => setFailure(errorMessage(error)));
          }}
        >
          {t("Start with these settings")}
        </Button>
        <Text type="supporting" color="secondary" as="div" justify="center">{t("You can change everything you choose later in Settings.")}</Text>
      </VStack>
      <Dialog open={dialog === "readiness"} onClose={() => setDialog(null)} title={t("Requirements")} width={640} actions={<Button variant="primary" onClick={() => setDialog(null)}>{t("Close")}</Button>}>
        <div className="dialog-form">
          <Note>
            {t("You can start even if something is missing. Once you start, the app installs the knowledge search, transcription, speaker separation and document extraction models in the background. Fill in the rest right there with the button at the end of each row.")}
          </Note>
          <ReadinessRows items={items} settings={draft} />
        </div>
      </Dialog>
      <Dialog open={dialog === "theme"} onClose={() => setDialog(null)} title={t("Appearance")} width={480} actions={<Button variant="primary" onClick={() => setDialog(null)}>{t("Close")}</Button>}>
        <div className="dialog-form">
          <ThemePicker size="sm" value={draft.theme} form={form} onChange={props.onTheme} />
        </div>
      </Dialog>
    </VStack>
  );
}
