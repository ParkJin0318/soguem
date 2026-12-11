import { useState, type CSSProperties, type ReactNode } from "react";
import { Bookmark, X } from "lucide-react";
import { Chip, IconButton, Tabs, cn } from "../../core/designsystem/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import type { ReadingAnnotationValue, ReadingMaterialValue } from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";
import { currentOutlineIndex } from "./reading-marks.ts";
import "./motion.css";

export type ReadingSideTab = "outline" | "marks" | "vocabulary";

const TABS: readonly { value: ReadingSideTab; label: string }[] = [
  { value: "outline", label: t("Outline") },
  { value: "marks", label: t("Highlights") },
  { value: "vocabulary", label: t("Words") },
];

const LEVEL_MAX = 5;

export function ReadingSide(props: {
  id: string;
  open: boolean;
  value: ReadingMaterialValue;
  unit: number;
  tab: ReadingSideTab;
  onTab: (tab: ReadingSideTab) => void;
  onGo: (unit: number) => void;
  onBookmark: (unit: number, on: boolean) => void;
  onDeleteAnnotation: (annotationID: string) => void;
  onDeleteVocabulary: (entryID: string) => void;
}) {
  const { value, unit, tab } = props;
  const [seen, setSeen] = useState<readonly ReadingSideTab[]>([tab]);
  const [switched, setSwitched] = useState(false);
  if (!seen.includes(tab)) {
    setSeen([...seen, tab]);
    setSwitched(true);
  }
  const panel = (name: ReadingSideTab) => ({
    role: "tabpanel", "aria-label": TABS.find((option) => option.value === name)?.label, hidden: tab !== name,
    className: tab === name ? cn("flex min-w-0 flex-col gap-3", switched && "ln-swap") : "hidden",
  } as const);
  return (
    <aside id={props.id} className="lr-side" data-open={props.open ? "" : undefined} inert={!props.open} aria-label={t("Outline, highlights and vocabulary")}>
      <div className="lr-side-inner">
        <div className="lr-side-tabs">
          <Tabs id="learning-reading-side" variant="segmented" options={TABS} value={tab} onChange={props.onTab} />
        </div>
        <div className="lr-side-body [scrollbar-gutter:stable]">
          {seen.includes("outline") && (
            <div {...panel("outline")}><OutlineList value={value} unit={unit} onGo={props.onGo} onBookmark={props.onBookmark} /></div>
          )}
          {seen.includes("marks") && (
            <div {...panel("marks")}>
              <MarkList value={value} unit={unit} onGo={props.onGo} onBookmark={props.onBookmark} onDelete={props.onDeleteAnnotation} />
            </div>
          )}
          {seen.includes("vocabulary") && (
            <div {...panel("vocabulary")}><VocabularyList value={value} onGo={props.onGo} onDelete={props.onDeleteVocabulary} /></div>
          )}
        </div>
      </div>
    </aside>
  );
}

function GroupTitle(props: { children: ReactNode }) {
  return <Text as="h3" type="supporting" color="secondary" weight="medium" className="lr-side-title">{props.children}</Text>;
}

function SideNote(props: { title: string; hint?: string }) {
  return (
    <div className="flex min-w-0 flex-col">
      <Text as="p" type="supporting" color="secondary" className="lr-side-note">{props.title}</Text>
      {props.hint !== undefined && <Text as="p" type="supporting" color="tertiary" className="lr-side-note">{props.hint}</Text>}
    </div>
  );
}

function BookmarkList(props: { bookmarks: readonly number[]; unit: number; onGo: (unit: number) => void; onBookmark: (unit: number, on: boolean) => void }) {
  if (props.bookmarks.length === 0) return null;
  return (
    <section className="lr-side-group" aria-label={t("Bookmarks")}>
      <GroupTitle>{t("Bookmarks")}</GroupTitle>
      <ul className="lr-side-list">
        {props.bookmarks.map((bookmark) => (
          <li key={bookmark} className="lr-side-item">
            <button type="button" className="lr-side-row" aria-current={bookmark === props.unit ? "true" : undefined} onClick={() => props.onGo(bookmark)}>
              <Bookmark size={14} aria-hidden className="lr-side-row-icon" />
              <span className="lr-side-row-text ln-num">{t("p. {page}", { page: bookmark + 1 })}</span>
            </button>
            <IconButton size="xs" label={t("Remove the bookmark")} onClick={() => props.onBookmark(bookmark, false)}><X size={12} /></IconButton>
          </li>
        ))}
      </ul>
    </section>
  );
}

function OutlineList(props: { value: ReadingMaterialValue; unit: number; onGo: (unit: number) => void; onBookmark: (unit: number, on: boolean) => void }) {
  const { outline, bookmarks } = props.value;
  if (outline.length === 0) {
    return (
      <>
        <BookmarkList bookmarks={bookmarks} unit={props.unit} onGo={props.onGo} onBookmark={props.onBookmark} />
        <SideNote title={t("This document has no outline.")} />
      </>
    );
  }
  const current = currentOutlineIndex(outline, props.unit);
  return (
    <ul className="lr-side-list" aria-label={t("Outline")}>
      {outline.map((entry, index) => (
        <li key={`${index}:${entry.unit}`}>
          <button
            type="button" className="lr-side-row" data-kind="outline" aria-current={index === current ? "true" : undefined}
            style={{ "--lr-level": Math.max(0, Math.min(LEVEL_MAX, entry.level - 1)) } as CSSProperties} onClick={() => props.onGo(entry.unit)}
          >
            <span className="lr-side-row-text" title={entry.title}>{entry.title}</span>
            <span className="lr-side-row-page ln-num">{entry.unit + 1}</span>
          </button>
        </li>
      ))}
    </ul>
  );
}

function byPlace(a: ReadingAnnotationValue, b: ReadingAnnotationValue): number {
  return a.unit - b.unit || a.createdAt.localeCompare(b.createdAt);
}

function MarkList(props: {
  value: ReadingMaterialValue; unit: number; onGo: (unit: number) => void; onBookmark: (unit: number, on: boolean) => void; onDelete: (annotationID: string) => void;
}) {
  const { annotationList, bookmarks } = props.value;
  if (annotationList.length === 0 && bookmarks.length === 0) {
    return <SideNote title={t("No highlights yet.")} hint={t("Select text in the document to highlight it or add a note.")} />;
  }
  return (
    <>
      <BookmarkList bookmarks={bookmarks} unit={props.unit} onGo={props.onGo} onBookmark={props.onBookmark} />
      {annotationList.length > 0 && (
        <section className="lr-side-group" aria-label={t("Highlights and notes")}>
          {bookmarks.length > 0 && <GroupTitle>{t("Highlights and notes")}</GroupTitle>}
          <ul className="lr-side-list">
            {[...annotationList].sort(byPlace).map((annotation) => (
              <li key={annotation.id} className="lr-side-item" data-align="start">
                <button type="button" className="lr-note" onClick={() => props.onGo(annotation.unit)}>
                  <span className="lr-note-head">
                    <span className="lr-note-page ln-num">{t("p. {page}", { page: annotation.unit + 1 })}</span>
                    {annotation.by === "tutor" && <Chip>{t("Tutor")}</Chip>}
                  </span>
                  {annotation.quote !== "" && <span className="lr-note-quote" title={annotation.quote}>{annotation.quote}</span>}
                  {annotation.note !== "" && <span className="lr-note-text">{annotation.note}</span>}
                </button>
                <IconButton size="xs" label={t("Delete this highlight")} onClick={() => props.onDelete(annotation.id)}><X size={12} /></IconButton>
              </li>
            ))}
          </ul>
        </section>
      )}
    </>
  );
}

function VocabularyList(props: { value: ReadingMaterialValue; onGo: (unit: number) => void; onDelete: (entryID: string) => void }) {
  const { vocabulary } = props.value;
  if (vocabulary.length === 0) {
    return <SideNote title={t("No vocabulary yet.")} hint={t("Ask the tutor to pick out the vocabulary on a page.")} />;
  }
  return (
    <ul className="lr-side-list" aria-label={t("Vocabulary")}>
      {vocabulary.map((entry) => {
        const body = (
          <>
            <span className="lr-note-head">
              <span className="lr-word-term" title={entry.term}>{entry.term}</span>
              {entry.unit !== undefined && <span className="lr-note-page ln-num">{t("p. {page}", { page: entry.unit + 1 })}</span>}
            </span>
            {entry.meaning !== "" && <span className="lr-note-text">{entry.meaning}</span>}
            {entry.example !== undefined && entry.example !== "" && <span className="lr-word-example">{entry.example}</span>}
          </>
        );
        const unit = entry.unit;
        return (
          <li key={entry.id} className="lr-side-item" data-align="start">
            {unit === undefined
              ? <div className="lr-note" data-static="">{body}</div>
              : <button type="button" className="lr-note" onClick={() => props.onGo(unit)}>{body}</button>}
            <IconButton size="xs" label={t("Delete this word")} onClick={() => props.onDelete(entry.id)}><X size={12} /></IconButton>
          </li>
        );
      })}
    </ul>
  );
}
