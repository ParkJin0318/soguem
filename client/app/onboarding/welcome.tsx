import { useEffect, type CSSProperties, type ReactNode } from "react";
import { ArrowRight, CircleCheck, Info, ListChecks, MessagesSquare, Search, ShieldCheck } from "lucide-react";
import { Grid, Heading, HStack, Item, Layout, LayoutContent, LayoutFooter, LayoutHeader, SelectableCard, StackItem, Step, Stepper, Text, VStack } from "../../core/designsystem/ui/index.ts";
import type { SettingsStateValue, SettingsFormStateValue } from "../../../shared/protocol/app.ts";
import type { OnboardingChatAvailability } from "../../../shared/protocol/onboarding.ts";
import { Button, Select, Spinner } from "../../core/designsystem/index.ts";
import { SECTIONS } from "../../core/ui/sections.ts";
import { AppMark } from "./mark.tsx";
import { ThemePreview } from "../settings/pickers.tsx";
import { cn } from "../../core/designsystem/cn.ts";
import { LOCALES, LOCALE_NAMES, t, type Locale } from "../../../shared/i18n.ts";

type Theme = SettingsStateValue["theme"];

const HIGHLIGHTS: readonly { icon: typeof Search; title: string; body: string }[] = [
  {
    icon: SECTIONS.session.icon, title: t("Agent sessions in the app"),
    body: t("Open Claude Code and Antigravity sessions in the app and switch between them from the model list."),
  },
  {
    icon: SECTIONS.meetings.icon, title: t("Meeting notes from recordings"),
    body: t("Record calls, transcribe them and make summary notes."),
  },
  {
    icon: SECTIONS.git.icon, title: t("Line-by-line commits"),
    body: t("Pick changes line by line in local repositories to commit, and work with branches and history."),
  },
  {
    icon: Search, title: t("Context in one search"),
    body: t("Search wiki, meetings and past sessions by meaning from one index."),
  },
];

function Rise(props: { order: number; className?: string; children: ReactNode }) {
  const style = { "--ob-order": props.order } as CSSProperties;
  return <div className={cn("ob-rise", props.className)} style={style}>{props.children}</div>;
}

export function AgentStatus(props: { availability: OnboardingChatAvailability | undefined }) {
  const { availability } = props;
  let mark: ReactNode;
  let text: string;
  if (availability === undefined || availability.state === "checking") {
    mark = <Spinner size={12} />;
    text = t("Checking the agents on this Mac");
  } else if (availability.state === "ready") {
    mark = <CircleCheck size={16} className="ob-state-mark" data-state="filled" aria-hidden />;
    const agent = availability.agent ?? "Claude Code";
    text = t("You'll set up in a conversation with {agent} ({account})", { agent, account: availability.account });
  } else {
    mark = <Info size={16} className="ob-state-mark" data-state="idle" aria-hidden />;
    text = t("{reason} This time you'll set up with a form.", { reason: availability.reason });
  }
  return (
    <HStack gap={2} vAlign="center" className="ob-status">
      {mark}
      <Text type="supporting" color="secondary" maxLines={2} className="ob-keep">{text}</Text>
    </HStack>
  );
}

const STAGE_STEPS = [t("Welcome"), t("Appearance"), t({ message: "Setup", context: "onboarding" })] as const;

function Stage(props: { step: number; width: number; availability: OnboardingChatAvailability | undefined; actions: ReactNode; children: ReactNode }) {
  return (
    <Layout
      height="fill" contentWidth={props.width} padding={5} className="ob-page"
      header={(
        <LayoutHeader hasDivider={false} className="ob-head">
          <Stepper activeStep={props.step} label={t("First-time setup steps")} density="compact" indicatorPosition="on-track" className="ob-stage-steps">
            {STAGE_STEPS.map((title, index) => <Step key={title} step={index} label={title} />)}
          </Stepper>
        </LayoutHeader>
      )}
      content={<LayoutContent><VStack gap={8} className="ob-stage">{props.children}</VStack></LayoutContent>}
      footer={(
        <LayoutFooter hasDivider>
          <HStack gap={3} vAlign="center">
            <StackItem size="fill" className="ob-status-slot"><AgentStatus availability={props.availability} /></StackItem>
            <HStack gap={2} vAlign="center" className="ob-actions">{props.actions}</HStack>
          </HStack>
        </LayoutFooter>
      )}
    />
  );
}

function Hero(props: { eyebrow: string; title: string; children: ReactNode }) {
  return (
    <VStack gap={3} hAlign="center" className="ob-hero">
      <Text type="label" color="secondary">{props.eyebrow}</Text>
      <Heading level={1} justify="center" textWrap="balance" className="ob-keep">{props.title}</Heading>
      <Text type="body" color="secondary" as="p" justify="center" textWrap="pretty" className="ob-keep ob-hero-lead">{props.children}</Text>
    </VStack>
  );
}

const LOCALE_OPTIONS = LOCALES.map((locale) => ({ value: locale, label: LOCALE_NAMES[locale] }));

export function WelcomeScreen(props: { availability: OnboardingChatAvailability | undefined; locale: Locale; onLocale: (locale: Locale) => void; onNext: () => void }) {
  const { onNext } = props;
  useEffect(() => {
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Enter" || event.isComposing) return;
      if (event.target instanceof Element && event.target.closest("[role=combobox], [role=listbox], [role=option]") !== null) return;
      onNext();
    };
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [onNext]);
  return (
    <Stage
      step={0} width={720} availability={props.availability}
      actions={(
        <>
          <Select value={props.locale} options={LOCALE_OPTIONS} onChange={props.onLocale} label={t("App language")} />
          <Button variant="primary" onClick={onNext}>{t("Get started")}<ArrowRight size={16} /></Button>
        </>
      )}
    >
      <VStack gap={5} hAlign="center">
        <AppMark size={88} motion="drop" />
        <Rise order={0}>
          <Hero eyebrow={t("Welcome to soguem")} title={t("The app does the work, you make the calls")}>
            {t("A macOS app that automates your work. It brings agent sessions, meeting records and the wiki into one place, and anything going out is always approved by a person.")}
          </Hero>
        </Rise>
      </VStack>
      <Grid columns={{ minWidth: 300 }} columnGap={6} rowGap={2}>
        {HIGHLIGHTS.map((highlight, index) => {
          const Icon = highlight.icon;
          return (
            <Rise key={highlight.title} order={index + 1}>
              <Item
                align="first-line" startContent={<span className="ob-feature-icon"><Icon size={16} aria-hidden /></span>}
                label={highlight.title} description={<span className="ob-keep">{highlight.body}</span>}
              />
            </Rise>
          );
        })}
      </Grid>
      <Rise order={5}>
        <HStack gap={2} vAlign="center" hAlign="center">
          <ShieldCheck size={16} className="ob-state-mark" data-state="idle" aria-hidden />
          <Text type="supporting" color="secondary" className="ob-keep">
            {t("Anything going out, like comments, messages and approvals, leaves only after a person approves it. Only the features you turn on run in the background.")}
          </Text>
        </HStack>
      </Rise>
    </Stage>
  );
}

const MODES: readonly { value: Theme["mode"]; title: string; caption: string }[] = [
  { value: "system", title: t("System"), caption: t("Follows the Mac's appearance") },
  { value: "light", title: t("Light"), caption: t("Light background") },
  { value: "dark", title: t("Dark"), caption: t("Dark background") },
];

function Choice(props: { label: string; hint?: string; children: ReactNode }) {
  return (
    <VStack gap={3}>
      <VStack gap={0.5}>
        <Text type="label">{props.label}</Text>
        {props.hint !== undefined && <Text type="supporting" color="secondary">{props.hint}</Text>}
      </VStack>
      {props.children}
    </VStack>
  );
}

export function StyleScreen(props: {
  theme: Theme;
  form: SettingsFormStateValue | undefined;
  availability: OnboardingChatAvailability | undefined;
  onTheme: (theme: Theme) => void;
  onBack: () => void;
  onSetup: (mode: "chat" | "form") => void;
}) {
  const { theme, availability } = props;
  const ready = availability?.state === "ready";
  const checking = availability === undefined || availability.state === "checking";
  return (
    <Stage
      step={1} width={720} availability={availability}
      actions={(
        <>
          <Button onClick={props.onBack}>{t("Back")}</Button>
          {ready || checking ? (
            <>
              <Button variant="ghost" onClick={() => props.onSetup("form")}><ListChecks size={16} />{t("Choose with a form")}</Button>
              <Button variant="primary" disabled={checking} pending={checking} onClick={() => props.onSetup("chat")}>
                <MessagesSquare size={16} />{t("Set up by chat")}
              </Button>
            </>
          ) : (
            <Button variant="primary" onClick={() => props.onSetup("form")}>{t("Next")}<ArrowRight size={16} /></Button>
          )}
        </>
      )}
    >
      <Rise order={-4}>
        <Hero eyebrow={t("Appearance")} title={t("Which look do you prefer?")}>
          {t("Your choice applies to the window right away. You can change it in Settings after you start.")}
        </Hero>
      </Rise>
      <Rise order={-3}>
        <Choice label={t("Mode")}>
          <Grid columns={3} gap={3} role="group" aria-label={t("Appearance mode")}>
            {MODES.map((mode) => (
              <SelectableCard
                key={mode.value} label={mode.title} isSelected={theme.mode === mode.value} padding={2}
                onChange={() => props.onTheme({ ...theme, mode: mode.value })}
              >
                <VStack gap={2}>
                  <ThemePreview mode={mode.value} />
                  <VStack gap={0.5} paddingInline={1} paddingBlockEnd={1}>
                    <Text type="label">{mode.title}</Text>
                    <Text type="supporting" color="secondary" className="ob-keep">{mode.caption}</Text>
                  </VStack>
                </VStack>
              </SelectableCard>
            ))}
          </Grid>
        </Choice>
      </Rise>
    </Stage>
  );
}
