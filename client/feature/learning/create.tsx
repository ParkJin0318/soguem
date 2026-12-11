import { useEffect, useMemo, useRef, useState } from "react";
import { X } from "lucide-react";
import { useCore, useQuery } from "../../core/data/hooks.ts";
import { Button, Chip, Field, IconButton, InlineError, NoticeBar, Tabs, TextArea, TextField } from "../../core/designsystem/index.ts";
import { DetailBar, DetailColumn } from "../../core/designsystem/list-detail.tsx";
import { Text } from "../../core/designsystem/ui/index.ts";
import { useStoredFlag } from "../../core/ui/device-storage.ts";
import {
  LEARNING_INTENTS, WIKI_LINKED_MAX, type LearningKind, type LearningOriginalValue, type LearningSourceRef, type LearningWikiLinkedValue,
  type LearningWikiPage, type LearningWikiValue, type MasteryCreateArgs, type ReadingImportArgs, type TutorChoiceValue,
} from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { riseStyle } from "./motion.tsx";
import { TutorChoiceFields, useTutorOptions } from "./tutor-options.tsx";
import { WikiPicker } from "./wiki-picker.tsx";
import "./create.css";

const TITLE_MAX = 200;
const GOAL_MAX = 4_000;
const READING_MAX = 20;
const CHAIN_KEY = "soguem.learning.create.chain";

interface Chosen {
  key: string;
  source: LearningSourceRef;
  hint: string;
  original: boolean;
}

const ACTIVITIES: readonly { value: LearningKind; label: string }[] = [
  { value: "mastery", label: t("Mastery path") },
  { value: "reading", label: t("Immersive reading") },
];

export function CreateDetail(props: {
  active: boolean;
  entry: number;
  activity?: LearningKind;
  onCreated: (place: { kind: LearningKind; id: string }) => void;
}) {
  const core = useCore();
  const wiki = useQuery<LearningWikiValue>(LEARNING_INTENTS.wiki, {}, [props.active]);
  const keptWiki = useRef<LearningWikiValue | undefined>(undefined);
  if (wiki.data !== undefined) keptWiki.current = wiki.data;
  const wikiValue = wiki.data ?? keptWiki.current;
  const options = useTutorOptions();

  const [activity, setActivity] = useState<LearningKind>(props.activity ?? "mastery");
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set());
  const [files, setFiles] = useState<ReadonlyMap<string, LearningOriginalValue>>(() => new Map());
  const [chain, , setChain] = useStoredFlag(CHAIN_KEY);
  const [goal, setGoal] = useState("");
  const [title, setTitle] = useState("");
  const [picked, setPicked] = useState<TutorChoiceValue | undefined>(undefined);
  const [pending, setPending] = useState(false);
  const [progress, setProgress] = useState<{ done: number; total: number } | undefined>(undefined);
  const [error, setError] = useState<string | undefined>(undefined);
  const firstReading = useRef<string | undefined>(undefined);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => { alive.current = false; };
  }, []);

  const topicBox = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    if (!props.active || activity !== "mastery") return undefined;
    const frame = requestAnimationFrame(() => topicBox.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [props.active, activity]);

  const wantedActivity = props.activity;
  useEffect(() => {
    if (wantedActivity !== undefined) setActivity(wantedActivity);
  }, [wantedActivity, props.entry]);

  const byID = useMemo(() => new Map((wikiValue?.pages ?? []).map((page) => [page.id, page])), [wikiValue]);
  const pages = useMemo(
    () => [...selected].map((id) => byID.get(id)).filter((page): page is LearningWikiPage => page !== undefined),
    [selected, byID],
  );
  const chosen = useMemo<Chosen[]>(() => [
    ...pages.map((page) => ({ key: page.id, source: { kind: "wiki" as const, ref: page.id, title: page.title }, hint: page.path, original: false })),
    ...[...files.values()].map((file) => ({ key: file.path, source: { kind: "file" as const, ref: file.path, title: file.title }, hint: file.ref, original: true })),
  ], [pages, files]);
  const tutor = picked ?? options.value?.defaults ?? {};
  const topic = goal.trim();
  const over = chosen.length > READING_MAX;
  const canStart = activity === "mastery" ? topic !== "" : chosen.length > 0 && !over;

  const linkedIDs = useMemo(() => [...selected].slice(0, WIKI_LINKED_MAX), [selected]);
  const linked = useQuery<LearningWikiLinkedValue>(LEARNING_INTENTS.wikiLinked, linkedIDs.length === 0 ? null : { ids: linkedIDs }, [props.active]);
  const keptLinked = useRef<LearningWikiLinkedValue | undefined>(undefined);
  if (linkedIDs.length === 0) keptLinked.current = undefined;
  else if (linked.data !== undefined) keptLinked.current = linked.data;
  const linkedValue = linkedIDs.length === 0 ? undefined : linked.data ?? keptLinked.current;
  const more = useMemo(() => {
    const originals = [...(linkedValue?.originals ?? []), ...(linkedValue?.linkedOriginals ?? [])].filter((original) => !files.has(original.path));
    const near = (linkedValue?.pages ?? []).filter((id) => byID.has(id) && !selected.has(id));
    const nearSet = new Set(near);
    return {
      pages: near,
      own: originals.filter((original) => selected.has(original.page)),
      near: originals.filter((original) => nearSet.has(original.page)),
    };
  }, [linkedValue, files, byID, selected]);

  const live = useRef({ selected, byID });
  live.current = { selected, byID };

  const addFiles = (originals: readonly LearningOriginalValue[]) => {
    if (originals.length === 0) return;
    setFiles((before) => {
      const next = new Map(before);
      for (const original of originals) if (!next.has(original.path)) next.set(original.path, original);
      return next;
    });
  };
  const addPages = (ids: readonly string[]) => {
    if (ids.length === 0) return;
    setSelected((before) => {
      const next = new Set(before);
      for (const id of ids) if (live.current.byID.has(id)) next.add(id);
      return next;
    });
  };

  const remove = (key: string) => {
    setSelected((before) => {
      if (!before.has(key)) return before;
      const next = new Set(before);
      next.delete(key);
      return next;
    });
    setFiles((before) => {
      if (!before.has(key)) return before;
      const next = new Map(before);
      next.delete(key);
      return next;
    });
  };
  const clear = () => {
    setSelected(new Set());
    setFiles(new Map());
  };

  const pick = (next: ReadonlySet<string>) => {
    const added = [...next].filter((id) => !selected.has(id));
    setSelected(next);
    if (next.size === 0) setFiles(new Map());
    if (!chain || added.length === 0 || added.length > WIKI_LINKED_MAX) return;
    core.intent<LearningWikiLinkedValue>(LEARNING_INTENTS.wikiLinked, { ids: added }).then(
      (value) => {
        if (!alive.current || !added.some((id) => live.current.selected.has(id))) return;
        addPages(value.pages);
        addFiles([...value.originals, ...value.linkedOriginals]);
      },
      (failure: unknown) => { if (alive.current) setError(errorMessage(failure)); },
    );
  };

  const startMastery = () => {
    const args: MasteryCreateArgs = { title: title.trim(), goal: topic, tutor, sources: [] };
    firstReading.current = undefined;
    setPending(true);
    setError(undefined);
    core.intent<{ id: string }>(LEARNING_INTENTS.masteryCreate, args).then(
      (created) => { if (alive.current) props.onCreated({ kind: "mastery", id: created.id }); },
      (failure: unknown) => setError(errorMessage(failure)),
    ).finally(() => setPending(false));
  };

  const startReading = async () => {
    const entries = chosen;
    setPending(true);
    setError(undefined);
    setProgress({ done: 0, total: entries.length });
    try {
      for (const [at, entry] of entries.entries()) {
        const args: ReadingImportArgs = { source: entry.source, tutor };
        const added = await core.intent<{ id: string }>(LEARNING_INTENTS.readingImport, args);
        firstReading.current ??= added.id;
        if (!alive.current) return;
        remove(entry.key);
        setProgress({ done: at + 1, total: entries.length });
      }
      const first = firstReading.current;
      firstReading.current = undefined;
      if (first !== undefined) props.onCreated({ kind: "reading", id: first });
    } catch (failure) {
      setError(errorMessage(failure));
    } finally {
      setPending(false);
      setProgress(undefined);
    }
  };

  const start = () => {
    if (!canStart || pending) return;
    if (activity === "mastery") startMastery();
    else void startReading();
  };

  const tabs = <Tabs id="learning-create-activity" variant="segmented" options={ACTIVITIES} value={activity} onChange={setActivity} />;
  const foot = (
    <>
      {error !== undefined && <InlineError message={error} onDismiss={() => setError(undefined)} />}
      {progress !== undefined && (
        <Text type="supporting" color="secondary" role="status" className="ln-num">
          {t("Adding reading {done} of {total}.", { done: Math.min(progress.done + 1, progress.total), total: progress.total })}
        </Text>
      )}
      <Button variant="primary" disabled={!canStart} pending={pending} onClick={start}>{t("Start")}</Button>
    </>
  );

  return (
    <DetailColumn className="learning-detail" bar={<DetailBar actions={tabs}><span className="ln-detail-title">{t("New learning")}</span></DetailBar>}>
      {activity === "mastery" ? (
        <div key="mastery" className="lc-topic">
          <div className="lc-topic-body">
            <div className="lc-group">
              <Text as="h2" type="large" wordBreak="keep-all" className="lc-heading">{t("What do you want to learn?")}</Text>
              <Text as="p" type="supporting" color="secondary" wordBreak="keep-all" className="lc-text">
                {t("Write the topic and the tutor finds and reads what it needs from your wiki, then builds a path with you.")}
              </Text>
            </div>
            <div className="lc-group">
              <TextArea
                value={goal} onChange={setGoal} aria-label={t("What do you want to learn?")} rows={5} maxLength={GOAL_MAX} ref={topicBox}
                onKeyDown={(event) => {
                  if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey)) return;
                  event.preventDefault();
                  start();
                }}
                placeholder={t("For example: the linear algebra lectures from weeks 1 and 2, before the midterm")}
              />
              {wikiValue !== undefined && !wikiValue.available && (
                <NoticeBar>{t("Your wiki isn't connected, so the tutor teaches from what it knows. Turn on the wiki module and connect a vault to learn from your wiki.")}</NoticeBar>
              )}
            </div>
            <div className="lc-group">
              <Field label={t("Title")} hint={t("Optional. Leave it empty and a title is chosen for you.")}>
                <TextField value={title} onChange={setTitle} aria-label={t("Title")} maxLength={TITLE_MAX} />
              </Field>
              <TutorChoiceFields value={tutor} onChange={setPicked} options={options} disabled={pending} />
            </div>
            <div className="lc-topic-foot">{foot}</div>
          </div>
        </div>
      ) : (
        <div key="reading" className="lc">
          <div className="lc-pick">
            <WikiPicker
              source={{ value: wikiValue, error: wiki.error, refetch: wiki.refetch }} selected={selected} onChange={pick} active={props.active}
              chain={chain} onChain={setChain}
            />
          </div>
          <aside className="lc-setup ln-rise" style={riseStyle(2)} aria-label={t("Selection and settings")}>
            <div className="lc-setup-body">
              <div className="lc-group">
                <div className="lc-chosen-head">
                  <Text as="h2" type="label" className="lc-heading ln-num">
                    {files.size === 0
                      ? t("{n, plural, one {# page selected} other {# pages selected}}", { n: pages.length })
                      : t("{pages, plural, one {# page} other {# pages}} and {files, plural, one {# original} other {# originals}} selected", { pages: pages.length, files: files.size })}
                  </Text>
                  {chosen.length > 0 && <Button variant="ghost" size="xs" disabled={pending} onClick={clear}>{t("Deselect all")}</Button>}
                </div>
                {chosen.length === 0 ? (
                  <Text as="p" type="supporting" color="tertiary" wordBreak="keep-all" className="lc-text">{t("Pick the wiki pages to read with the tutor.")}</Text>
                ) : (
                  <ul className="lc-chosen">
                    {chosen.map((entry) => (
                      <li key={entry.key} className="lc-chosen-row ln-swap">
                        <span className="lc-chosen-title" title={entry.hint}>{entry.source.title}</span>
                        {entry.original && <Chip>{t("Original")}</Chip>}
                        <IconButton size="xs" label={t("Remove {title}", { title: entry.source.title })} disabled={pending} onClick={() => remove(entry.key)}><X size={12} /></IconButton>
                      </li>
                    ))}
                  </ul>
                )}
                {over ? (
                  <Text as="p" type="supporting" color="danger" wordBreak="keep-all" className="lc-text" role="alert">
                    {t("You can start with up to {max} sources. Remove some to start.", { max: READING_MAX })}
                  </Text>
                ) : (
                  <Text as="p" type="supporting" color="secondary" wordBreak="keep-all" className="lc-text">{t("Each selected page becomes its own reading.")}</Text>
                )}
              </div>
              {(more.own.length > 0 || more.pages.length > 0) && (
                <div className="lc-group ln-swap">
                  <Text as="h2" type="label" className="lc-heading">{t("Linked sources")}</Text>
                  <ul className="lc-more">
                    {more.own.length > 0 && (
                      <li className="lc-more-row">
                        <span className="lc-more-text ln-num">
                          {t("{n, plural, one {# original of the selected pages} other {# originals of the selected pages}}", { n: more.own.length })}
                        </span>
                        <Button size="xs" disabled={pending} onClick={() => addFiles(more.own)}>{t("Add")}</Button>
                      </li>
                    )}
                    {more.pages.length > 0 && (
                      <li className="lc-more-row">
                        <span className="lc-more-text ln-num">
                          {more.near.length === 0
                            ? t("{n, plural, one {# linked page} other {# linked pages}}", { n: more.pages.length })
                            : t("{pages, plural, one {# linked page} other {# linked pages}} with {files, plural, one {# original} other {# originals}}", { pages: more.pages.length, files: more.near.length })}
                        </span>
                        <Button
                          size="xs" disabled={pending}
                          onClick={() => {
                            addFiles([...more.own, ...more.near]);
                            addPages(more.pages);
                          }}
                        >
                          {t("Add")}
                        </Button>
                      </li>
                    )}
                  </ul>
                  {more.pages.length > 0 && (
                    <Text as="p" type="supporting" color="tertiary" wordBreak="keep-all" className="lc-text">{t("Each addition reaches one step further.")}</Text>
                  )}
                </div>
              )}
              <div className="lc-group">
                <TutorChoiceFields value={tutor} onChange={setPicked} options={options} disabled={pending} />
              </div>
            </div>
            <div className="lc-setup-foot">{foot}</div>
          </aside>
        </div>
      )}
    </DetailColumn>
  );
}
