import { Banner, Card, IconButton as FilledIconButton, Text, useEntryAnimation } from "../../core/designsystem/ui/index.ts";
import { Button, IconButton } from "../../core/designsystem/index.ts";
import { cn } from "../../core/designsystem/cn.ts";
import { useState, type HTMLAttributes, type ReactNode } from "react";
import { CalendarDays, AudioLines, Pause, Play, Square, TriangleAlert, X } from "lucide-react";
import type { MeetingStartReply, MeetingsHealthValue, MeetingsSessionValue, RecordingHealth } from "../../../shared/protocol/meetings.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { useIntent, useUIHost, useTopic } from "../../core/data/host.tsx";
import { Elapsed, LevelMeter, RecordingPulse } from "./meter.tsx";
import { useRecordingBroken } from "./recording.tsx";
import "./meetings.css";

export function MeetingOverlays() {
  const session = useTopic<MeetingsSessionValue>("meetings.session");
  const [error, setError] = useState<string>();
  const broken = useRecordingBroken();
  const mode = session === undefined ? "hidden" : session.phase !== "idle" ? "recording" : session.prompt ? "prompt" : "hidden";
  return (
    <div className="mt-overlays">
      {session && mode === "prompt" && (
        <WidgetSurface key="prompt">
          <PromptWidget session={session} onError={setError} />
        </WidgetSurface>
      )}
      {session && mode === "recording" && (
        <WidgetSurface key="recording" variant={broken ? "red" : "default"} data-recording="true" data-level={broken ? "error" : undefined}>
          <RecordingWidget session={session} onError={setError} />
        </WidgetSurface>
      )}
      {error !== undefined && mode !== "hidden" && (
        <div className="mt-widget-error animate-fade-in motion-reduce:animate-none">
          <Banner status="error" elevation="med" title={<span className="selectable">{error}</span>} isDismissable dismissLabel={t("Close")} onDismiss={() => setError(undefined)} />
        </div>
      )}
    </div>
  );
}

function WidgetSurface(props: Omit<HTMLAttributes<HTMLDivElement>, "children"> & { variant?: "default" | "red"; children: ReactNode }) {
  const { variant = "default", className, children, ...rest } = props;
  const entry = useEntryAnimation("scaleIn");
  return (
    <Card {...rest} elevation="med" padding={0} variant={variant} className={cn("mt-widget", entry, className)}>
      {children}
    </Card>
  );
}

type ErrorSink = (message: string | undefined) => void;

function report(action: Promise<unknown>, onError: ErrorSink): void {
  onError(undefined);
  action.catch((error: unknown) => onError(errorMessage(error)));
}

function PromptWidget(props: { session: MeetingsSessionValue; onError: ErrorSink }) {
  const prompt = props.session.prompt;
  const host = useUIHost();
  const start = useIntent("meetings.start", "meetings.start");
  const dismiss = useIntent("meetings.dismissPrompt", "meetings.dismissPrompt");
  if (!prompt) return null;
  const Icon = prompt.kind === "scheduled" ? CalendarDays : AudioLines;
  return (
    <div className="mt-widget-row">
      <Icon size={16} className="mt-widget-icon" />
      <Text maxLines={1} className="mt-widget-title">{prompt.title}</Text>
      <Button
        size="sm" variant="primary" pending={start.pending}
        onClick={() => {
          props.onError(undefined);
          start.run({ fromPrompt: true }).then(
            (reply) => {
              const id = (reply as MeetingStartReply).meetingID;
              if (id !== undefined) host.showMeeting(id);
            },
            (error: unknown) => props.onError(errorMessage(error)),
          );
        }}
      >
        {t("Record")}
      </Button>
      <IconButton label={prompt.dismissLabel} disabled={dismiss.pending} onClick={() => report(dismiss.run(null), props.onError)}>
        <X size={16} />
      </IconButton>
    </div>
  );
}

function RecordingWidget(props: { session: MeetingsSessionValue; onError: ErrorSink }) {
  const { session } = props;
  const host = useUIHost();
  const pause = useIntent("meetings.pause", "meetings.pause");
  const resume = useIntent("meetings.resume", "meetings.pause");
  const stop = useIntent("meetings.stop", "meetings.stop");
  const health = useTopic<MeetingsHealthValue>("meetings.health")?.recording;
  const paused = session.phase === "paused";
  const broken = health?.level === "error";
  const live = session.phase === "recording" && !broken;
  const clock = session.recording;
  const busy = session.phase === "starting" || session.phase === "finishing";
  return (
    <>
      <div className="mt-widget-row" data-live={live}>
        <RecordingPulse active={live} label={health?.label} />
        {clock && (
          <Button size="sm" variant="ghost" className="mt-widget-clock" aria-label={t("Open recording screen")} title={clock.title} onClick={() => host.showMeeting(clock.meetingID)}>
            <Elapsed clock={clock} active />
          </Button>
        )}
        {live
          ? <LevelMeter bars={16} height={16} active />
          : health?.brief !== undefined && <Text type="supporting" color="secondary" className="mt-widget-brief">{health.brief}</Text>}
        <span className="spacer" />
        <IconButton
          label={paused ? t("Resume recording") : t("Pause")} disabled={busy || pause.pending || resume.pending}
          onClick={() => report(paused ? resume.run(null) : pause.run(null), props.onError)}
        >
          {paused ? <Play size={14} fill="currentColor" /> : <Pause size={14} fill="currentColor" />}
        </IconButton>
        <FilledIconButton
          size="sm" variant="primary" label={t("Stop recording")} tooltip={t("Stop recording")} icon={<Square size={12} fill="currentColor" />}
          isDisabled={session.phase === "starting" || session.phase === "finishing" || stop.pending}
          onClick={() => report(stop.run(null), props.onError)}
        />
      </div>
      {broken && (
        <div className="mt-widget-alert-row animate-fade-in motion-reduce:animate-none" role="status">
          <WidgetAlert health={health} {...(clock ? { onOpen: () => host.showMeeting(clock.meetingID) } : {})} />
        </div>
      )}
    </>
  );
}

function WidgetAlert(props: { health: RecordingHealth; onOpen?: () => void }) {
  const { health } = props;
  return (
    <button type="button" className="mt-widget-alert" title={health.detail} disabled={props.onOpen === undefined} onClick={props.onOpen}>
      <TriangleAlert size={12} />
      <span className="truncate">{health.label}</span>
    </button>
  );
}
