import type { MeetingItemRow, MeetingsHealthValue, MeetingsSessionValue, RecordingTrackState } from "../../../shared/protocol/meetings.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Banner, Card, Heading, MetadataList, MetadataListItem, Section, Text } from "../../core/designsystem/ui/index.ts";
import { Info, Pause, Play, Square } from "lucide-react";
import { Button, Chip, StatusDot, type Role } from "../../core/designsystem/kit.tsx";
import { useIntent, useTopic } from "../../core/data/host.tsx";
import { chipRole } from "./detail.tsx";
import { Elapsed, FillMeter, RecordingPulse } from "./meter.tsx";

export function RecordingControls(props: { session: MeetingsSessionValue; onError: (message: string | undefined) => void; size?: "sm" | "md" }) {
  const { session, onError } = props;
  const pause = useIntent("meetings.pause", "meetings.pause");
  const resume = useIntent("meetings.resume", "meetings.pause");
  const stop = useIntent("meetings.stop", "meetings.stop");
  const paused = session.phase === "paused";
  const busy = session.phase === "starting" || session.phase === "finishing";
  const size = props.size ?? "md";
  const run = (action: Promise<unknown>) => {
    onError(undefined);
    action.catch((error: unknown) => onError(errorMessage(error)));
  };
  return (
    <>
      <Button size={size} pending={pause.pending || resume.pending} disabled={busy} onClick={() => run(paused ? resume.run(null) : pause.run(null))}>
        {paused ? <Play size={14} fill="currentColor" aria-hidden /> : <Pause size={14} fill="currentColor" aria-hidden />}
        {paused ? t("Resume") : t("Pause")}
      </Button>
      <Button size={size} variant="primary" pending={stop.pending || session.phase === "finishing"} disabled={session.phase === "starting"} onClick={() => run(stop.run(null))}>
        <Square size={12} fill="currentColor" aria-hidden />{t("Stop recording")}
      </Button>
    </>
  );
}

export function useRecordingBroken(): boolean {
  return useTopic<MeetingsHealthValue>("meetings.health")?.recording?.level === "error";
}

function trackRole(state: RecordingTrackState): Role | undefined {
  return state === "active" ? "green" : state === "lost" ? "red" : undefined;
}

export function RecordingScreen(props: { row: MeetingItemRow; session: MeetingsSessionValue; active: boolean; onError: (message: string | undefined) => void }) {
  const { row, session, active } = props;
  const clock = session.recording;
  const health = useTopic<MeetingsHealthValue>("meetings.health")?.recording;
  const retry = useIntent("meetings.retryMic", "meetings.retryMic");
  const broken = health?.level === "error";
  const live = session.phase === "recording" && !broken;
  return (
    <div className="mt-detail mt-recording">
      <header className="mt-detail-head">
        <div className="mt-meta-row">
          <Chip role={chipRole(row.chip.role)}>{row.chip.label}</Chip>
          <Text type="supporting" color="secondary" maxLines={1} className="mt-meta-text selectable">{row.metaText}</Text>
        </div>
        <div className="mt-title-row"><Heading level={2} maxLines={2} className="mt-title selectable">{clock?.title ?? row.title}</Heading></div>
      </header>
      <div className="scroll">
        <div className="mt-recording-body">
          <Card padding={5} className="mt-stage" data-live={live} aria-label={t("Recording")}>
            <div className="mt-stage-top">
              <div className="mt-stage-clock">
                {clock !== undefined
                  ? <Elapsed clock={clock} active={active} type="display-2" weight="semibold" color={live ? "primary" : "secondary"} />
                  : <Text type="display-2" weight="semibold" color="secondary" className="mt-timer">0:00</Text>}
              </div>
              <FillMeter height={56} barWidth={3} active={active} paused={!live} />
            </div>
            <div className="mt-stage-bottom">
              <span className="mt-stage-state" role="status">
                <RecordingPulse active={live} />
                <Text weight="medium">{health?.label ?? t("Preparing to record")}</Text>
              </span>
              <span className="spacer" />
              <RecordingControls session={session} onError={props.onError} />
            </div>
          </Card>
          {broken && (
            <Banner
              status="error" title={<span className="selectable">{health.detail ?? health.label}</span>}
              endContent={health.retryMic === true && (
                <Button size="sm" pending={retry.pending} onClick={() => void retry.run(null).catch(() => {})}>{t("Try again")}</Button>
              )}
            />
          )}
          {!broken && health?.detail !== undefined && <Text as="div" color="secondary" className="selectable">{health.detail}</Text>}
          {health !== undefined && health.tracks.length > 0 && (
            <Section variant="transparent" padding={0} className="mt-recording-section" aria-label={t("Input")}>
              <Heading level={3} className="mt-section-title">{t("Input")}</Heading>
              <MetadataList columns="single" label={{ position: "start", width: 112 }}>
                {health.tracks.map((track) => (
                  <MetadataListItem key={track.name} label={track.name}>
                    <span className="mt-status-track"><StatusDot role={trackRole(track.state)} /><Text>{track.label}</Text></span>
                  </MetadataListItem>
                ))}
              </MetadataList>
            </Section>
          )}
          <div className="mt-recording-note">
            <Info size={16} aria-hidden className="mt-note-icon" />
            <Text type="supporting" color="secondary">{t("The transcript and summary are made after you stop recording. They appear here when done.")}</Text>
          </div>
        </div>
      </div>
    </div>
  );
}
