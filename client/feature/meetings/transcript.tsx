import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { Info, Search, TriangleAlert, Users } from "lucide-react";
import type { MeetingDetail, SpeakerEntry, TranscriptLine } from "../../../shared/protocol/meetings.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Avatar, Banner, Card, Text, TextInput, useMediaQuery } from "../../core/designsystem/ui/index.ts";
import { Button, TextField } from "../../core/designsystem/kit.tsx";
import { useIntent } from "../../core/data/host.tsx";
import { Appear } from "../../core/designsystem/appear.tsx";
import { filterTranscript, jumpIndex, playingIndex, spokenCount } from "./helpers.ts";

export interface TranscriptJump {
  seconds: number;
  nonce: number;
}

export function TranscriptTab(props: {
  detail: MeetingDetail;
  audio: RefObject<HTMLAudioElement | null>;
  jump: TranscriptJump | undefined;
  onSeek: (seconds: number) => void;
  onError: (message: string | undefined) => void;
  onChanged: () => void;
}) {
  const { detail, audio, jump } = props;
  const transcript = detail.transcript;
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState(false);
  const reduced = useMediaQuery("(prefers-reduced-motion: reduce)");
  const lines = useMemo(() => filterTranscript(transcript.lines, query), [transcript.lines, query]);
  const count = useMemo(() => spokenCount(lines), [lines]);
  const playing = usePlayingIndex(audio, transcript.lines);

  const scroller = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: lines.length,
    getScrollElement: () => scroller.current,
    estimateSize: (index) => (startsGroup(lines, index) ? 56 : 30),
    getItemKey: (index) => lines[index]!.index,
    overscan: 12,
  });
  const scrollTo = (lineIndex: number | undefined) => {
    if (lineIndex === undefined) return;
    const at = lines.findIndex((line) => line.index === lineIndex);
    if (at >= 0) virtualizer.scrollToIndex(at, { align: "center", behavior: reduced ? "auto" : "smooth" });
  };
  const scrollRef = useRef(scrollTo);
  scrollRef.current = scrollTo;

  useEffect(() => {
    if (jump === undefined) return;
    setQuery("");
    const target = jumpIndex(transcript.lines, jump.seconds);
    const timer = setTimeout(() => scrollRef.current(target), 0);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [jump?.nonce]);

  useEffect(() => {
    if (playing === undefined || audio.current?.paused !== false) return;
    scrollRef.current(playing);
  }, [playing, audio]);

  return (
    <div className="mt-transcript">
      <div className="mt-transcript-bar" role="toolbar" aria-label={t("Transcript tools")}>
        <div className="mt-transcript-search">
          <TextInput
            label={t("Search transcript")} isLabelHidden size="sm" width="100%" type="search" startIcon={Search} hasClear
            placeholder={t("Find in transcript")} value={query} onChange={(next) => setQuery(next)}
          />
        </div>
        {transcript.speakers.length > 0 && (
          <Button size="sm" variant="ghost" title={t("Give the automatic labels attendee names.")} aria-pressed={editing} onClick={() => setEditing((value) => !value)}>
            <Users size={14} aria-hidden />{t("Speaker names")}
          </Button>
        )}
        <span className="spacer" />
        <Text type="supporting" color="secondary" hasTabularNumbers>{query.trim() === "" ? t("{count, plural, one {# line} other {# lines}}", { count }) : t("{count, plural, one {# line} other {# lines}} found", { count })}</Text>
      </div>
      {(transcript.diarizationNote !== undefined || transcript.coverageNote !== undefined) && (
        <div className="mt-transcript-notes">
          {transcript.coverageNote !== undefined && (
            <Banner
              status="error" title={<span className="selectable">{transcript.coverageNote}</span>}
              endContent={detail.normalizeRetry !== undefined && <NormalizeRetry detail={detail} onError={props.onError} onChanged={props.onChanged} />}
            />
          )}
          {transcript.diarizationNote !== undefined && (
            <span className="mt-transcript-note">
              <Info size={14} aria-hidden className="mt-note-icon" />
              <Text type="supporting" color="secondary" className="selectable">{transcript.diarizationNote}</Text>
            </span>
          )}
        </div>
      )}
      {editing && transcript.speakers.length > 0 && (
        <Appear preset="slideDown" className="mt-speakers-wrap">
          <Card padding={4} className="mt-speakers" aria-label={t("Speaker names")}>
            {transcript.speakers.map((speaker) => (
              <SpeakerNameRow key={speaker.label} meetingID={detail.id} speaker={speaker} onError={props.onError} onChanged={props.onChanged} />
            ))}
            <Text as="div" type="supporting" color="secondary">{t("Leave a name empty to go back to the automatic label. Names are also used in the summary.")}</Text>
          </Card>
        </Appear>
      )}
      <div ref={scroller} className="scroll mt-transcript-list">
        <div style={{ height: virtualizer.getTotalSize(), position: "relative", width: "100%" }}>
          {virtualizer.getVirtualItems().map((item) => {
            const line = lines[item.index]!;
            return (
              <div
                key={item.key} data-index={item.index} ref={virtualizer.measureElement}
                style={{ position: "absolute", top: 0, left: 0, width: "100%", transform: `translateY(${item.start}px)` }}
              >
                <TranscriptRow
                  line={line} head={startsGroup(lines, item.index)}
                  playing={line.kind === "spoken" && line.index === playing} onSeek={props.onSeek}
                />
              </div>
            );
          })}
        </div>
        {lines.length === 0 && query.trim() !== "" && <Text as="div" type="supporting" color="secondary" className="mt-transcript-empty">{t("No lines contain these words.")}</Text>}
      </div>
    </div>
  );
}

function startsGroup(lines: readonly TranscriptLine[], index: number): boolean {
  const line = lines[index];
  if (line?.kind !== "spoken" || line.speakerName === undefined) return false;
  const before = lines[index - 1];
  return before?.kind !== "spoken" || before.speaker !== line.speaker || before.speakerName !== line.speakerName;
}

function TranscriptRow(props: { line: TranscriptLine; head: boolean; playing: boolean; onSeek: (seconds: number) => void }) {
  const { line } = props;
  if (line.kind === "missing") {
    return (
      <div className="mt-line-missing" title={t("This stretch has no transcript. Click to play from that point and check.")} onClick={() => props.onSeek(line.start)}>
        <span className="mt-rule" aria-hidden />
        <span className="mt-line-missing-label"><TriangleAlert size={12} aria-hidden /><span>{line.label}</span></span>
        <span className="mt-rule" aria-hidden />
      </div>
    );
  }
  const named = line.speakerName !== undefined;
  return (
    <div
      className="mt-line" data-playing={props.playing} data-seekable={line.seekable} data-head={props.head} data-named={named}
      title={line.seekable ? t("Play from this point.") : undefined}
      onClick={() => {
        if (line.seekable && (window.getSelection()?.toString() ?? "") === "") props.onSeek(line.start);
      }}
    >
      <span className="mt-line-gutter">
        {props.head
          ? <span className="mt-avatar" data-color={line.color}><Avatar name={line.speakerName ?? ""} size={32} tooltip={false} aria-hidden /></span>
          : <span className="mt-line-time">{line.time}</span>}
      </span>
      <div className="mt-line-main">
        {props.head && (
          <div className="mt-line-who">
            <span className="mt-speaker-name" data-color={line.color}>{line.speakerName}</span>
            <span className="mt-line-stamp">{line.time}</span>
          </div>
        )}
        <span className="mt-line-text selectable">{line.text}</span>
      </div>
    </div>
  );
}

function usePlayingIndex(audio: RefObject<HTMLAudioElement | null>, lines: readonly TranscriptLine[]): number | undefined {
  const [index, setIndex] = useState<number>();
  useEffect(() => {
    const element = audio.current;
    if (!element) return;
    const update = () => setIndex(element.currentTime > 0 || !element.paused ? playingIndex(lines, element.currentTime) : undefined);
    update();
    element.addEventListener("timeupdate", update);
    element.addEventListener("seeked", update);
    element.addEventListener("emptied", update);
    return () => {
      element.removeEventListener("timeupdate", update);
      element.removeEventListener("seeked", update);
      element.removeEventListener("emptied", update);
    };
  }, [audio, lines]);
  return index;
}

function NormalizeRetry(props: { detail: MeetingDetail; onError: (message: string | undefined) => void; onChanged: () => void }) {
  const { detail } = props;
  const reprocess = useIntent("meetings.reprocess", `meetings.reprocess:${detail.id}`);
  const retry = detail.normalizeRetry;
  if (retry === undefined) return null;
  return (
    <Button
      size="sm" title={retry.help} pending={reprocess.pending}
      onClick={() => {
        props.onError(undefined);
        reprocess.run({ id: detail.id, normalize: true }).then(props.onChanged, (error: unknown) => props.onError(errorMessage(error)));
      }}
    >
      {retry.label}
    </Button>
  );
}

function SpeakerNameRow(props: { meetingID: string; speaker: SpeakerEntry; onError: (message: string | undefined) => void; onChanged: () => void }) {
  const { speaker } = props;
  const [draft, setDraft] = useState(speaker.name);
  useEffect(() => setDraft(speaker.name), [speaker.name]);
  const rename = useIntent("meetings.renameSpeaker", `meetings.renameSpeaker:${props.meetingID}:${speaker.label}`);
  const commit = () => {
    props.onError(undefined);
    rename.run({ id: props.meetingID, label: speaker.label, name: draft })
      .then(props.onChanged, (error: unknown) => props.onError(errorMessage(error)));
  };
  return (
    <div className="mt-speaker-row">
      <span className="mt-speaker" data-color={speaker.color}>
        <span className="mt-avatar" data-color={speaker.color}><Avatar name={speaker.name || speaker.label} size={24} tooltip={false} aria-hidden /></span>
        <span className="truncate">{speaker.label}</span>
      </span>
      <div className="mt-title-field">
        <TextField size="sm" value={draft} onChange={setDraft} placeholder={speaker.placeholder} onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) commit(); }} />
      </div>
      <Button size="sm" pending={rename.pending} onClick={commit}>{t("Save")}</Button>
    </div>
  );
}
