import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { useEntryAnimation } from "../../core/designsystem/ui/index.ts";
import { Heading, Text, VStack } from "../../core/designsystem/ui/index.ts";
import type { AppStateValue, SettingsFormStateValue } from "../../../shared/protocol/app.ts";
import { ONBOARDING_CHAT_TOPIC, ONBOARDING_INTENTS, type OnboardingChatValue } from "../../../shared/protocol/onboarding.ts";
import { useCore, useTopic } from "../../core/data/hooks.ts";
import { applyTheme } from "../../core/designsystem/theme/theme.ts";
import { cn } from "../../core/designsystem/cn.ts";
import { currentLocale, t } from "../../../shared/i18n.ts";
import { OnboardingChatView } from "./chat.tsx";
import { useDraft } from "./draft.ts";
import { onboardingFixtureStage, type OnboardingStage } from "./fixture-route.ts";
import { OnboardingForm, type FormStepID } from "./form.tsx";
import { AppMark } from "./mark.tsx";
import { StarterProvider, useStarterValue } from "./start.tsx";
import { ModuleChips } from "./summary.tsx";
import { StyleScreen, WelcomeScreen } from "./welcome.tsx";
import "../settings/settings.css";
import "./onboarding.css";

type Mode = "chat" | "form";

function Place(props: { children: ReactNode }) {
  const entry = useEntryAnimation("fadeIn");
  return <div className={cn("ob-root", entry)}>{props.children}</div>;
}

function Opening(props: { app: AppStateValue; modules: readonly AppStateValue["modules"][number]["id"][] }) {
  return (
    <VStack gap={3} hAlign="center" vAlign="center" height="100%" padding={6} className="ob-page ob-opening">
      <AppMark size={72} motion="working" />
      <VStack gap={1} hAlign="center">
        <Heading level={1}>{t("You're all set")}</Heading>
        <Text type="body" color="secondary" as="p" justify="center">
          {t("Opening soguem with {modulesCount, plural, one {# feature} other {# features}} turned on. One moment.", { modulesCount: props.modules.length })}
        </Text>
      </VStack>
      <ModuleChips app={props.app} modules={props.modules} />
    </VStack>
  );
}

export function OnboardingView(props: { app: AppStateValue }) {
  const chat = useTopic<OnboardingChatValue>(ONBOARDING_CHAT_TOPIC);
  const form = useTopic<SettingsFormStateValue>("settings.form");
  const { draft, change } = useDraft();
  const [stage, setStage] = useState<OnboardingStage>(() => onboardingFixtureStage() ?? "welcome");
  const [mode, setMode] = useState<Mode>();
  const [formStep, setFormStep] = useState<FormStepID>();
  const client = useCore();
  const starter = useStarterValue();

  useEffect(() => {
    void client.intent(ONBOARDING_INTENTS.open, {}).catch(() => undefined);
  }, [client]);

  const themeMode = draft?.theme.mode;
  useEffect(() => {
    if (themeMode !== undefined) applyTheme({ mode: themeMode });
  }, [themeMode]);

  const availability = chat?.availability;
  const resumed = useRef(false);
  useEffect(() => {
    if (resumed.current || chat === undefined) return;
    resumed.current = true;
    const answered = chat.items.some((item) => item.kind === "human" || item.kind === "action");
    if (answered && stage === "welcome") setStage("setup");
  }, [chat, stage]);

  const prewarmed = useRef(false);
  useEffect(() => {
    if (prewarmed.current || stage === "welcome" || availability?.state !== "ready" || chat?.status !== "idle" || mode === "form") return;
    prewarmed.current = true;
    void client.intent(ONBOARDING_INTENTS.chatStart, {}).catch(() => undefined);
  }, [client, stage, availability?.state, chat?.status, mode]);

  const toForm = useCallback((step?: FormStepID) => {
    setFormStep(step);
    setMode("form");
  }, []);
  const next = useCallback(() => setStage("style"), []);

  const shown: Mode = mode ?? (availability?.state === "ready" ? "chat" : "form");
  let body;
  if (starter.starting && draft !== undefined) {
    body = <Opening key="opening" app={props.app} modules={draft.modules} />;
  } else if (stage === "welcome") {
    body = (
      <WelcomeScreen
        key="welcome" availability={availability} locale={draft?.locale ?? currentLocale()}
        onLocale={(locale) => change({ locale })} onNext={next}
      />
    );
  } else if (stage === "style" && draft !== undefined) {
    body = (
      <StyleScreen
        key="style" theme={draft.theme} form={form} availability={availability}
        onTheme={(theme) => change({ theme })} onBack={() => setStage("welcome")}
        onSetup={(chosen) => {
          setMode(chosen);
          setStage("setup");
        }}
      />
    );
  } else if (shown === "chat" && chat !== undefined && availability?.state === "ready") {
    body = <OnboardingChatView key="chat" app={props.app} chat={chat} onForm={toForm} />;
  } else {
    body = (
      <OnboardingForm
        key={`form:${formStep ?? ""}`} app={props.app} {...(formStep === undefined ? {} : { initialStep: formStep })}
        {...(availability?.state === "ready" ? { onChat: () => setMode("chat") } : {})}
        {...(availability?.state === "unavailable" ? { chatNote: availability.reason } : {})}
      />
    );
  }
  const place = starter.starting ? "opening" : stage === "setup" ? `setup:${shown}` : stage;
  return (
    <StarterProvider value={starter}>
      <Place key={place}>{body}</Place>
    </StarterProvider>
  );
}
