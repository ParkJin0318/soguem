import { DetailBar, DetailColumn, ListColumn, ListDetail } from "../../core/designsystem/list-detail.tsx";
import { useCallback, useEffect, useId, useState, type KeyboardEvent } from "react";
import { GIT_INTENTS, GIT_TOPIC, type GitActionReply, type GitCommitMessage, type GitStateValue } from "../../../shared/protocol/git.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { AlertTriangle, ChevronDown, ChevronUp, FolderGit2 } from "lucide-react";
import { Badge, Banner, EmptyState, Tab, TabList, Text } from "../../core/designsystem/ui/index.ts";
import { Button, IconButton, PageHeader, Spinner } from "../../core/designsystem/index.ts";
import { useCore, useTopic } from "../../core/data/hooks.ts";
import { ChangesDetail, ChangesSidebar, EMPTY_DRAFT, type ChangesSelection, type CommitDraft } from "./changes.tsx";
import { CloneDialog } from "./clone.tsx";
import { DEFAULT_VIEW, type DiffView } from "./diff.tsx";
import { gitFixtureRequested } from "./fixture-route.ts";
import { HistoryDetail, HistorySidebar } from "./history.tsx";
import { StatusBar } from "./status-bar.tsx";
import { RemoteButton, Toolbar, addLocalRepository, type Report } from "./toolbar.tsx";
import { EntryPane } from "./workbench.tsx";
import "./git.css";

type Pane = "changes" | "history";

interface Local {
  pane: Pane;
  changes?: ChangesSelection;
  commits: string[];
  reading: boolean;
  draft: CommitDraft;
}

const FRESH: Local = { pane: "changes", commits: [], reading: false, draft: EMPTY_DRAFT };

export function GitView(props: { active: boolean }) {
  const client = useCore();
  const state = useTopic<GitStateValue>(GIT_TOPIC);
  const viewer = useId();
  const panel = useId();
  const [locals, setLocals] = useState<ReadonlyMap<string, Local>>(new Map());
  const [view, setView] = useState<DiffView>(DEFAULT_VIEW);
  const [error, setError] = useState<string | undefined>(undefined);
  const [message, setMessage] = useState<string | undefined>(undefined);
  const [cloning, setCloning] = useState(false);

  useEffect(() => {
    if (gitFixtureRequested()) void import("./dev-fixture.ts").then((fixture) => fixture.install(client));
  }, [client]);
  useEffect(() => {
    if (!props.active) return;
    void client.intent(GIT_INTENTS.watch, { viewer, on: true }).catch(() => undefined);
    return () => { void client.intent(GIT_INTENTS.watch, { viewer, on: false }).catch(() => undefined); };
  }, [client, viewer, props.active]);

  const report: Report = {
    error: useCallback((failure: unknown) => { setMessage(undefined); setError(errorMessage(failure)); }, []),
    message: useCallback((text: string) => { setError(undefined); setMessage(text); }, []),
  };
  const repository = state?.repository;
  const id = repository?.id ?? "";
  const local = locals.get(id) ?? FRESH;
  const update = useCallback((patch: Partial<Local>) => setLocals((previous) => {
    const next = new Map(previous);
    next.set(id, { ...(previous.get(id) ?? FRESH), ...patch });
    return next;
  }), [id]);
  const onSelectCommits = useCallback((commits: string[]) => update({ commits }), [update]);
  const files = repository?.files ?? [];
  const first: ChangesSelection | undefined = files[0] === undefined ? undefined : { kind: "file", path: files[0].path };
  const picked = local.changes;
  const remaining = picked?.kind === "files" ? picked.paths.filter((path) => files.some((file) => file.path === path)) : [];
  const changes: ChangesSelection | undefined = picked?.kind === "stash" ? (repository?.stash !== undefined ? picked : first)
    : picked?.kind === "files" ? (remaining.length > 1 ? { kind: "files", paths: remaining } : remaining[0] !== undefined ? { kind: "file", path: remaining[0] } : first)
    : picked !== undefined && files.some((file) => file.path === picked.path) ? picked
    : first;
  const openSubmodule = useCallback((path: string) => {
    void client.intent(GIT_INTENTS.addRepository, { path }, { key: GIT_INTENTS.addRepository }).catch(report.error);
  }, [client, report.error]);

  if (state === undefined) return <div className="git"><div className="git-center"><Spinner /></div></div>;

  const amend = (message: GitCommitMessage) => update({ pane: "changes", reading: false, draft: { ...message, amend: true } });
  const undone = (message: GitCommitMessage) => update({ pane: "changes", reading: false, draft: { ...message, amend: false } });
  const ready = repository !== undefined && repository.error === undefined ? repository : undefined;
  const shown = ready !== undefined && local.reading && (local.pane === "changes" ? changes !== undefined : local.commits.length > 0);
  const fileAt = local.pane === "changes" && changes?.kind === "file" ? files.findIndex((file) => file.path === changes.path) : -1;
  const stepFile = (by: number) => {
    const next = files[fileAt + by];
    if (fileAt >= 0 && next !== undefined) update({ changes: { kind: "file", path: next.path } });
  };
  const onDetailKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!event.altKey || event.metaKey || event.ctrlKey || event.shiftKey || fileAt < 0) return;
    if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
    event.preventDefault();
    stepFile(event.key === "ArrowUp" ? -1 : 1);
  };
  const notice = message ?? repository?.notice;

  return (
    <div className="git">
      {error !== undefined && (
        <EntryPane className="git-banner-slot">
          <Banner
            className="git-banner" container="section" status="error" role="alert" title={<span className="selectable">{error}</span>}
            isDismissable dismissLabel={t("Close")} onDismiss={() => setError(undefined)}
          />
        </EntryPane>
      )}
      {repository?.conflict !== undefined && (
        <EntryPane className="git-banner-slot">
          <Banner
            className="git-banner" container="section" status="warning" title={repository.conflict.title} description={repository.conflict.detail}
            endContent={(
              <>
                <Button size="sm" disabled={repository.busy !== undefined} onClick={() => void client.intent(GIT_INTENTS.abortConflict, {}, { key: GIT_INTENTS.abortConflict }).catch(report.error)}>
                  {repository.conflict.abortLabel}
                </Button>
                <Button
                  size="sm" variant="primary" disabled={!repository.conflict.canContinue || repository.busy !== undefined}
                  onClick={() => void client.intent<GitActionReply | null>(GIT_INTENTS.continueConflict, {}, { key: GIT_INTENTS.continueConflict }).then((reply) => {
                    if (reply?.message !== undefined) report.message(reply.message);
                  }, report.error)}
                >
                  {repository.conflict.continueLabel}
                </Button>
              </>
            )}
          />
        </EntryPane>
      )}
      {(state.cloning ?? []).map((item) => (
        <EntryPane key={item.location} className="git-banner-slot">
          <Banner
            className="git-banner" container="section" status="info" icon={<Spinner size={14} />}
            title={t("Cloning {name}", { name: item.name })} description={item.location}
          />
        </EntryPane>
      ))}
      {notice !== undefined && (
        <EntryPane key={message !== undefined ? "message" : "notice"} className="git-banner-slot">
          <Banner
            className="git-banner" container="section" status="info" title={notice}
            {...(message !== undefined ? { isDismissable: true, dismissLabel: t("Close"), onDismiss: () => setMessage(undefined) } : {})}
          />
        </EntryPane>
      )}
      <ListDetail className="git-split" open={shown} onBack={() => update({ reading: false })} backLabel={local.pane === "changes" ? t("Changes") : t("History")}>
        <ListColumn label={t("Changes and history")}>
          <PageHeader title="Git" divider={false}>
            {ready !== undefined && <RemoteButton repository={ready} report={report} />}
          </PageHeader>
          <Toolbar state={state} report={report} onClone={() => setCloning(true)} />
          {repository === undefined ? (
            state.repositories.length === 0
              ? (
                <EmptyState
                  className="git-empty" icon={<FolderGit2 size={24} />} title={t("No repositories")}
                  description={t("Clone a GitHub repository or add a repository on this Mac.")}
                  actions={(
                    <>
                      <Button variant="primary" onClick={() => setCloning(true)}>{t("Clone repository…")}</Button>
                      {window.soguemShell !== undefined && <Button onClick={() => void addLocalRepository(client, report)}>{t("Add local repository…")}</Button>}
                    </>
                  )}
                />
              )
              : <div className="git-center"><Spinner /></div>
          ) : repository.error !== undefined ? (
            <EmptyState className="git-empty" icon={<AlertTriangle size={24} />} title={t("Couldn't read the repository")} description={repository.error} />
          ) : (
            <>
              <TabList
                className="git-pane-tabs" role="tablist" aria-label={t("Changes and history")} size="sm"
                value={local.pane} onChange={(pane) => update({ pane: pane as Pane })}
              >
                <Tab value="changes" label={t("Changes")} panelId={panel} {...(repository.files.length > 0 ? { endContent: <Badge variant="neutral" label={repository.files.length} /> } : {})} />
                <Tab value="history" label={t("History")} panelId={panel} />
              </TabList>
              <div id={panel} role="tabpanel" aria-label={local.pane === "changes" ? t("Changes") : t("History")} className="git-pane">
                {local.pane === "changes" ? (
                  <ChangesSidebar
                    repository={repository} selection={changes} onSelect={(selection) => update({ changes: selection })} onOpen={() => update({ reading: true })}
                    draft={local.draft} onDraft={(draft) => update({ draft })} report={report} onShowHistory={() => update({ pane: "history" })}
                  />
                ) : (
                  <HistorySidebar
                    repository={repository} selected={local.commits} onSelect={onSelectCommits} onOpen={() => update({ reading: true })}
                    onAmend={amend} onUndone={undone} onReset={() => update({ pane: "changes" })} report={report}
                  />
                )}
              </div>
            </>
          )}
        </ListColumn>
        <DetailColumn
          onKeyDown={onDetailKey}
          swap={local.pane !== "changes" ? local.commits.join("\n") : changes?.kind === "file" ? changes.path : changes?.kind === "files" ? changes.paths.join("\n") : changes?.kind}
          bar={(
            <DetailBar
              {...(fileAt >= 0 ? {
                actions: (
                  <>
                    <Text type="supporting" color="secondary" hasTabularNumbers>{fileAt + 1} / {files.length}</Text>
                    <IconButton size="sm" label={t("Previous file (⌥↑)")} disabled={fileAt === 0} onClick={() => stepFile(-1)}><ChevronUp size={16} /></IconButton>
                    <IconButton size="sm" label={t("Next file (⌥↓)")} disabled={fileAt === files.length - 1} onClick={() => stepFile(1)}><ChevronDown size={16} /></IconButton>
                  </>
                ),
              } : {})}
            />
          )}
        >
          {!shown || ready === undefined ? null : local.pane === "changes"
            ? <ChangesDetail repository={ready} selection={changes} view={view} onView={setView} report={report} />
            : <HistoryDetail key={ready.id} shas={local.commits} view={view} onView={setView} onOpenSubmodule={openSubmodule} />}
        </DetailColumn>
        <CloneDialog open={cloning} onClose={() => setCloning(false)} report={report} />
      </ListDetail>
      <StatusBar state={state} repository={repository} />
    </div>
  );
}
