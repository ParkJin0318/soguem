import { useEffect, useState, type KeyboardEvent } from "react";
import { LEGACY_AGENT_KIND, agentLabel } from "../../../shared/session/agent-protocol.ts";
import type { SessionSearchHit, SessionSearchResult } from "../../../shared/session/history.ts";
import { t } from "../../../shared/i18n.ts";
import {
  CommandPaletteEmpty, CommandPaletteFooter, CommandPaletteInput, CommandPaletteItem, CommandPaletteList,
  Dialog, Kbd, Layout, LayoutContent, LayoutFooter, LayoutHeader, Text,
} from "../../core/designsystem/ui/index.ts";
import { Chip, Spinner } from "../../core/designsystem/index.ts";
import { cn } from "../../core/designsystem/cn.ts";
import { useQuery } from "../../core/data/hooks.ts";
import { pickerTime } from "../../core/session/local.ts";

const DEBOUNCE_MS = 180;

export interface SessionSearchStart {
  query?: string;
  directory?: string;
  directoryLabel?: string;
}

export function SessionSearchPalette(props: { open: boolean; start?: SessionSearchStart | undefined; onClose: () => void; onPick: (hit: SessionSearchHit) => void }) {
  const { open, start } = props;
  const [draft, setDraft] = useState("");
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const [scoped, setScoped] = useState(false);

  useEffect(() => {
    if (!open) return;
    setDraft(start?.query ?? "");
    setQuery(start?.query ?? "");
    setScoped(start?.directory !== undefined);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const timer = setTimeout(() => setQuery(draft), DEBOUNCE_MS);
    return () => clearTimeout(timer);
  }, [draft, open]);

  useEffect(() => {
    if (open) return;
    setDraft("");
    setQuery("");
    setIndex(0);
  }, [open]);

  const directory = scoped ? start?.directory : undefined;
  const result = useQuery<SessionSearchResult>("sessions.search", open ? { query, ...(directory !== undefined ? { directory } : {}) } : null);
  const hits = result.data?.hits ?? [];
  useEffect(() => setIndex(0), [result.data]);

  const pick = (hit: SessionSearchHit | undefined) => {
    if (hit === undefined) return;
    props.onPick(hit);
    props.onClose();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setIndex((value) => Math.min(Math.max(0, hits.length - 1), value + 1));
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setIndex((value) => Math.max(0, value - 1));
    } else if (event.key === "Enter") {
      event.preventDefault();
      pick(hits[index]);
    } else if (event.key === "Escape" && draft !== "") {
      event.preventDefault();
      event.stopPropagation();
      setDraft("");
    }
  };

  return (
    <Dialog
      isOpen={open} onOpenChange={(next) => { if (!next) props.onClose(); }} purpose="info" width={600} padding={0}
      position={{ top: "max(48px, 14vh)" }} aria-label={t("Search past sessions")}
    >
      <Layout
        header={(
          <LayoutHeader hasDivider padding={0}>
            <CommandPaletteInput
              value={draft} onValueChange={setDraft} onKeyDown={onKeyDown} label={t("Search past sessions")} data-autofocus=""
              placeholder={t("Search past session titles and conversations")}
              endContent={result.loading ? <Spinner size={12} /> : undefined}
            />
            {start?.directory !== undefined && (
              <div className="flex items-center gap-1 px-3 pb-2" role="group" aria-label={t("Search scope")}>
                <button type="button" className={cn("ui-pill", scoped && "bg-raised text-ink")} aria-pressed={scoped} onClick={() => setScoped(true)}>{t("This folder")}{start.directoryLabel !== undefined ? ` · ${start.directoryLabel}` : ""}</button>
                <button type="button" className={cn("ui-pill", !scoped && "bg-raised text-ink")} aria-pressed={!scoped} onClick={() => setScoped(false)}>{t("All folders")}</button>
              </div>
            )}
          </LayoutHeader>
        )}
        content={(
          <LayoutContent padding={0} isScrollable={false}>
            <CommandPaletteList label={t("Past sessions")} className="max-h-[420px]">
              {result.loading && hits.length === 0 ? (
                <CommandPaletteEmpty><Spinner size={16} /></CommandPaletteEmpty>
              ) : hits.length === 0 ? (
                <CommandPaletteEmpty>
                  {query.trim() === ""
                    ? (scoped ? t("No past sessions ran in this folder.") : t("No past sessions."))
                    : t("No sessions match “{query}”.", { query })}
                </CommandPaletteEmpty>
              ) : (
                hits.map((hit, at) => (
                  <CommandPaletteItem
                    key={`${hit.agent ?? LEGACY_AGENT_KIND}:${hit.sessionID}`} value={hit.sessionID} isSelected={at === index}
                    onMouseMove={() => setIndex(at)} onSelect={() => pick(hit)}
                  >
                    <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                      <div className="flex min-w-0 items-center gap-2">
                        <Text type="label" maxLines={1} className="min-w-0 flex-1">{hit.title}</Text>
                        {hit.agent !== undefined && <Chip>{agentLabel(hit.agent)}</Chip>}
                      </div>
                      <Text type="supporting" color="secondary" maxLines={1}>
                        {[hit.directoryLabel, pickerTime(hit.modifiedAt), hit.snippet].filter((part) => part !== undefined && part !== "").join(" · ")}
                      </Text>
                    </div>
                  </CommandPaletteItem>
                ))
              )}
            </CommandPaletteList>
          </LayoutContent>
        )}
        footer={(
          <LayoutFooter hasDivider padding={0}>
            <CommandPaletteFooter>
              <span className="min-w-0 flex-1 truncate">
                {result.data?.partial === true ? t("Only part of the recent history was scanned.") : t("Past Claude and Antigravity sessions")}
              </span>
              <span className="flex items-center gap-1"><Kbd keys="↑" /><Kbd keys="↓" />{t("Move")}</span>
              <span className="flex items-center gap-1"><Kbd keys="↩" />{t("Open")}</span>
              <span className="flex items-center gap-1"><Kbd keys="esc" />{draft !== "" ? t("Clear") : t("Close")}</span>
            </CommandPaletteFooter>
          </LayoutFooter>
        )}
      />
    </Dialog>
  );
}
