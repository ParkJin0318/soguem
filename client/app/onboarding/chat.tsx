import { useEffect, useRef, useState, type ReactNode } from "react";
import { CircleAlert, ListChecks, Minus, PanelRight } from "lucide-react";
import {
  Card, ChatComposer, ChatLayout, ChatMessage, ChatMessageBubble, ChatMessageList, ChatSystemMessage, Drawer, Heading, HStack, Layout, LayoutContent,
  LayoutHeader, LayoutPanel, StackItem, Step, Stepper, Text, VStack,
} from "../../core/designsystem/ui/index.ts";
import { useEntryAnimation, useMediaQuery } from "../../core/designsystem/ui/index.ts";
import type { AppStateValue, SettingsStateValue } from "../../../shared/protocol/app.ts";
import {
  ONBOARDING_CHAT_STREAM_EVENT, ONBOARDING_INTENTS, type OnboardingChatItem, type OnboardingChatStreamEvent, type OnboardingChatValue,
  type OnboardingStep,
} from "../../../shared/protocol/onboarding.ts";
import type { A2UISurface } from "../../../shared/genui/a2ui/surface.ts";
import type { JSONObject } from "../../../shared/session/json-value.ts";
import { Button, IconButton, InlineError, Markdown, Spinner } from "../../core/designsystem/index.ts";
import { useCore, useCoreEvent } from "../../core/data/hooks.ts";
import { A2UISurfaceView } from "../../core/genui/a2ui/index.ts";
import { ONBOARDING_RENDERERS, OnboardingCatalogProvider } from "./catalog.tsx";
import { useDraft } from "./draft.ts";
import type { FormStepID } from "./form.tsx";
import { AppMark } from "./mark.tsx";
import { SetupSummary } from "./summary.tsx";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

type Press = (surfaceId: string, componentId: string, dataModel: JSONObject) => Promise<void>;
type AgentPart = Extract<OnboardingChatItem, { kind: "agent" | "surface" }>;

const SUMMARY_BESIDE = "(min-width: 1081px)";

function SurfaceCard(props: { surface: A2UISurface; state: "open" | "answered" | "closed" | "streaming"; onAction?: Press }) {
  const { surface, state, onAction } = props;
  return (
    <Card variant="transparent" padding={4} className="ob-surface" data-state={state}>
      <A2UISurfaceView
        surface={surface} registry={ONBOARDING_RENDERERS} locked={state === "answered" || state === "closed"} streaming={state === "streaming"}
        {...(onAction === undefined ? {} : { onAction: (componentId: string, dataModel: JSONObject) => onAction(surface.surfaceId, componentId, dataModel) })}
      />
      {state === "closed" && <Text type="supporting" color="secondary" as="div" className="ob-surface-note">{t("Closed because the conversation moved on.")}</Text>}
    </Card>
  );
}

function AgentTurn(props: { children: ReactNode }) {
  return <ChatMessage sender="assistant" avatar={<span className="ob-avatar" aria-hidden><AppMark size={16} /></span>}>{props.children}</ChatMessage>;
}

function UserTurn(props: { metadata?: ReactNode; children: ReactNode }) {
  const entry = useEntryAnimation("slideUp");
  return (
    <ChatMessage sender="user" className={entry}>
      <ChatMessageBubble {...(props.metadata === undefined ? {} : { metadata: props.metadata })}>{props.children}</ChatMessageBubble>
    </ChatMessage>
  );
}

function Notice(props: { icon?: ReactNode; children: ReactNode }) {
  const entry = useEntryAnimation("fadeIn");
  return <ChatSystemMessage {...(props.icon === undefined ? {} : { icon: props.icon })} className={entry}>{props.children}</ChatSystemMessage>;
}

function AgentPartView(props: { part: AgentPart; onAction: Press }) {
  const { part } = props;
  if (part.kind === "agent") return <ChatMessageBubble variant="ghost"><div className="selectable ob-agent"><Markdown source={part.text} /></div></ChatMessageBubble>;
  return <ChatMessageBubble variant="ghost" width="100%"><SurfaceCard surface={part.surface} state={part.state} onAction={props.onAction} /></ChatMessageBubble>;
}

function Steps(props: { steps: readonly OnboardingStep[] }) {
  const current = props.steps.findIndex((step) => step.state === "current");
  const firstTodo = props.steps.findIndex((step) => step.state === "todo");
  const active = current >= 0 ? current : firstTodo >= 0 ? firstTodo : props.steps.length;
  return (
    <Stepper
      activeStep={active} label={t("Setup steps")} density="compact" className="ob-steps"
      horizontalOptions={{ minimumStepWidth: 88, collapsedVariant: "withLabel" }}
    >
      {props.steps.map((step, index) => (
        <Step
          key={step.id} step={index} label={step.title}
          {...(step.state === "skipped" ? { isDisabled: true, indicator: <Minus size={12} aria-label={t("Skipped")} /> } : {})}
        />
      ))}
    </Stepper>
  );
}

export function OnboardingChatView(props: { app: AppStateValue; chat: OnboardingChatValue; onForm: (step?: FormStepID) => void }) {
  const { chat } = props;
  const client = useCore();
  const { draft, checklist, change } = useDraft();
  const [stream, setStream] = useState<OnboardingChatStreamEvent>({});
  const [text, setText] = useState("");
  const [sendError, setSendError] = useState<string>();
  const [starting, setStarting] = useState(false);
  const [summaryOpen, setSummaryOpen] = useState(false);
  const beside = useMediaQuery(SUMMARY_BESIDE);
  useCoreEvent<OnboardingChatStreamEvent>(ONBOARDING_CHAT_STREAM_EVENT, (value) => setStream(value ?? {}));

  const opened = useRef(false);
  useEffect(() => {
    if (opened.current || chat.availability.state !== "ready" || chat.status !== "idle") return;
    opened.current = true;
    void client.intent(ONBOARDING_INTENTS.chatStart, {}).catch((error: unknown) => setSendError(errorMessage(error)));
  }, [client, chat.availability.state, chat.status]);

  const thinking = chat.status === "thinking";
  const failed = chat.status === "failed";
  const send = (value: string) => {
    setSendError(undefined);
    client.intent(ONBOARDING_INTENTS.chatSend, { text: value }).catch((error: unknown) => {
      setText((now) => (now === "" ? value : now));
      setSendError(errorMessage(error));
    });
  };
  const action: Press = (surfaceId, componentId, dataModel) =>
    client.intent<void>(ONBOARDING_INTENTS.chatAction, { surfaceId, componentId, dataModel });
  const retry = () => {
    setStarting(true);
    setSendError(undefined);
    client.intent(ONBOARDING_INTENTS.chatStart, {})
      .catch((error: unknown) => setSendError(errorMessage(error)))
      .finally(() => setStarting(false));
  };
  const { filled, fields, steps } = chat.progress;
  const onTheme = (theme: SettingsStateValue["theme"]) => change({ theme });
  const toForm = (step?: FormStepID) => {
    setSummaryOpen(false);
    props.onForm(step);
  };

  const turns: ({ kind: "agent"; id: string; parts: AgentPart[] } | { kind: "other"; item: Exclude<OnboardingChatItem, AgentPart> })[] = [];
  for (const item of chat.items) {
    if (item.kind !== "agent" && item.kind !== "surface") {
      turns.push({ kind: "other", item });
      continue;
    }
    const last = turns[turns.length - 1];
    if (last?.kind === "agent") last.parts.push(item);
    else turns.push({ kind: "agent", id: item.id, parts: [item] });
  }
  const streaming = stream.text !== undefined || stream.surface !== undefined;
  const waiting = (chat.status === "idle" || thinking) && !streaming;
  const tail = turns[turns.length - 1];
  const live = (
    <>
      {stream.text !== undefined && <ChatMessageBubble variant="ghost"><div className="selectable ob-agent"><Markdown source={stream.text.text} fadeIn /></div></ChatMessageBubble>}
      {stream.surface !== undefined && <ChatMessageBubble variant="ghost" width="100%"><SurfaceCard surface={stream.surface.surface} state="streaming" /></ChatMessageBubble>}
      {waiting && (
        <ChatMessageBubble variant="ghost">
          <HStack gap={2} vAlign="center">
            <Spinner size={12} />
            <Text type="supporting" color="secondary">{chat.items.length === 0 ? t("Looking over this Mac and preparing the first question…") : t("Thinking…")}</Text>
          </HStack>
        </ChatMessageBubble>
      )}
    </>
  );
  const hasLive = streaming || waiting;

  const summary = draft !== undefined && <SetupSummary app={props.app} draft={draft} checklist={checklist} onForm={toForm} onTheme={onTheme} />;
  return (
    <>
      <Layout
        height="fill" className="ob-page"
        header={(
          <LayoutHeader hasDivider padding={3} className="ob-chat-head">
            <HStack gap={3} vAlign="center">
              <HStack gap={2} vAlign="center" className="ob-chat-brand">
                <AppMark size={20} />
                <Text type="label">{t("First-time setup")}</Text>
              </HStack>
              <StackItem size="fill" className="ob-steps-slot"><Steps steps={steps} /></StackItem>
              <Text type="supporting" color="secondary" hasTabularNumbers className="ob-progress">{t("Fields filled {filled}/{fields}", { filled, fields })}</Text>
              {!beside && (
                <IconButton label={summaryOpen ? t("Close summary") : t("Setup summary")} aria-pressed={summaryOpen} onClick={() => setSummaryOpen((open) => !open)}>
                  <PanelRight size={16} />
                </IconButton>
              )}
              <Button size="sm" onClick={() => props.onForm()}><ListChecks size={16} />{t("View as form")}</Button>
            </HStack>
          </LayoutHeader>
        )}
        content={(
          <LayoutContent padding={0} isScrollable={false} className="ob-chat-main">
            {draft === undefined ? <div className="ob-loading"><Spinner /></div> : (
              <OnboardingCatalogProvider value={{ app: props.app, draft, checklist, onForm: props.onForm }}>
                <ChatLayout
                  density="spacious" className="ob-chat-layout"
                  composer={(
                    <ChatComposer
                      value={text} onChange={setText} onSubmit={send} isDisabled={failed}
                      isStopShown={thinking} onStop={() => void client.intent(ONBOARDING_INTENTS.chatStop, {})}
                      placeholder={failed
                        ? t("The conversation stopped. Click Try again or continue with the form.")
                        : t("Ask or answer here. You can also say “use the defaults”.")}
                      {...(sendError === undefined ? {} : { status: { type: "error" as const, message: sendError }, statusPosition: "top" as const })}
                    />
                  )}
                >
                  <ChatMessageList isStreaming={streaming}>
                    {chat.items.length === 0 && (
                      <VStack gap={2} className="ob-chat-landing">
                        <AppMark size={40} motion="drop" />
                        <Heading level={2}>{t("Set up through a conversation")}</Heading>
                        <Text type="body" color="secondary" as="p" className="ob-keep ob-chat-landing-lead">
                          {t("It looks over this Mac, then asks one thing at a time. What you choose collects in the setup summary, and you can switch to the form at any time.")}
                        </Text>
                      </VStack>
                    )}
                    {turns.map((turn, index) => {
                      if (turn.kind === "agent") {
                        return (
                          <AgentTurn key={turn.id}>
                            {turn.parts.map((part) => <AgentPartView key={part.id} part={part} onAction={action} />)}
                            {hasLive && index === turns.length - 1 && live}
                          </AgentTurn>
                        );
                      }
                      const { item } = turn;
                      switch (item.kind) {
                        case "human":
                          return <UserTurn key={item.id}><span className="selectable">{item.text}</span></UserTurn>;
                        case "action":
                          return (
                            <UserTurn key={item.id} {...(item.changes.length > 0 ? { metadata: <Text type="supporting" color="secondary">{item.changes.join(" · ")}</Text> } : {})}>
                              {item.label}
                            </UserTurn>
                          );
                        case "notice":
                          return (
                            <Notice key={item.id} {...(item.tone === "error" ? { icon: <CircleAlert size={14} className="ob-state-mark" data-state="error" aria-hidden /> } : {})}>
                              {item.text}
                            </Notice>
                          );
                      }
                    })}
                    {hasLive && tail?.kind !== "agent" && <AgentTurn>{live}</AgentTurn>}
                    {failed && <InlineError message={chat.failure ?? t("The conversation stopped.")} onRetry={starting ? undefined : retry} />}
                  </ChatMessageList>
                </ChatLayout>
              </OnboardingCatalogProvider>
            )}
          </LayoutContent>
        )}
        end={beside && summary !== false ? <LayoutPanel width={320} padding={0} hasDivider role="complementary" label={t("Setup summary")}>{summary}</LayoutPanel> : undefined}
      />
      {!beside && summary !== false && (
        <Drawer isOpen={summaryOpen} onOpenChange={setSummaryOpen} side="end" width={340} padding={0} label={t("Setup summary")}>{summary}</Drawer>
      )}
    </>
  );
}
