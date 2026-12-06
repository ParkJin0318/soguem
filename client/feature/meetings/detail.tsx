import { useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { Copy, Download, FileText, Pause, Pencil, Play, RefreshCw, Trash2, Volume2 } from "lucide-react";
import {
  MEETING_TIME_LINK_PREFIX, type MeetingDetail, type MeetingDocumentKind, type MeetingDocumentReply, type MeetingItemRow,
  type MeetingReprocessReply,
} from "../../../shared/protocol/meetings.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import {
  Avatar, AvatarGroup, Badge, Banner, Heading, MoreMenu, Skeleton, Slider, Tab, TabList, Text, type DropdownMenuItemData, type DropdownMenuOption,
} from "../../core/designsystem/ui/index.ts";
import { Button, Chip, ConfirmDialog, IconButton, InlineError, Spinner, TextField, type Role } from "../../core/designsystem/kit.tsx";
import { Markdown } from "../../core/designsystem/markdown.tsx";
import { useIntent, useUIHost, useQuery } from "../../core/data/host.tsx";
import { Appear } from "../../core/designsystem/appear.tsx";
import { fileURL, playerTimeText, spokenCount } from "./helpers.ts";
import { TranscriptTab, type TranscriptJump } from "./transcript.tsx";

type DetailTab = "summary" | "transcript";
const TAB_PANEL = "meeting-detail-panel";

export function chipRole(role: MeetingItemRow["chip"]["role"]): Role | undefined {
  return role === "neutral" ? undefined : role;
}

const SPEAKER_AVATARS = 4;

export function MeetingDetailView(props: { row: MeetingItemRow; active: boolean }) {
  const { row } = props;
  const query = useQuery<MeetingDetail>("meetings.detail", { id: row.id }, [row.rev]);
  const detail = query.data;
  const [tab, setTab] = useState<DetailTab>("summary");
  const [jump, setJump] = useState<TranscriptJump>();
  const [error, setError] = useState<string>();
  const audio = useRef<HTMLAudioElement>(null);

  const seek = (seconds: number) => {
    const element = audio.current;
    if (element) element.currentTime = seconds;
  };
  const jumpTo = (seconds: number) => {
    seek(seconds);
    setJump((previous) => ({ seconds, nonce: (previous?.nonce ?? 0) + 1 }));
    setTab("transcript");
  };

  if (detail === undefined) {
    return (
      <div className="mt-detail">
        <header className="mt-detail-head">
          <div className="mt-title-row"><Heading level={2} maxLines={2} className="mt-title selectable">{row.title}</Heading></div>
          <div className="mt-meta-row"><Chip role={chipRole(row.chip.role)}>{row.chip.label}</Chip><Text type="supporting" color="secondary" maxLines={1} className="mt-meta-text">{row.metaText}</Text></div>
          {query.error !== undefined && <InlineError message={query.error} onRetry={query.refetch} />}
        </header>
        {query.error === undefined && (
          <div className="mt-skeleton" aria-label={t({ message: "Loading", context: "meetings" })}>
            <Skeleton width={180} height={20} />
            <Skeleton width="90%" height={14} />
            <Skeleton width="75%" height={14} />
            <Skeleton width="82%" height={14} />
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="mt-detail">
      <DetailHeader detail={detail} tab={tab} onTab={setTab} error={error} onError={setError} onChanged={query.refetch} />
      <div className="mt-detail-body">
        {detail.hasContent && (
          <Appear key={tab} className="mt-tab-body" id={TAB_PANEL} role="tabpanel" aria-label={tab === "summary" ? t("Summary") : t("Transcript")}>
            {tab === "summary"
              ? <SummaryTab detail={detail} onJump={jumpTo} />
              : <TranscriptTab detail={detail} audio={audio} jump={jump} onSeek={seek} onError={setError} onChanged={query.refetch} />}
          </Appear>
        )}
      </div>
      {detail.audioPath !== undefined && <PlayerBar path={detail.audioPath} audio={audio} active={props.active} />}
    </div>
  );
}

function DetailHeader(props: {
  detail: MeetingDetail;
  tab: DetailTab;
  onTab: (tab: DetailTab) => void;
  error: string | undefined;
  onError: (message: string | undefined) => void;
  onChanged: () => void;
}) {
  const { detail, onError } = props;
  const host = useUIHost();
  const client = host.client;
  const [confirming, setConfirming] = useState(false);
  const remove = useIntent("meetings.delete", `meetings.delete:${detail.id}`);
  const reprocess = useIntent("meetings.reprocess", `meetings.reprocess:${detail.id}`);
  const fail = (error: unknown) => onError(errorMessage(error));
  const lines = useMemo(() => spokenCount(detail.transcript.lines), [detail.transcript.lines]);

  const runReprocess = (summaryOnly?: boolean, normalize = false) => {
    onError(undefined);
    reprocess.run({ id: detail.id, ...(summaryOnly === undefined ? {} : { summaryOnly }), ...(normalize ? { normalize } : {}) })
      .then((reply) => { if (!(reply as MeetingReprocessReply).started) props.onChanged(); }, fail);
  };
  const document = (kind: MeetingDocumentKind) => client.intent<MeetingDocumentReply>("meetings.document", { id: detail.id, kind });
  const copy = (kind: MeetingDocumentKind) => {
    onError(undefined);
    document(kind).then((reply) => navigator.clipboard.writeText(reply.text)).catch(fail);
  };
  const save = () => {
    onError(undefined);
    document("markdown").then((reply) => {
      const url = URL.createObjectURL(new Blob([reply.text], { type: "text/markdown;charset=utf-8" }));
      const link = window.document.createElement("a");
      link.href = url;
      link.download = reply.fileName;
      link.click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    }).catch(fail);
  };

  const menu: DropdownMenuOption[] = [];
  const redo: DropdownMenuItemData[] = [];
  if (detail.canReprocess) {
    redo.push({ id: "summary", label: t("Redo summary"), icon: <RefreshCw size={16} />, onClick: () => runReprocess(true), isDisabled: reprocess.pending });
    redo.push({ id: "transcript", label: t("Redo from transcript"), icon: <FileText size={16} />, onClick: () => runReprocess(false), isDisabled: reprocess.pending });
  }
  if (detail.normalizeRetry !== undefined) {
    redo.push({ id: "normalize", label: detail.normalizeRetry.label, description: detail.normalizeRetry.help, icon: <Volume2 size={16} />, onClick: () => runReprocess(false, true), isDisabled: reprocess.pending });
  }
  if (redo.length > 0) menu.push({ type: "section", id: "redo", title: t("Reprocess"), items: redo });
  if (detail.hasContent) {
    const out: DropdownMenuItemData[] = [];
    if (detail.hasSummary) out.push({ id: "copy-summary", label: t("Copy summary"), icon: <Copy size={16} />, onClick: () => copy("summary") });
    if (detail.hasTranscript) out.push({ id: "copy-transcript", label: t("Copy transcript"), icon: <Copy size={16} />, onClick: () => copy("transcript") });
    out.push({ id: "copy-markdown", label: t("Copy all (markdown)"), icon: <Copy size={16} />, onClick: () => copy("markdown") });
    out.push({ id: "save", label: t("Save as markdown…"), icon: <Download size={16} />, onClick: save });
    menu.push({ type: "section", id: "export", title: t("Export"), items: out });
  }
  if (menu.length > 0) menu.push({ type: "divider" });
  menu.push({ id: "delete", label: t("Delete meeting…"), icon: <Trash2 size={16} />, variant: "destructive", onClick: () => setConfirming(true), isDisabled: remove.pending });

  const more = (
    <MoreMenu label={t("Reprocess, export, delete")} size="sm" items={menu} alignment="end" isDisabled={remove.pending} />
  );
  return (
    <>
      <header className="mt-detail-head">
        <TitleRow detail={detail} onError={onError} trailing={more} />
        <div className="mt-meta-row">
          <Chip role={chipRole(detail.chip.role)}>{detail.chip.label}</Chip>
          <Text type="supporting" color="secondary" maxLines={1} className="mt-meta-text selectable">{detail.metaText}</Text>
          <Speakers detail={detail} />
        </div>
        {detail.guidance !== undefined && (
          <div className="mt-guidance">
            {detail.status !== "scheduled" && <Spinner size={12} />}
            <Text color="secondary">{detail.guidance}</Text>
          </div>
        )}
        {detail.failure !== undefined && (
          <Banner
            status="error" title={<span className="selectable mt-failure-reason">{detail.failure.reason}</span>}
            endContent={detail.failure.retry !== undefined && (
              <Button size="sm" title={detail.failure.retry.help} pending={reprocess.pending} onClick={() => runReprocess()}>{detail.failure.retry.label}</Button>
            )}
          />
        )}
        {props.error !== undefined && <InlineError message={props.error} onDismiss={() => onError(undefined)} />}
      </header>
      {detail.hasContent && (
        <TabList className="mt-tabs" role="tablist" size="sm" hasDivider aria-label={t("Meeting content")} value={props.tab} onChange={(value) => props.onTab(value as DetailTab)}>
          <Tab value="summary" label={t("Summary")} panelId={TAB_PANEL} />
          <Tab value="transcript" label={t("Transcript")} panelId={TAB_PANEL} {...(lines > 0 ? { endContent: <Badge variant="neutral" label={lines} /> } : {})} />
        </TabList>
      )}
      <ConfirmDialog
        open={confirming} danger title={t("Delete meeting")} message={t("This deletes the meeting and its recording file.")} confirmLabel={t({ message: "Delete", context: "meetings" })}
        onClose={() => setConfirming(false)}
        onConfirm={() => { onError(undefined); remove.run({ id: detail.id }).catch(fail); }}
      />
    </>
  );
}

function Speakers(props: { detail: MeetingDetail }) {
  const speakers = props.detail.transcript.speakers;
  if (speakers.length === 0) return null;
  const shown = speakers.slice(0, SPEAKER_AVATARS);
  const rest = speakers.length - shown.length;
  return (
    <span className="mt-speakers-head" title={speakers.map((speaker) => speaker.name || speaker.label).join(", ")}>
      <AvatarGroup size={20}>
        {shown.map((speaker) => (
          <span key={speaker.label} className="mt-avatar" data-color={speaker.color}>
            <Avatar name={speaker.name || speaker.label} size={20} tooltip={false} aria-hidden />
          </span>
        ))}
      </AvatarGroup>
      {rest > 0 && <Text type="supporting" color="secondary" hasTabularNumbers>+{rest}</Text>}
    </span>
  );
}

function TitleRow(props: { detail: MeetingDetail; onError: (message: string | undefined) => void; trailing: ReactNode }) {
  const { detail } = props;
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const rename = useIntent("meetings.rename", `meetings.rename:${detail.id}`);
  const commit = () => {
    setEditing(false);
    if (draft === detail.title) return;
    props.onError(undefined);
    rename.run({ id: detail.id, title: draft }).catch((error: unknown) => props.onError(errorMessage(error)));
  };
  if (editing) {
    return (
      <div className="mt-title-row">
        <div className="mt-title-field">
          <TextField
            autoFocus value={draft} onChange={setDraft} placeholder={t("Meeting title")}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.nativeEvent.isComposing) commit();
              if (event.key === "Escape") { event.stopPropagation(); setEditing(false); }
            }}
          />
        </div>
        <Button variant="primary" onClick={commit}>{t("Save")}</Button>
        <Button onClick={() => setEditing(false)}>{t("Cancel")}</Button>
      </div>
    );
  }
  return (
    <div className="mt-title-row">
      <Heading level={2} maxLines={2} className="mt-title selectable">{detail.title}</Heading>
      <span className="mt-title-actions">
        <IconButton label={t("Edit title")} pending={rename.pending} onClick={() => { setDraft(detail.title); setEditing(true); }}>
          <Pencil size={16} />
        </IconButton>
        {props.trailing}
      </span>
    </div>
  );
}

function SummaryTab(props: { detail: MeetingDetail; onJump: (seconds: number) => void }) {
  const { summary } = props.detail;
  return (
    <div className="scroll">
      <article className="mt-summary selectable">
        {summary.markdown !== undefined
          ? (
            <Markdown
              source={summary.markdown}
              onLink={(href) => {
                if (!href.startsWith(MEETING_TIME_LINK_PREFIX)) return false;
                const seconds = Number(href.slice(MEETING_TIME_LINK_PREFIX.length));
                if (Number.isFinite(seconds)) props.onJump(seconds);
                return true;
              }}
            />
          )
          : <Text color="secondary">{t("No summary.")}</Text>}
      </article>
    </div>
  );
}

function PlayerBar(props: { path: string; audio: RefObject<HTMLAudioElement | null>; active: boolean }) {
  const { audio, active } = props;
  const [playing, setPlaying] = useState(false);
  const [time, setTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const [scrub, setScrub] = useState<number>();
  const [broken, setBroken] = useState(false);

  useEffect(() => {
    setPlaying(false);
    setTime(0);
    setDuration(0);
    setBroken(false);
  }, [props.path]);

  useEffect(() => {
    if (!active) audio.current?.pause();
  }, [active, audio]);

  const commit = (seconds: number) => {
    if (audio.current) audio.current.currentTime = seconds;
    setTime(seconds);
    setScrub(undefined);
  };
  const shown = scrub ?? Math.min(time, duration);
  return (
    <footer className="mt-player" aria-label={t("Recording playback")}>
      <audio
        ref={audio} src={fileURL(props.path)} preload="metadata"
        onPlay={() => setPlaying(true)} onPause={() => setPlaying(false)}
        onTimeUpdate={(event) => setTime(event.currentTarget.currentTime)}
        onSeeked={(event) => setTime(event.currentTarget.currentTime)}
        onDurationChange={(event) => setDuration(Number.isFinite(event.currentTarget.duration) ? event.currentTarget.duration : 0)}
        onEnded={(event) => { event.currentTarget.currentTime = 0; setTime(0); }}
        onError={() => setBroken(true)}
      />
      <IconButton
        label={playing ? t({ message: "Pause", context: "meetings" }) : t("Play")} disabled={broken}
        onClick={() => {
          const element = audio.current;
          if (!element) return;
          if (element.paused) void element.play().catch(() => setBroken(true));
          else element.pause();
        }}
      >
        {playing ? <Pause size={16} fill="currentColor" /> : <Play size={16} fill="currentColor" />}
      </IconButton>
      <Text type="supporting" color="secondary" hasTabularNumbers className="mt-player-time">{playerTimeText(shown)}</Text>
      <Slider
        label={t("Playback position")} isLabelHidden width="100%" containerClassName="mt-scrubber"
        min={0} max={Math.max(duration, 1)} step={1} value={Math.min(shown, Math.max(duration, 1))}
        formatValue={playerTimeText} valueDisplay="tooltip" isDisabled={broken || duration === 0}
        onChange={(value: number) => setScrub(value)} onChangeEnd={(value: number) => commit(value)}
      />
      <Text type="supporting" color="secondary" hasTabularNumbers className="mt-player-time">{broken ? t("Can't play") : playerTimeText(duration)}</Text>
    </footer>
  );
}
