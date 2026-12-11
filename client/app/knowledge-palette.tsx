import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { Clock, FileText, Layers, type LucideIcon } from "lucide-react";
import type {
  KnowledgeHitValue, KnowledgeSearchValue, KnowledgeSourceName, KnowledgeStateValue,
} from "../../shared/protocol/knowledge.ts";
import {
  CommandPaletteEmpty, CommandPaletteFooter, CommandPaletteGroup, CommandPaletteInput, CommandPaletteItem, CommandPaletteList,
} from "../core/designsystem/ui/index.ts";
import { Dialog } from "../core/designsystem/ui/index.ts";
import { Kbd } from "../core/designsystem/ui/index.ts";
import { Layout, LayoutContent, LayoutFooter, LayoutHeader } from "../core/designsystem/ui/index.ts";
import { SegmentedControl, SegmentedControlItem } from "../core/designsystem/ui/index.ts";
import { Text } from "../core/designsystem/ui/index.ts";
import { Button, MarkedText, Spinner, cn, useSwap } from "../core/designsystem/index.ts";
import { useLiveSearch } from "../core/data/hooks.ts";
import { navigate } from "../core/ui/nav.ts";
import { isSectionID, sectionInfo } from "../core/ui/sections.ts";
import { readStoredStrings, writeStored } from "../core/ui/device-storage.ts";
import { t } from "../../shared/i18n.ts";
import "./knowledge-palette.css";

const LIMIT = 24;
const RECENT_KEY = "soguem.knowledgeRecent";
const RECENT_LIMIT = 6;

type Filter = "all" | KnowledgeSourceName;
type Item = { kind: "hit"; hit: KnowledgeHitValue; group: number } | { kind: "recent"; query: string };

function sectionIcon(section: string | undefined): LucideIcon {
  return section !== undefined && isSectionID(section) ? sectionInfo(section).icon : FileText;
}

function sectionTitle(section: string | undefined): string | undefined {
  return section !== undefined && isSectionID(section) ? sectionInfo(section).title : undefined;
}

export function KnowledgePalette(props: { open: boolean; onClose: () => void; state: KnowledgeStateValue | undefined }) {
  const { open } = props;
  const [draft, setDraft] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [chosen, setChosen] = useState<string | undefined>(undefined);
  const [recent, setRecent] = useState<string[]>(loadRecent);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) return;
    setDraft("");
    setChosen(undefined);
  }, [open]);

  const search = useLiveSearch<KnowledgeSearchValue>("knowledge.search", draft, { k: LIMIT, ...(filter === "all" ? {} : { sources: [filter] }) }, { enabled: open });
  const value = search.data;
  const typing = draft.trim() !== "";

  const items = useMemo((): Item[] => {
    if (!typing) return recent.map((text) => ({ kind: "recent", query: text }));
    if (value === undefined) return [];
    return [
      ...(value.top !== undefined ? [{ kind: "hit" as const, hit: value.top, group: -1 }] : []),
      ...value.groups.flatMap((group, at) => group.hits.map((hit) => ({ kind: "hit" as const, hit, group: at }))),
    ];
  }, [typing, recent, value]);
  const keyOf = (item: Item) => (item.kind === "hit" ? item.hit.id : `recent:${item.query}`);
  const index = Math.max(0, chosen === undefined ? 0 : items.findIndex((item) => keyOf(item) === chosen));
  const selected = items[index];

  useEffect(() => setChosen(undefined), [draft, filter]);

  const keepRecent = (text: string) => {
    const next = [text, ...recent.filter((entry) => entry !== text)].slice(0, RECENT_LIMIT);
    setRecent(next);
    writeStored(RECENT_KEY, next);
  };
  const pick = (item: Item | undefined, beside = false) => {
    if (item === undefined) return;
    if (item.kind === "recent") {
      setDraft(item.query);
      input.current?.focus();
      return;
    }
    if (item.hit.target === undefined || !isSectionID(item.hit.target.section)) return;
    keepRecent(draft.trim());
    navigate(item.hit.target.section, item.hit.target.args, { beside });
    props.onClose();
  };
  const move = (to: number) => {
    const next = items[Math.min(items.length - 1, Math.max(0, to))];
    if (next !== undefined) setChosen(keyOf(next));
  };
  const jump = (step: 1 | -1) => {
    const here = selected?.kind === "hit" ? selected.group : -1;
    const target = items.findIndex((item) => item.kind === "hit" && (step > 0 ? item.group > here : item.group === here - 1));
    if (step < 0 && here <= 0) move(0);
    else if (target >= 0) move(target);
  };

  const status = props.state?.status;
  const filters: { value: Filter; label: string; icon: LucideIcon }[] = [
    { value: "all", label: t("All"), icon: Layers },
    ...(status?.sources ?? []).map((source) => ({ value: source.name, label: source.label, icon: sectionIcon(source.section) })),
  ];

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.metaKey && /^Digit[1-9]$/.test(event.code)) {
      const next = filters[Number(event.code.slice(5)) - 1];
      if (next !== undefined) {
        event.preventDefault();
        setFilter(next.value);
      }
      return;
    }
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        if (event.metaKey) jump(1);
        else move(index + 1);
        return;
      case "ArrowUp":
        event.preventDefault();
        if (event.metaKey) jump(-1);
        else move(index - 1);
        return;
      case "Enter":
        event.preventDefault();
        pick(selected, event.metaKey);
        return;
      case "Escape":
        if (draft === "") return;
        event.preventDefault();
        event.stopPropagation();
        setDraft("");
        return;
    }
  };

  const pending = search.pending;
  const current = filters.find((entry) => entry.value === filter);
  const error = search.error;
  const lexical = status !== undefined && (!status.embedding || status.embeddedChunks === 0);
  const footnote = error ?? (typing ? value?.note : undefined) ?? status?.indexing.paused
    ?? (lexical
      ? t("Searching by words only, because there is no embedding model or vectors are still being filled. Install the model under Setup status in Settings.")
      : undefined);
  const sourceNames = (status?.sources ?? []).filter((source) => source.onRequest !== true).map((source) => source.label);
  const hint = footnote ?? (typing ? value?.modeLabel : undefined) ?? "";
  return (
    <Dialog
      isOpen={open} onOpenChange={(next) => { if (!next) props.onClose(); }} purpose="info" width={760} padding={0}
      position={{ top: "max(48px, 14vh)" }} aria-label={t("Knowledge search")} className="sp-dialog"
    >
      <Layout
        header={(
          <LayoutHeader hasDivider padding={0}>
            <CommandPaletteInput
              ref={input} value={draft} onValueChange={setDraft} onKeyDown={onKeyDown} label={t("Knowledge search")} data-autofocus=""
              placeholder={filter === "all"
                ? (sourceNames.length === 0 ? t("Search wiki, meetings and boards")
                  : t("Search {sourceNames}", { sourceNames: sourceNames.join(t({ message: ", ", context: "list" })) }))
                : t("Search {label}", { label: current?.label ?? "" })}
              role="combobox" aria-expanded={typing} aria-controls="sp-list" aria-autocomplete="list"
              endContent={(
                <>
                  <span className="sp-spinner">{pending && <Spinner size={12} />}</span>
                  {filters.length > 2 && (
                    <SegmentedControl
                      label={t("Category")} size="sm" value={filter} panelId="sp-list"
                      onChange={(next) => { setFilter(next as Filter); input.current?.focus(); }}
                    >
                      {filters.map((entry, at) => {
                        const Icon = entry.icon;
                        return (
                          <SegmentedControlItem
                            key={entry.value} value={entry.value} label={(at === 0 ? t("{label} (⌘{at})", { label: entry.label, at: at + 1 }) : t("{label} only (⌘{at})", { label: entry.label, at: at + 1 }))} isLabelHidden
                            icon={<Icon size={16} />}
                          />
                        );
                      })}
                    </SegmentedControl>
                  )}
                </>
              )}
            />
          </LayoutHeader>
        )}
        content={(
          <LayoutContent padding={0} isScrollable={false}>
            {typing ? (
              <div className="sp-body">
                <CommandPaletteList id="sp-list" label={t("Search results")} className="sp-list">
                  {value?.top !== undefined && <CommandPaletteGroup heading={t("Best match")}>{renderHit(value.top)}</CommandPaletteGroup>}
                  {value?.groups.map((group) => (
                    <CommandPaletteGroup key={group.source} heading={group.label} className="sp-group">
                      {filter === "all" && (
                        <Button
                          variant="link" size="sm" className="sp-more" tabIndex={-1}
                          onMouseDown={(event) => event.preventDefault()} onClick={() => setFilter(group.source)}
                        >
                          {t("Show only {label}", { label: group.label })}
                        </Button>
                      )}
                      {group.hits.map((hit) => renderHit(hit))}
                    </CommandPaletteGroup>
                  ))}
                  {value === undefined && pending && <CommandPaletteEmpty><Spinner size={18} /></CommandPaletteEmpty>}
                  {value !== undefined && items.length === 0 && !pending && (
                    <CommandPaletteEmpty>{t("No documents match “{query}”.", { query: search.query })}</CommandPaletteEmpty>
                  )}
                </CommandPaletteList>
                <div className="sp-preview">
                  {selected?.kind === "hit" ? <Preview hit={selected.hit} onOpen={(beside) => pick(selected, beside)} /> : null}
                </div>
              </div>
            ) : (
              <div className="sp-start">
                {recent.length > 0 && (
                  <CommandPaletteList label={t("Recent searches")} className="sp-recent">
                    <CommandPaletteGroup heading={t("Recent searches")}>
                      {items.map((item) => item.kind === "recent" && (
                        <CommandPaletteItem
                          key={keyOf(item)} value={keyOf(item)} isSelected={selected === item}
                          onMouseMove={() => setChosen(keyOf(item))} onSelect={() => pick(item)}
                        >
                          <Clock size={16} className="sp-row-icon" />
                          <Text type="label" maxLines={1}>{item.query}</Text>
                        </CommandPaletteItem>
                      ))}
                    </CommandPaletteGroup>
                  </CommandPaletteList>
                )}
                <div className="sp-sources">
                  {(status?.sources ?? []).map((source) => {
                    const Icon = sectionIcon(source.section);
                    return (
                      <span key={source.name} className="sp-source">
                        <Icon size={12} />
                        <Text type="supporting" color="secondary" hasTabularNumbers>{source.label} {source.documents}</Text>
                      </span>
                    );
                  })}
                  <Text type="supporting" color="secondary">{t("Finds by meaning, even when the words differ.")}</Text>
                </div>
              </div>
            )}
          </LayoutContent>
        )}
        footer={(
          <LayoutFooter hasDivider padding={0}>
            <CommandPaletteFooter className="sp-foot">
              <span className="sp-foot-note truncate" data-error={error !== undefined ? "" : undefined} title={hint}>{hint}</span>
              <Hint keys={["↑", "↓"]}>{t("Move")}</Hint>
              <Hint keys={["↩"]}>{t("Open")}</Hint>
              <Hint keys={["⌘+↩"]}>{t("Open beside")}</Hint>
              <Hint keys={["esc"]}>{typing ? t("Clear") : t("Close")}</Hint>
            </CommandPaletteFooter>
          </LayoutFooter>
        )}
      />
    </Dialog>
  );

  function renderHit(hit: KnowledgeHitValue) {
    const item = items.find((entry) => entry.kind === "hit" && entry.hit.id === hit.id);
    const Icon = sectionIcon(hit.target?.section);
    return (
      <CommandPaletteItem
        key={hit.id} value={hit.id} isSelected={selected?.kind === "hit" && selected.hit.id === hit.id} className="sp-row"
        onMouseMove={() => setChosen(hit.id)} onSelect={() => pick(item)}
      >
        <Icon size={16} className="sp-row-icon" />
        <span className="sp-row-main">
          <Text type="label" maxLines={1}>
            {hit.title}
            {hit.heading !== undefined && <Text type="label" color="secondary"> · {hit.heading}</Text>}
          </Text>
          <Text type="supporting" color="secondary" maxLines={1}>
            {hit.meta !== undefined && <>{hit.meta} · </>}
            <MarkedText parts={hit.snippet} />
          </Text>
        </span>
      </CommandPaletteItem>
    );
  }
}

function Preview(props: { hit: KnowledgeHitValue; onOpen: (beside: boolean) => void }) {
  const { hit } = props;
  const where = sectionTitle(hit.target?.section);
  const swap = useSwap(hit.id);
  return (
    <div className={cn("sp-preview-body", swap)}>
      <div className="sp-preview-head">
        <Text as="div" type="large" weight="semibold" wordBreak="break-word">{hit.title}</Text>
        <Text as="div" type="supporting" color="secondary" maxLines={1}>{[hit.sourceLabel, hit.meta].filter((part) => part !== undefined).join(" · ")}</Text>
      </div>
      {hit.description !== undefined && <Text as="div" type="body" color="secondary">{hit.description}</Text>}
      {hit.heading !== undefined && <Text as="div" type="label" weight="semibold" wordBreak="break-word">{hit.heading}</Text>}
      <div className="sp-preview-text selectable"><MarkedText parts={hit.excerpt} /></div>
      {hit.target !== undefined && (
        <div className="sp-preview-actions">
          <Button size="sm" onMouseDown={(event) => event.preventDefault()} onClick={() => props.onOpen(false)}>
            {where === undefined ? t("Open") : t("Open in {where}", { where })}
          </Button>
          <Button size="sm" variant="ghost" onMouseDown={(event) => event.preventDefault()} onClick={() => props.onOpen(true)}>{t("Open beside")}</Button>
        </div>
      )}
    </div>
  );
}

function Hint(props: { keys: readonly string[]; children: ReactNode }) {
  return <span className="sp-hint">{props.keys.map((key) => <Kbd key={key} keys={key} />)}{props.children}</span>;
}

function loadRecent(): string[] {
  return readStoredStrings(RECENT_KEY).slice(0, RECENT_LIMIT);
}
