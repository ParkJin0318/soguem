import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Bookmark, BookmarkCheck, ChevronLeft, ChevronRight, Ellipsis, PanelLeft, PanelRight, Sparkles, Type, ZoomIn, ZoomOut } from "lucide-react";
import { useCore, useCoreEvent, useQuery } from "../../core/data/hooks.ts";
import {
  Button, ConfirmDialog, IconButton, InlineError, Menu, NoticeBar, Spinner, TextField, type MenuItem,
} from "../../core/designsystem/index.ts";
import { DetailBar, DetailColumn } from "../../core/designsystem/list-detail.tsx";
import { Text, useToast } from "../../core/designsystem/ui/index.ts";
import { composerState } from "../../core/session/composer-state.ts";
import {
  LEARNING_INTENTS, LEARNING_TOPICS, type LearningSessionValue, type ReaderCommandValue, type ReadingActionName,
  type ReadingMaterialValue, type ReadingUnitValue, type SavedFileValue,
} from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { PdfPage, usePdfDocument } from "./reading-pdf-view.tsx";
import { SelectionBar, TextPage, pickSelection, type PickedText } from "./reading-page.tsx";
import { ReadingSide, type ReadingSideTab } from "./reading-side.tsx";
import { LearningSplit } from "./split.tsx";
import { TutorPane } from "./tutor.tsx";
import "./motion.css";
import "./reading.css";

const QUOTE_MAX = 4_000;
const POSITION_DELAY_MS = 400;
const FLASH_MS = 1_600;
const NARROW_MAIN = 480;
const ZOOM_STEPS = [0.5, 0.67, 0.8, 1, 1.25, 1.5, 2, 2.5, 3] as const;
const KEY_OWNERS = 'input, textarea, [contenteditable], [role="menu"], [role="menuitem"], [role="listbox"], [role="tablist"], [role="slider"]';

function clampUnit(unit: number, units: number): number {
  return Math.max(0, Math.min(Math.max(0, units - 1), Math.trunc(unit)));
}

interface DetailProps {
  id: string;
  active: boolean;
  revision: number;
  onDeleted: () => void;
  onOpenMastery: (id: string) => void;
}

export function ReadingDetail(props: DetailProps) {
  const query = useQuery<ReadingMaterialValue>(LEARNING_INTENTS.readingGet, { id: props.id }, [props.revision, props.active]);
  const kept = useRef<ReadingMaterialValue | undefined>(undefined);
  if (query.data !== undefined) kept.current = query.data;
  const value = query.data ?? kept.current;
  if (value === undefined) {
    return (
      <DetailColumn className="learning-detail">
        <div className="ln-note">
          {query.error !== undefined ? <InlineError message={query.error} onRetry={query.refetch} /> : <Spinner size={18} />}
        </div>
      </DetailColumn>
    );
  }
  return <Reader {...props} value={value} onRefetch={query.refetch} />;
}

function useUnitText(id: string, unit: number, enabled: boolean): { text: string | undefined; error: string | undefined; retry: () => void } {
  const core = useCore();
  const cache = useRef(new Map<number, string>());
  const [state, setState] = useState<{ unit: number; text?: string; error?: string }>({ unit: -1 });
  const [tick, setTick] = useState(0);
  useEffect(() => {
    if (!enabled) return;
    const known = cache.current.get(unit);
    if (known !== undefined) {
      setState({ unit, text: known });
      return;
    }
    let cancelled = false;
    setState({ unit });
    core.intent<ReadingUnitValue>(LEARNING_INTENTS.readingUnit, { id, unit }).then(
      (loaded) => {
        cache.current.set(unit, loaded.text);
        if (!cancelled) setState({ unit, text: loaded.text });
      },
      (failure: unknown) => { if (!cancelled) setState({ unit, error: errorMessage(failure) }); },
    );
    return () => { cancelled = true; };
  }, [core, id, unit, enabled, tick]);
  const retry = useCallback(() => setTick((value) => value + 1), []);
  const current = state.unit === unit ? state : undefined;
  return { text: current?.text ?? (enabled ? cache.current.get(unit) : undefined), error: current?.error, retry };
}

function PageField(props: { unit: number; units: number; onGo: (unit: number) => void }) {
  const [draft, setDraft] = useState(String(props.unit + 1));
  useEffect(() => setDraft(String(props.unit + 1)), [props.unit]);
  const commit = () => {
    const page = Number.parseInt(draft, 10);
    const next = Number.isInteger(page) ? clampUnit(page - 1, props.units) : props.unit;
    setDraft(String(next + 1));
    props.onGo(next);
  };
  return (
    <span className="lr-pager">
      <span className="lr-pager-field">
        <TextField
          size="sm" value={draft} inputMode="numeric" aria-label={t("Page number")}
          onChange={(next) => setDraft(next.replace(/\D/g, "").slice(0, 6))}
          onFocus={(event) => event.currentTarget.select()} onBlur={() => setDraft(String(props.unit + 1))}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            event.preventDefault();
            commit();
            event.currentTarget.blur();
          }}
        />
      </span>
      <span className="lr-pager-total ln-num">/ {props.units}</span>
    </span>
  );
}

function Reader(props: DetailProps & { value: ReadingMaterialValue; onRefetch: () => void }) {
  const { id, value } = props;
  const core = useCore();
  const toast = useToast();
  const sideID = useId();
  const main = useRef<HTMLDivElement>(null);
  const body = useRef<HTMLDivElement>(null);

  const [unit, setUnit] = useState(() => clampUnit(value.position, value.units));
  const [sideOpen, setSideOpen] = useState(false);
  const [sideTab, setSideTab] = useState<ReadingSideTab>("outline");
  const [tutorOpen, setTutorOpen] = useState(true);
  const [asText, setAsText] = useState(false);
  const [zoom, setZoom] = useState(1);
  const [drawFailure, setDrawFailure] = useState<string | undefined>(undefined);
  const [failure, setFailure] = useState<string | undefined>(undefined);
  const [picked, setPicked] = useState<PickedText | undefined>(undefined);
  const [flash, setFlash] = useState<{ unit: number; quote: string } | undefined>(undefined);
  const [session, setSession] = useState<string | undefined>(undefined);
  const [opening, setOpening] = useState(false);
  const [tutorError, setTutorError] = useState<string | undefined>(undefined);
  const [confirming, setConfirming] = useState(false);

  const isPDF = value.kind === "pdf";
  const pdf = usePdfDocument(id, isPDF);
  const pdfBroken = isPDF && (pdf.status === "failed" || drawFailure !== undefined);
  const textMode = !isPDF || asText || pdfBroken;
  const text = useUnitText(id, unit, textMode);
  const [ended, setEnded] = useState<string | undefined>(undefined);
  const succeeded = session !== undefined && session === ended && value.liveSessionID !== undefined && value.liveSessionID !== session;
  const sessionID = (succeeded ? undefined : session) ?? value.liveSessionID;
  const refetch = props.onRefetch;
  const onEnded = useCallback((id: string) => {
    setEnded(id);
    refetch();
  }, [refetch]);
  const bookmarked = value.bookmarks.includes(unit);
  const page = unit + 1;

  const units = value.units;
  const go = useCallback((next: number) => setUnit(clampUnit(next, units)), [units]);

  useLayoutEffect(() => {
    setPicked(undefined);
    setFlash((current) => (current !== undefined && current.unit !== unit ? undefined : current));
    body.current?.scrollTo(0, 0);
  }, [unit, textMode]);

  const stored = useRef(unit);
  const latest = useRef(unit);
  latest.current = unit;
  useEffect(() => {
    if (stored.current === unit) return;
    const timer = window.setTimeout(() => {
      stored.current = unit;
      void core.intent(LEARNING_INTENTS.readingPosition, { id, unit }).catch(() => undefined);
    }, POSITION_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [core, id, unit]);
  useEffect(() => () => {
    if (stored.current !== latest.current) void core.intent(LEARNING_INTENTS.readingPosition, { id, unit: latest.current }).catch(() => undefined);
  }, [core, id]);

  useEffect(() => {
    if (flash === undefined) return;
    const timer = window.setTimeout(() => setFlash(undefined), FLASH_MS);
    return () => window.clearTimeout(timer);
  }, [flash]);

  useCoreEvent<ReaderCommandValue>(LEARNING_TOPICS.reader, (command) => {
    if (command.materialID !== id) return;
    const next = clampUnit(command.unit, units);
    setUnit(next);
    setFlash(command.quote === undefined ? undefined : { unit: next, quote: command.quote });
  });

  useEffect(() => {
    if (!props.active) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      if (event.defaultPrevented || event.isComposing || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
      const target = event.target;
      const root = main.current;
      if (root === null || !(target instanceof Element)) return;
      if (target !== document.body && !root.contains(target) && !target.contains(root)) return;
      if (target.closest(KEY_OWNERS) !== null || document.querySelector("dialog:modal") !== null) return;
      event.preventDefault();
      go(latest.current + (event.key === "ArrowRight" ? 1 : -1));
    };
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [props.active, go]);

  const fail = (error: unknown) => setFailure(errorMessage(error));
  const write = (name: string, args: Record<string, unknown>) => {
    setFailure(undefined);
    core.intent(name, { id, ...args }).catch(fail);
  };

  const openTutor = async (): Promise<string | undefined> => {
    setTutorOpen(true);
    setOpening(true);
    setTutorError(undefined);
    try {
      const opened = await core.intent<LearningSessionValue>(LEARNING_INTENTS.readingSession, { id });
      setSession(opened.sessionID);
      return opened.sessionID;
    } catch (error) {
      setTutorError(errorMessage(error));
      return undefined;
    } finally {
      setOpening(false);
    }
  };
  const act = (action: ReadingActionName, quote?: string) => {
    setPicked(undefined);
    setTutorOpen(true);
    setOpening(true);
    setTutorError(undefined);
    core.intent<LearningSessionValue>(LEARNING_INTENTS.readingAction, { id, action, unit, ...(quote === undefined ? {} : { quote: quote.slice(0, QUOTE_MAX) }) }).then(
      (opened) => setSession(opened.sessionID),
      (error: unknown) => setTutorError(errorMessage(error)),
    ).finally(() => setOpening(false));
  };
  const ask = (quote: string) => {
    setPicked(undefined);
    void openTutor().then((opened) => {
      if (opened !== undefined) composerState(opened).addSnippet({ label: t("p. {page}", { page }), text: quote });
    });
  };
  const annotate = (quote: string, note: string) => {
    setPicked(undefined);
    window.getSelection()?.removeAllRanges();
    write(LEARNING_INTENTS.readingAnnotate, { unit, quote, note });
  };

  const exportNotes = () => {
    setFailure(undefined);
    core.intent<SavedFileValue>(LEARNING_INTENTS.readingExport, { id }).then(({ path }) => {
      const shell = window.soguemShell;
      toast({
        body: t("Saved to {path}.", { path }),
        ...(shell === undefined ? {} : { endContent: <Button size="sm" onClick={() => shell.revealPath(path)}>{t("Show in Finder")}</Button> }),
      });
    }, fail);
  };
  const toMastery = () => {
    setFailure(undefined);
    core.intent<{ id: string }>(LEARNING_INTENTS.readingToMastery, { id }).then((made) => props.onOpenMastery(made.id), fail);
  };
  const remove = () => {
    setFailure(undefined);
    core.intent(LEARNING_INTENTS.readingDelete, { id }).then(() => props.onDeleted(), fail);
  };

  const goFromSide = (next: number) => {
    go(next);
    if ((main.current?.clientWidth ?? Number.POSITIVE_INFINITY) <= NARROW_MAIN) setSideOpen(false);
  };
  const stepZoom = (direction: 1 | -1) => {
    const at = ZOOM_STEPS.reduce((best, step, index) => (Math.abs(step - zoom) < Math.abs(ZOOM_STEPS[best]! - zoom) ? index : best), 0);
    setZoom(ZOOM_STEPS[Math.max(0, Math.min(ZOOM_STEPS.length - 1, at + direction))]!);
  };
  const onMouseUp = () => {
    window.setTimeout(() => {
      const next = pickSelection(body.current);
      if (next !== undefined) setPicked(next);
    }, 0);
  };

  const marks = useMemo(
    () => value.annotationList.filter((annotation) => annotation.unit === unit && annotation.quote !== "").map((annotation) => ({ quote: annotation.quote, note: annotation.note })),
    [value.annotationList, unit],
  );
  const tutorActions: MenuItem[] = [
    { label: t("Explain this page"), onSelect: () => act("explain") },
    { label: t("Translate this page"), onSelect: () => act("translate") },
    { label: t("Pick out the vocabulary"), onSelect: () => act("vocabulary") },
    { label: t("Quiz me on what I've read"), onSelect: () => act("quiz") },
    { label: t("Make a study guide"), onSelect: () => act("guide") },
  ];
  const more: MenuItem[] = [
    { label: t("Export highlights and vocabulary"), onSelect: exportNotes },
    { label: t("Make a mastery path from this document"), onSelect: toMastery },
    { label: t("Delete this document…"), onSelect: () => setConfirming(true), danger: true, divider: true },
  ];

  return (
    <DetailColumn
      className="learning-detail"
      bar={(
        <DetailBar
          actions={(
            <>
              <IconButton label={tutorOpen ? t("Hide the tutor") : t("Show the tutor")} aria-pressed={tutorOpen} onClick={() => setTutorOpen((open) => !open)}>
                <PanelRight size={16} />
              </IconButton>
              <Menu align="right" trigger={(open) => <IconButton label={t("More")} onClick={open}><Ellipsis size={16} /></IconButton>} items={more} />
            </>
          )}
        >
          <span className="ln-detail-title" title={value.title}>{value.title}</span>
        </DetailBar>
      )}
    >
      <LearningSplit
        sideOpen={tutorOpen}
        main={(
          <div ref={main} className="lr-main">
            <div className="lr-toolbar" role="group" aria-label={t("Reading tools")}>
              <IconButton
                label={t("Outline, highlights and vocabulary")} aria-pressed={sideOpen} aria-expanded={sideOpen} aria-controls={sideID}
                onClick={() => setSideOpen((open) => !open)}
              >
                <PanelLeft size={16} />
              </IconButton>
              <span className="lr-toolbar-group">
                <IconButton label={t("Previous page")} disabled={unit <= 0} onClick={() => go(unit - 1)}><ChevronLeft size={16} /></IconButton>
                <PageField unit={unit} units={units} onGo={go} />
                <IconButton label={t("Next page")} disabled={unit >= units - 1} onClick={() => go(unit + 1)}><ChevronRight size={16} /></IconButton>
              </span>
              <span className="lr-toolbar-space" />
              {isPDF && !pdfBroken && (
                <span className="lr-toolbar-group">
                  {!asText && (
                    <>
                      <IconButton label={t("Zoom out")} disabled={zoom <= ZOOM_STEPS[0]} onClick={() => stepZoom(-1)}><ZoomOut size={16} /></IconButton>
                      <Button variant="ghost" size="xs" className="lr-zoom" title={t("Fit to width")} onClick={() => setZoom(1)}>{`${Math.round(zoom * 100)}%`}</Button>
                      <IconButton label={t("Zoom in")} disabled={zoom >= ZOOM_STEPS[ZOOM_STEPS.length - 1]!} onClick={() => stepZoom(1)}><ZoomIn size={16} /></IconButton>
                    </>
                  )}
                  <IconButton label={t("Show as text")} aria-pressed={asText} onClick={() => setAsText((on) => !on)}><Type size={16} /></IconButton>
                </span>
              )}
              <IconButton
                label={bookmarked ? t("Remove the bookmark") : t("Bookmark this page")} aria-pressed={bookmarked}
                onClick={() => write(LEARNING_INTENTS.readingBookmark, { unit, on: !bookmarked })}
              >
                {bookmarked ? <BookmarkCheck size={16} /> : <Bookmark size={16} />}
              </IconButton>
              <Menu
                align="right" items={tutorActions}
                trigger={(open) => <Button variant="ghost" size="sm" onClick={open}><Sparkles size={14} aria-hidden />{t("Tutor")}</Button>}
              />
            </div>
            {failure !== undefined && <div className="lr-alert"><InlineError message={failure} onDismiss={() => setFailure(undefined)} /></div>}
            {pdfBroken && <div className="lr-alert"><NoticeBar>{t("Couldn't draw the PDF, so the text is shown instead.")}</NoticeBar></div>}
            <div className="lr-reader" data-side={sideOpen ? "open" : undefined}>
              <ReadingSide
                id={sideID} open={sideOpen} value={value} unit={unit} tab={sideTab} onTab={setSideTab} onGo={goFromSide}
                onBookmark={(at, on) => write(LEARNING_INTENTS.readingBookmark, { unit: at, on })}
                onDeleteAnnotation={(annotationID) => write(LEARNING_INTENTS.readingAnnotationDelete, { annotationID })}
                onDeleteVocabulary={(entryID) => write(LEARNING_INTENTS.readingVocabularyDelete, { entryID })}
              />
              <div
                ref={body} className="lr-body" data-mode={textMode ? "text" : "pdf"} onMouseUp={onMouseUp}
                onScroll={() => { if (picked !== undefined) setPicked(undefined); }}
              >
                {textMode ? (
                  text.error !== undefined ? <InlineError message={text.error} onRetry={text.retry} />
                    : text.text === undefined ? <div className="lr-wait" role="status" aria-label={t("Loading the page.")}><Spinner size={18} /></div>
                      : text.text.trim() === "" ? <Text as="p" type="body" color="secondary" className="lr-blank">{t("This page has no text.")}</Text>
                        : <TextPage text={text.text} marks={marks} flash={flash?.unit === unit ? flash.quote : undefined} />
                ) : pdf.status !== "ready" ? (
                  <div className="lr-loading" role="status">
                    <Spinner size={18} />
                    <Text type="supporting" color="secondary">{t("Loading the document.")}</Text>
                  </div>
                ) : <PdfPage pdf={pdf.pdf} unit={unit} zoom={zoom} onFailed={setDrawFailure} />}
              </div>
            </div>
            {picked !== undefined && (
              <SelectionBar
                key={picked.key} picked={picked} onAsk={ask} onExplain={(quote) => act("explain", quote)} onTranslate={(quote) => act("translate", quote)}
                onAnnotate={annotate} onDismiss={() => setPicked(undefined)}
              />
            )}
          </div>
        )}
        side={(
          <TutorPane
            kind="reading" id={id} tutor={value.tutor} sessionID={sessionID} place={value.title} active={props.active && tutorOpen} opening={opening} error={tutorError}
            title={t("Read with a tutor")} hint={t("Select text to ask about it, or ask the tutor to explain this page.")}
            openLabel={t("Open the tutor")} onOpen={() => { void openTutor(); }} onRestart={() => { void openTutor(); }} onEnded={onEnded}
          />
        )}
      />
      <ConfirmDialog
        open={confirming} danger title={t("Delete this document?")} confirmLabel={t("Delete")}
        message={t("Its highlights, notes and vocabulary are deleted with it. This can't be undone.")}
        onConfirm={remove} onClose={() => setConfirming(false)}
      />
    </DetailColumn>
  );
}
