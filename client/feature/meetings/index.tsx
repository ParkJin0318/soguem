import { DetailColumn, ListColumn, ListDetail } from "../../core/designsystem/list-detail.tsx";
import { useEffect, useId, useMemo, useRef, useState, type DragEvent, type ReactNode } from "react";
import { FileUp, Mic, Search } from "lucide-react";
import type {
  MeetingHeaderRow, MeetingImportReply, MeetingItemRow, MeetingListRow, MeetingStartReply, MeetingsListValue, MeetingsSessionValue,
} from "../../../shared/protocol/meetings.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Banner, EmptyState, List, ListItem, Text, TextInput } from "../../core/designsystem/ui/index.ts";
import { useAnimatedLayout } from "../../core/designsystem/ui/index.ts";
import { Button, Chip, InlineError, MarkedText, PageHeader, Spinner } from "../../core/designsystem/kit.tsx";
import { useIntent, useLiveSearch, useTopic } from "../../core/data/host.tsx";
import { useCore } from "../../core/data/hooks.ts";
import { Appear } from "../../core/designsystem/appear.tsx";
import { MeetingDetailView, chipRole } from "./detail.tsx";
import { fixtureRequested } from "./fixture-route.ts";
import { Elapsed, RecordingPulse } from "./meter.tsx";
import { RecordingControls, RecordingScreen } from "./recording.tsx";
import "./meetings.css";

export function MeetingsView(props: {
  active: boolean;
  focusMeetingID?: string;
  onFocusConsumed?: () => void;
}) {
  const list = useTopic<MeetingsListValue>("meetings.list");
  const session = useTopic<MeetingsSessionValue>("meetings.session");
  const [selected, setSelected] = useState<string>();
  const [reading, setReading] = useState(false);
  const open = (id: string) => { setSelected(id); setReading(true); };
  const [query, setQuery] = useState("");
  const [error, setError] = useState<string>();
  const client = useCore();
  useEffect(() => {
    if (fixtureRequested()) void import("./dev-fixture.ts").then((fixture) => fixture.install(client));
  }, [client]);

  const searching = query.trim() !== "";
  const found = useLiveSearch<MeetingsListValue>("meetings.search", query, {}, { deps: [list] });
  const shownList = searching ? found.data : list;
  const rows = shownList?.rows ?? [];
  const selectedRow = useMemo(
    () => list?.rows.find((row): row is MeetingItemRow => row.kind === "meeting" && row.id === selected),
    [list, selected],
  );

  const { focusMeetingID, onFocusConsumed } = props;
  useEffect(() => {
    if (focusMeetingID === undefined) return;
    setSelected(focusMeetingID);
    setReading(true);
    onFocusConsumed?.();
  }, [focusMeetingID, onFocusConsumed]);

  const start = useIntent("meetings.start", "meetings.start");
  const importFile = useIntent("meetings.import", "meetings.import");
  const phase = session?.phase ?? "idle";
  const recordingID = session?.recording?.meetingID;
  const shell = window.soguemShell;
  const [dropping, setDropping] = useState(false);
  const recordingInView = selectedRow?.status === "recording" && session !== undefined;

  const importPath = (path: string) => {
    setError(undefined);
    importFile.run({ path }).then(
      (reply) => open((reply as MeetingImportReply).meetingID),
      (failure: unknown) => setError(errorMessage(failure)),
    );
  };
  const choose = () => {
    void shell?.chooseFile().then((path) => { if (path !== null) importPath(path); });
  };
  const onDrop = (event: DragEvent<HTMLDivElement>) => {
    setDropping(false);
    const file = event.dataTransfer.files[0];
    const path = file === undefined ? "" : shell?.pathForFile?.(file) ?? "";
    if (path === "") return;
    event.preventDefault();
    importPath(path);
  };
  const startRecording = () => {
    setError(undefined);
    start.run({}).then(
      (reply) => {
        const id = (reply as MeetingStartReply).meetingID;
        if (id !== undefined) open(id);
      },
      (failure: unknown) => setError(errorMessage(failure)),
    );
  };

  const subtitle = searching
    ? found.data === undefined ? t("Searching…") : t("Found {count, plural, one {# result} other {# results}}", { count: found.data.count })
    : list === undefined ? undefined : t("{count, plural, one {# meeting} other {# meetings}}", { count: list.count });

  const recording = session !== undefined && phase !== "idle";
  let actions: ReactNode;
  if (!recording) {
    actions = (
      <>
        {shell !== undefined && (
          <Button variant="ghost" title={t("Import an audio or video recording as a meeting and transcribe it. You can also drop files on the list.")} pending={importFile.pending} onClick={choose}>
            <FileUp size={16} aria-hidden />{t("Import")}
          </Button>
        )}
        <Button variant="primary" pending={start.pending} disabled={session === undefined} onClick={startRecording}>
          <Mic size={16} aria-hidden />{t("Start recording")}
        </Button>
      </>
    );
  } else {
    actions = (
      <>
        {recordingID !== undefined && (
          <Button variant="ghost" title={t("Open the recording screen.")} onClick={() => open(recordingID)}>
            <LiveTag session={session} active={props.active} />
          </Button>
        )}
        <RecordingControls session={session} onError={setError} />
      </>
    );
  }

  const shown = reading && selectedRow !== undefined;

  return (
    <div className="mt-page">
      <ListDetail open={shown} onBack={() => setReading(false)} backLabel={t("Meetings")}>
        <ListColumn
          className="mt-list-column" label={t("Meeting list")} data-dropping={dropping}
          onDragOver={(event) => { if (event.dataTransfer.types.includes("Files")) { event.preventDefault(); setDropping(true); } }}
          onDragLeave={(event) => { if (!event.currentTarget.contains(event.relatedTarget as Node | null)) setDropping(false); }}
          onDrop={onDrop}
        >
          <PageHeader title={t("Meetings")} subtitle={subtitle} divider={false}>{actions}</PageHeader>
          <div className="mt-search">
            <TextInput
              label={t("Search meetings")} isLabelHidden width="100%" type="search" startIcon={Search} hasClear
              placeholder={t("Search titles, summaries and transcripts by meaning")} value={query} onChange={(next) => setQuery(next)} isLoading={found.pending}
            />
          </div>
          {!shown && error !== undefined && <div className="mt-list-error"><InlineError message={error} onDismiss={() => setError(undefined)} /></div>}
          <MeetingList
            rows={rows} loading={shownList === undefined} searching={searching} searchPending={found.pending}
            selected={selected} recordingID={recordingID} paused={phase === "paused"} onSelect={open}
          />
          {session !== undefined && <SetupGuidance session={session} />}
        </ListColumn>
        <DetailColumn>
          {shown && error !== undefined && <div className="mt-detail-error page-column"><InlineError message={error} onDismiss={() => setError(undefined)} /></div>}
          {selectedRow !== undefined && (
            <Appear className="mt-detail-wrap page-column" key={`${selectedRow.id}:${selectedRow.status === "recording"}`}>
              {recordingInView
                ? <RecordingScreen row={selectedRow} session={session} active={props.active && shown} onError={setError} />
                : <MeetingDetailView row={selectedRow} active={props.active && shown} />}
            </Appear>
          )}
        </DetailColumn>
      </ListDetail>
    </div>
  );
}

function LiveTag(props: { session: MeetingsSessionValue; active: boolean }) {
  const clock = props.session.recording;
  const live = props.session.phase === "recording";
  return (
    <span className="mt-live-tag">
      <RecordingPulse active={live} />
      {clock === undefined
        ? <Text type="supporting" color="secondary">{props.session.phase === "finishing" ? t("Finishing") : t("Preparing")}</Text>
        : <Elapsed clock={clock} active={props.active} className="mt-live-clock" />}
    </span>
  );
}

interface RowGroup {
  header: MeetingHeaderRow | undefined;
  rows: MeetingItemRow[];
}

function groupRows(rows: readonly MeetingListRow[]): RowGroup[] {
  const groups: RowGroup[] = [];
  for (const row of rows) {
    if (row.kind === "header") groups.push({ header: row, rows: [] });
    else {
      if (groups.length === 0) groups.push({ header: undefined, rows: [] });
      groups[groups.length - 1]!.rows.push(row);
    }
  }
  return groups.filter((group) => group.rows.length > 0);
}

function MeetingList(props: {
  rows: readonly MeetingListRow[];
  loading: boolean;
  searching: boolean;
  searchPending: boolean;
  selected: string | undefined;
  recordingID: string | undefined;
  paused: boolean;
  onSelect: (id: string) => void;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const animatedLayout = useAnimatedLayout({ containerRef: scroller });
  const groups = useMemo(() => groupRows(props.rows), [props.rows]);
  return (
    <div ref={scroller} className="scroll mt-list">
      {groups.map((group) => (
        <MeetingGroup
          key={group.header?.id ?? "rows"} group={group} animatedLayout={animatedLayout}
          selected={props.selected} recordingID={props.recordingID} paused={props.paused} onSelect={props.onSelect}
        />
      ))}
      {props.loading && <div className="mt-list-note"><Spinner /></div>}
      {!props.loading && groups.length === 0 && (props.searching
        ? !props.searchPending && <EmptyState title={t("No results.")} description={t("Try different words.")} isCompact />
        : <EmptyState
            title={t("No meetings yet.")}
            description={t("Record with [Start recording], or drop a recording file on this list.")} isCompact
          />)}
    </div>
  );
}

function MeetingGroup(props: {
  group: RowGroup;
  animatedLayout: ReturnType<typeof useAnimatedLayout>;
  selected: string | undefined;
  recordingID: string | undefined;
  paused: boolean;
  onSelect: (id: string) => void;
}) {
  const { group } = props;
  const headID = useId();
  return (
    <section className="mt-group" {...(group.header !== undefined ? { "aria-labelledby": headID } : {})}>
      {group.header !== undefined && (
        <div className="mt-group-head" id={headID}>
          <Text type="supporting" color="tertiary" weight="medium">{group.header.title}</Text>
          <Text type="supporting" color="tertiary" hasTabularNumbers>{group.rows.length}</Text>
        </div>
      )}
      <List density="compact" animatedLayout={props.animatedLayout} className="mt-rows">
        {group.rows.map((row) => (
          <MeetingListRow
            key={row.id} row={row} selected={row.id === props.selected}
            paused={row.id === props.recordingID && props.paused} onSelect={() => props.onSelect(row.id)}
          />
        ))}
      </List>
    </section>
  );
}

const WORKING = new Set<MeetingItemRow["status"]>(["transcribing", "summarizing"]);

function MeetingListRow(props: { row: MeetingItemRow; selected: boolean; paused: boolean; onSelect: () => void }) {
  const { row } = props;
  const status = row.status === "recording"
    ? <RecordingPulse active={!props.paused} />
    : WORKING.has(row.status) ? <Spinner size={12} /> : undefined;
  return (
    <ListItem
      itemKey={row.id} isSelected={props.selected} onClick={props.onSelect} align="first-line" className="mt-row rounded-xl"
      label={<Text maxLines={1} weight="medium" className="mt-row-title">{row.title}</Text>}
      description={row.match !== undefined
        ? <span className="mt-row-match"><MarkedText parts={row.match} /></span>
        : (
          <span className="mt-row-meta">
            <span className="truncate">{row.metaText}</span>
            {row.lossLabel !== undefined && <span className="mt-loss mt-row-loss">{row.lossLabel}</span>}
          </span>
        )}
      endContent={(row.showsChip || status !== undefined) && (
        <span className="mt-row-status">
          {status}
          {row.showsChip && <Chip role={chipRole(row.chip.role)}>{row.chip.label}</Chip>}
        </span>
      )}
    />
  );
}

function SetupGuidance(props: { session: MeetingsSessionValue }) {
  const { notices, diarization } = props.session;
  const diarizationMissing = diarization !== undefined && !diarization.isReady;
  if (notices.length === 0 && !diarizationMissing) return null;
  return (
    <div className="mt-setup">
      {notices.map((notice) => <Banner key={notice} status="warning" title={<span className="selectable">{notice}</span>} />)}
      {diarizationMissing && (
        <Banner
          status="warning" title={<span className="selectable" title={diarization.help}>{t("Speaker separation: {status}", { status: diarization.status })}</span>}
          {...(diarization.detail !== undefined ? { description: <span className="selectable">{diarization.detail}</span> } : {})}
        />
      )}
    </div>
  );
}
