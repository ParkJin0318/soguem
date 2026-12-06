import { useId, useState } from "react";
import { BookMarked, GitFork, Lock, RefreshCw } from "lucide-react";
import { Badge, Item, Tab as TabItem, TabList, Text } from "../../core/designsystem/ui/index.ts";
import {
  GIT_INTENTS, type GitClonePreview, type GitHubRepositoriesValue, type GitHubRepositoryItem,
} from "../../../shared/protocol/git.ts";
import { Button, Dialog, Field, IconButton, Spinner, TextField, VirtualList } from "../../core/designsystem/index.ts";
import { useCore, useQuery } from "../../core/data/hooks.ts";
import { PlannedPath } from "./parts.tsx";
import type { Report } from "./toolbar.tsx";
import { t } from "../../../shared/i18n.ts";

type Tab = "github" | "url";

type Row = { kind: "group"; title: string } | { kind: "repository"; item: GitHubRepositoryItem };

const ROW_HEIGHT = 28;
const GROUP_HEIGHT = 32;

export function CloneDialog(props: { open: boolean; onClose: () => void; report: Report }) {
  const client = useCore();
  const [tab, setTab] = useState<Tab>("github");
  const [filter, setFilter] = useState("");
  const [picked, setPicked] = useState<GitHubRepositoryItem | undefined>(undefined);
  const [typed, setTyped] = useState("");
  const [parent, setParent] = useState<string | undefined>(undefined);
  const [refreshing, setRefreshing] = useState(false);
  const [seen, setSeen] = useState(false);
  const panel = useId();
  if (props.open !== seen) {
    setSeen(props.open);
    if (props.open) {
      setTab("github");
      setFilter("");
      setPicked(undefined);
      setTyped("");
      setParent(undefined);
    }
  }
  const list = useQuery<GitHubRepositoriesValue>(GIT_INTENTS.gitHubRepositories, props.open ? {} : null);
  const url = tab === "github" ? picked?.url ?? "" : typed.trim();
  const preview = useQuery<GitClonePreview>(GIT_INTENTS.previewClone, props.open ? { url, ...(parent !== undefined ? { parent } : {}) } : null);
  const plan = preview.data;
  const valid = url !== "" && plan !== undefined && plan.blocked === undefined && !preview.loading;
  const shell = window.soguemShell;

  const refresh = () => {
    setRefreshing(true);
    void client.intent(GIT_INTENTS.gitHubRepositories, { refresh: true }).then(list.refetch, props.report.error).finally(() => setRefreshing(false));
  };
  const start = (target: string) => {
    props.onClose();
    void client.intent(GIT_INTENTS.clone, { url: target, ...(parent !== undefined ? { parent } : {}) }, { key: GIT_INTENTS.clone }).catch(props.report.error);
  };
  const submit = () => { if (valid) start(url); };

  return (
    <Dialog
      open={props.open} onClose={props.onClose} title={t("Clone a repository")} width={560}
      actions={(
        <>
          <Button onClick={props.onClose}>{t("Cancel")}</Button>
          <Button variant="primary" disabled={!valid} onClick={submit}>{plan?.confirmLabel ?? t("Clone")}</Button>
        </>
      )}
    >
      <TabList role="tablist" aria-label={t("Where to clone from")} size="sm" value={tab} onChange={(next) => setTab(next as Tab)}>
        <TabItem value="github" label="GitHub" panelId={panel} />
        <TabItem value="url" label="URL" panelId={panel} />
      </TabList>
      <div id={panel} role="tabpanel" aria-label={tab === "github" ? "GitHub" : "URL"}>
      {tab === "github" ? (
        <GitHubList
          value={list.data} error={list.error} loading={list.loading || refreshing} filter={filter} onFilter={setFilter}
          picked={picked} onPick={setPicked} onSubmit={submit} onStart={(item) => start(item.url)} onRefresh={refresh}
        />
      ) : (
        <Field
          label={t("Repository URL")}
          hint={t("For a GitHub repository, owner/name is enough. The clone URL follows gh's git protocol.")}
        >
          <TextField
            autoFocus placeholder={t("https://github.com/owner/name.git or owner/name")} value={typed} onChange={setTyped}
            onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) submit(); }}
          />
        </Field>
      )}
      </div>
      <PlannedPath
        location={plan?.location ?? "…"} blocked={url !== "" && plan?.blocked !== undefined}
        {...(shell !== undefined ? { onChange: () => void shell.chooseDirectory(plan?.parent).then((path) => { if (path) setParent(path); }) } : {})}
      />
      <Text as="div" type="supporting" color="secondary" className="git-clone-hint" data-blocked={String(url !== "" && plan?.blocked !== undefined)}>
        {url === "" || plan === undefined ? "" : plan.blocked ?? plan.hint}
      </Text>
    </Dialog>
  );
}

function GitHubList(props: {
  value: GitHubRepositoriesValue | undefined; error: string | undefined; loading: boolean; filter: string; onFilter: (filter: string) => void;
  picked: GitHubRepositoryItem | undefined; onPick: (item: GitHubRepositoryItem) => void; onSubmit: () => void;
  onStart: (item: GitHubRepositoryItem) => void; onRefresh: () => void;
}) {
  const { value } = props;
  const needle = props.filter.trim().toLowerCase();
  const rows: Row[] = (value?.groups ?? []).flatMap((group) => {
    const items = needle === "" ? group.repositories : group.repositories.filter((item) => item.fullName.toLowerCase().includes(needle));
    return items.length === 0 ? [] : [{ kind: "group", title: group.title } as Row, ...items.map((item): Row => ({ kind: "repository", item }))];
  });
  const first = rows.find((row): row is Extract<Row, { kind: "repository" }> => row.kind === "repository")?.item;
  const failure = value?.error ?? props.error;
  return (
    <div className="git-clone-github">
      <div className="git-clone-filter">
        <TextField
          autoFocus placeholder={t("Filter your repositories")} value={props.filter} onChange={props.onFilter}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
            if (props.picked === undefined && first !== undefined) props.onPick(first);
            else props.onSubmit();
          }}
        />
        <IconButton label={t("Refresh list")} size="md" pending={props.loading} disabled={props.loading} onClick={props.onRefresh}><RefreshCw size={16} /></IconButton>
      </div>
      <div className="git-clone-list" role="listbox" aria-label={t("GitHub repositories")}>
        {failure !== undefined ? <div className="git-clone-note">{failure} {t("To clone by URL, use the URL tab.")}</div>
          : value === undefined ? <div className="git-clone-note"><Spinner />{t("Loading repositories from GitHub…")}</div>
          : rows.length === 0 ? <div className="git-clone-note">{needle === ""
            ? (value.login !== undefined ? t("{login} has no repositories to show.", { login: value.login }) : t("This account has no repositories to show."))
            : t("No repositories match \"{filter}\".", { filter: props.filter.trim() })}</div>
          : (
            <VirtualList
              className="git-clone-scroll" items={rows} overscan={12}
              itemKey={(row) => (row.kind === "group" ? `group:${row.title}` : row.item.fullName)}
              estimateSize={(row) => (row.kind === "group" ? GROUP_HEIGHT : ROW_HEIGHT)}
              render={(row) => row.kind === "group" ? <Text as="div" type="supporting" color="secondary" className="git-clone-group">{row.title}</Text> : (
                <Item
                  as="div" role="option" aria-selected={props.picked?.fullName === row.item.fullName} isSelected={props.picked?.fullName === row.item.fullName}
                  density="compact" layout="inline" className="git-clone-row" {...({ title: row.item.description ?? row.item.fullName } as object)}
                  onClick={() => props.onPick(row.item)} onDoubleClick={() => props.onStart(row.item)}
                  startContent={<span className="git-picker-icon">{row.item.private ? <Lock size={16} /> : row.item.fork ? <GitFork size={16} /> : <BookMarked size={16} />}</span>}
                  label={row.item.name} description={row.item.description}
                  {...(row.item.archived || row.item.listed !== undefined ? {
                    endContent: (
                      <span className="git-file-end">
                        {row.item.archived && <Badge variant="neutral" label={t("Archived")} />}
                        {row.item.listed !== undefined && <Badge variant="neutral" label={t("Already added")} />}
                      </span>
                    ),
                  } : {})}
                />
              )}
            />
          )}
      </div>
    </div>
  );
}
