import { DetailBar, DetailColumn, ListColumn, ListDetail } from "../../core/designsystem/list-detail.tsx";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { Bot, File, FolderOpen, Package, Search, Sparkles, UserRound, RefreshCw } from "lucide-react";
import {
  Badge, BreadcrumbItem, Breadcrumbs, ClickableCard, EmptyState, Grid, Heading, Item, List, ListItem, MetadataList, MetadataListItem, Section, Table,
  Text, TextInput, type TableColumn, type TablePlugin,
} from "../../core/designsystem/ui/index.ts";
import type { PluginDocumentSummaryValue, PluginDocumentValue, PluginPackValue, PluginsStateValue } from "../../../shared/protocol/plugins.ts";
import { Appear, Button, Chip, IconButton, InlineError, Markdown, PageHeader, Spinner } from "../../core/designsystem/index.ts";
import { useCore, useQuery, useTopic } from "../../core/data/hooks.ts";
import { CollapsibleCard, ReadingHeader, dayTime } from "../../core/designsystem/reading.tsx";
import { pluginsFixtureRequested } from "./fixture-route.ts";
import { t } from "../../../shared/i18n.ts";
import "./plugins.css";

type Selection = { kind: "pack"; id: string } | { kind: "document"; id: string };

interface Entry {
  document: PluginDocumentSummaryValue;
  pack: PluginPackValue;
}

export function PluginsView(_props: { active: boolean }) {
  const client = useCore();
  const state = useTopic<PluginsStateValue>("plugins");
  const [selection, setSelection] = useState<Selection | undefined>();
  const [reading, setReading] = useState(false);
  const [searchText, setSearchText] = useState("");

  useEffect(() => {
    if (pluginsFixtureRequested()) void import("./dev-fixture.ts").then((fixture) => fixture.install(client));
  }, [client]);
  const refresh = () => void client.intent("plugins.refresh", {}, { key: "plugins.refresh" }).catch(() => {});
  useEffect(() => {
    void client.intent("plugins.refresh", {}).catch(() => {});
  }, [client]);

  const catalog = state?.catalog ?? null;
  const users = state?.users;
  const packs = useMemo(() => [...(catalog ?? []), ...(users ?? [])], [catalog, users]);
  const entries = useMemo(() => {
    const byID = new Map<string, Entry>();
    for (const pack of packs) {
      for (const document of [...pack.agents, ...pack.skills]) byID.set(document.id, { document, pack });
    }
    return byID;
  }, [packs]);
  const nothing = catalog !== null && catalog.length === 0 && (users ?? []).length === 0;

  const query = searchText.trim();
  const searching = [...query].length >= 2;
  const hits = useQuery<string[]>("plugins.search", searching ? { query } : null, [catalog, users]);

  const select = (kind: Selection["kind"], id: string) => {
    setSelection({ kind, id });
    setReading(true);
  };

  const selectedPack = selection?.kind === "pack" ? packs.find((pack) => pack.id === selection.id) : undefined;
  const selectedEntry = selection?.kind === "document" ? entries.get(selection.id) : undefined;
  const shown = reading && (selectedPack !== undefined || selectedEntry !== undefined);

  const trail = selectedPack !== undefined ? (
    <Breadcrumbs label={t("Location")} className="plugin-crumbs">
      <BreadcrumbItem isCurrent>{selectedPack.title}</BreadcrumbItem>
    </Breadcrumbs>
  ) : selectedEntry !== undefined ? (
    <Breadcrumbs label={t("Location")} className="plugin-crumbs">
      <BreadcrumbItem onClick={() => select("pack", selectedEntry.pack.id)}>{selectedEntry.pack.title}</BreadcrumbItem>
      <BreadcrumbItem isCurrent>{selectedEntry.document.name}</BreadcrumbItem>
    </Breadcrumbs>
  ) : undefined;

  return (
    <div className="plugins">
      <ListDetail open={shown} onBack={() => setReading(false)} backLabel={t("Plugins")}>
        <ListColumn label={t("Packs and documents")}>
          <PageHeader
            title={t("Plugins")} divider={false}
            subtitle={t("Agent and skill documents loaded into sessions. Skill packs bundled with the app and this Mac's global collections.")}
          >
            <IconButton label={t("Reload the list.")} pending={state?.refreshing === true} onClick={refresh}><RefreshCw size={16} /></IconButton>
          </PageHeader>
          <div className="plugin-search">
            <TextInput
              label={t("Find documents")} isLabelHidden placeholder={t("Find documents (2+ characters)")} width="100%" startIcon={<Search size={16} />} hasClear
              value={searchText} onChange={setSearchText}
            />
          </div>
          <div className="plugin-list">
            {searching && (
              hits.data === undefined ? <div className="plugin-note"><Spinner /></div> : hits.data.length === 0 ? (
                <Text as="div" type="supporting" color="secondary" className="plugin-note">{t("No matching documents.")}</Text>
              ) : (
                <div role="listbox" aria-label={t("Found documents")} className="plugin-hits ui-swap">
                  {hits.data.map((id) => entries.get(id)).filter((hit) => hit !== undefined).map(({ document: hit, pack }) => {
                    const current = selection?.kind === "document" && selection.id === hit.id;
                    return (
                      <Item
                        key={hit.id} as="div" role="option" tabIndex={0} aria-selected={current} isSelected={current}
                        density="compact" align="first-line" className="plugin-hit" onClick={() => select("document", hit.id)}
                        onKeyDown={(event) => {
                          if (event.key !== "Enter" && event.key !== " ") return;
                          event.preventDefault();
                          select("document", hit.id);
                        }}
                        startContent={<KindIcon kind={hit.kind} />} label={<Text type="label" maxLines={1}>{hit.name}</Text>}
                        description={(
                          <span className="plugin-hit-text">
                            {hit.summary && <Text type="supporting" color="secondary" maxLines={2}>{hit.summary}</Text>}
                            <Text type="supporting" color="secondary" maxLines={1}>{hit.id}</Text>
                          </span>
                        )}
                        endContent={<Text type="supporting" color="secondary" maxLines={1} className="plugin-hit-pack" title={pack.title}>{pack.title}</Text>}
                      />
                    );
                  })}
                </div>
              )
            )}
            <div hidden={searching}>
              {catalog === null ? (
                <div className="plugin-note"><Spinner size={18} /></div>
              ) : nothing ? (
                <EmptyState className="plugin-empty" title={t("Can't find the packs folder")} description={t("Check the soguem repo path in Settings.")} />
              ) : (
                <Overview catalog={catalog} users={users ?? []} onOpenPack={(id) => select("pack", id)} />
              )}
            </div>
          </div>
        </ListColumn>
        <DetailColumn bar={<DetailBar>{trail}</DetailBar>}>
          {selectedPack ? (
            <Appear className="plugin-pane" key={`pack:${selectedPack.id}`}><PackDetail pack={selectedPack} onOpenDocument={(id) => select("document", id)} /></Appear>
          ) : selectedEntry ? (
            <Appear className="plugin-pane" key={selectedEntry.document.id}><DocumentDetail document={selectedEntry.document} pack={selectedEntry.pack} onOpenPack={(id) => select("pack", id)} /></Appear>
          ) : null}
        </DetailColumn>
      </ListDetail>
    </div>
  );
}

function KindIcon(props: { kind: "agent" | "skill" }) {
  return props.kind === "agent" ? <Bot size={16} /> : <Sparkles size={16} />;
}

function ScopeIcon(props: { scope: PluginPackValue["scope"]; size?: number }) {
  return props.scope === "user" ? <UserRound size={props.size ?? 16} /> : <Package size={props.size ?? 16} />;
}

function Group(props: { title: string; trailing?: ReactNode; children: ReactNode }) {
  return (
    <Section variant="transparent" padding={0} aria-label={props.title}>
      <div className="plugin-group">
        <div className="plugin-group-head">
          <Heading level={3}>{props.title}</Heading>
          {props.trailing !== undefined && <Text type="supporting" color="secondary" hasTabularNumbers>{props.trailing}</Text>}
        </div>
        {props.children}
      </div>
    </Section>
  );
}

function Overview(props: { catalog: PluginPackValue[]; users: PluginPackValue[]; onOpenPack: (id: string) => void }) {
  const card = (pack: PluginPackValue) => (
    <ClickableCard key={pack.id} label={t("Open {title} info", { title: pack.title })} padding={4} onClick={() => props.onOpenPack(pack.id)} className="plugin-card">
      <div className="plugin-card-body">
        <div className="plugin-card-head">
          <span className="plugin-card-icon"><ScopeIcon scope={pack.scope} size={14} /></span>
          <Heading level={4} maxLines={1}>{pack.title}</Heading>
          {pack.version && <Badge variant="neutral" label={`v${pack.version}`} />}
        </div>
        <Text type="supporting" color="secondary" maxLines={2} className="plugin-card-text">{pack.description ?? pack.root}</Text>
        <Text type="supporting" color="secondary" hasTabularNumbers>{pack.countsLabel}</Text>
      </div>
    </ClickableCard>
  );
  return (
    <div className="plugin-overview">
      {props.catalog.length > 0 && (
        <Group title={t("Packs")} trailing="server/packs/">
          <Grid columns={{ minWidth: 240, max: 3 }} gap={3}>{props.catalog.map(card)}</Grid>
        </Group>
      )}
      {props.users.map((user) => (
        <Group key={user.id} title={user.title} trailing={user.id}>
          <Grid columns={{ minWidth: 240, max: 3 }} gap={3}>{card(user)}</Grid>
        </Group>
      ))}
    </div>
  );
}

type DocumentRecord = PluginDocumentSummaryValue & Record<string, unknown>;

const DOCUMENT_COLUMNS: TableColumn<DocumentRecord>[] = [
  {
    key: "name", header: t("Name"), width: { type: "proportional", value: 2, minWidth: 180 },
    renderCell: (row) => (
      <span className="plugin-doc-name"><KindIcon kind={row.kind} /><Text type="label" maxLines={1}>{row.name}</Text></span>
    ),
  },
  { key: "kindLabel", header: t("Kind"), width: { type: "pixel", value: 96 }, renderCell: (row) => <Text type="supporting" color="secondary">{row.kindLabel}</Text> },
  {
    key: "summary", header: t("Summary"), width: { type: "proportional", value: 4, minWidth: 200 },
    renderCell: (row) => <span title={row.summary}><Text type="supporting" color="secondary" maxLines={1}>{row.summary ?? ""}</Text></span>,
  },
  { key: "modifiedAt", header: t({ message: "Modified", context: "plugins" }), width: { type: "pixel", value: 120 }, renderCell: (row) => <Text type="supporting" color="secondary" hasTabularNumbers>{dayTime(row.modifiedAt)}</Text> },
];

function PackDetail(props: { pack: PluginPackValue; onOpenDocument: (id: string) => void }) {
  const { pack, onOpenDocument } = props;
  const shell = window.soguemShell;
  const documents = [...pack.agents, ...pack.skills] as DocumentRecord[];
  const open = useMemo((): TablePlugin<DocumentRecord> => ({
    transformBodyRow: (row, item) => ({
      ...row,
      htmlProps: {
        ...row.htmlProps,
        className: [row.htmlProps.className, "plugin-doc-row"].filter(Boolean).join(" "),
        tabIndex: 0,
        onClick: () => onOpenDocument(item.id),
        onKeyDown: (event) => {
          if (event.key !== "Enter" && event.key !== " ") return;
          event.preventDefault();
          onOpenDocument(item.id);
        },
      },
    }),
  }), [onOpenDocument]);
  return (
    <div className="plugin-scroll">
      <div className="plugin-page page-column">
        <div className="plugin-page-head">
          <div className="plugin-page-title">
            <span className="plugin-card-icon"><ScopeIcon scope={pack.scope} size={16} /></span>
            <Heading level={2} maxLines={1}>{pack.id}</Heading>
            {pack.version && <Badge variant="neutral" label={`v${pack.version}`} />}
          </div>
          {shell && <Button variant="ghost" size="sm" onClick={() => shell.revealPath(pack.root)}><FolderOpen size={14} />{t("Show in Finder")}</Button>}
        </div>
        {pack.description && <Text as="p" color="secondary" className="plugin-page-text selectable">{pack.description}</Text>}
        <MetadataList orientation="horizontal" className="plugin-page-meta">
          {pack.countsLabel !== "" && <MetadataListItem label={t("Documents")}>{pack.countsLabel}</MetadataListItem>}
          <MetadataListItem label={t("Path")}><span className="selectable plugin-value" title={pack.root}>{pack.root}</span></MetadataListItem>
        </MetadataList>
        <Group title={t("Documents")} trailing={documents.length}>
          {documents.length === 0 ? (
            <Text as="div" type="body" color="secondary">{t("No agent or skill documents.")}</Text>
          ) : (
            <Table<DocumentRecord>
              aria-label={t("Documents in {id}", { id: pack.id })} density="compact" dividers="rows" hasHover verticalAlign="middle"
              data={documents} columns={DOCUMENT_COLUMNS} idKey="id" plugins={{ open }}
            />
          )}
        </Group>
      </div>
    </div>
  );
}

function DocumentDetail(props: { document: PluginDocumentSummaryValue; pack: PluginPackValue; onOpenPack: (id: string) => void }) {
  const { document, pack } = props;
  const content = useQuery<PluginDocumentValue>("plugins.document", { id: document.id }, [document.modifiedAt]);
  const shell = window.soguemShell;
  return (
    <>
      <ReadingHeader
        title={
          <>
            <span className="truncate">{document.name}</span>
            <Badge variant="neutral" icon={<KindIcon kind={document.kind} />} label={document.kindLabel} />
          </>
        }
        meta={
          <>
            <button type="button" className="plugin-pack-link" onClick={() => props.onOpenPack(pack.id)} title={t("Open {title} info", { title: pack.title })}>
              <ScopeIcon scope={pack.scope} size={12} />{pack.title}
            </button>
            <span className="truncate">{document.id}</span>
            <span style={{ flex: "none" }}>{dayTime(document.modifiedAt)}</span>
          </>
        }
        actions={shell && <Button variant="ghost" size="sm" onClick={() => shell.revealPath(document.filePath)}><FolderOpen size={14} />{t("Show in Finder")}</Button>}
      />
      <div className="plugin-scroll">
        <div className="readable reading-body plugin-reading">
          {(document.summary || document.chips.length > 0 || document.lists.length > 0 || document.unknown.length > 0) && (
            <Section variant="transparent" padding={0} dividers={["bottom"]} paddingBlockEnd={4} aria-label={t("Document info")}>
              <div className="plugin-facts">
                {document.summary && <Text as="div" type="body" color="secondary" className="selectable">{document.summary}</Text>}
                {document.chips.length > 0 && <div className="plugin-flow">{document.chips.map((chip) => <Chip key={chip}>{chip}</Chip>)}</div>}
                {(document.lists.length > 0 || document.unknown.length > 0) && (
                  <MetadataList columns="single">
                    {document.lists.map((list) => (
                      <MetadataListItem key={list.label} label={list.label}>
                        <span className="plugin-flow">{list.items.map((item) => <Chip key={item}>{item}</Chip>)}</span>
                      </MetadataListItem>
                    ))}
                    {document.unknown.map((field) => (
                      <MetadataListItem key={field.key} label={field.key}><span className="selectable plugin-value">{field.text}</span></MetadataListItem>
                    ))}
                  </MetadataList>
                )}
              </div>
            </Section>
          )}
          {content.data
            ? <Markdown source={content.data.body} />
            : content.error
              ? <InlineError message={content.error} />
              : <Spinner />}
          {document.companions.length > 0 && (
            <CollapsibleCard title={t("Companion files")} count={document.companions.length}>
              <List density="compact" edge="outset">
                {document.companions.map((file) => (
                  <ListItem
                    key={file.relPath} label={file.relPath} startContent={<File size={16} />}
                    endContent={<Text type="supporting" color="secondary" hasTabularNumbers>{file.sizeLabel}</Text>}
                    {...(shell ? { onClick: () => shell.revealPath(file.filePath) } : {})}
                  />
                ))}
              </List>
            </CollapsibleCard>
          )}
        </div>
      </div>
    </>
  );
}
