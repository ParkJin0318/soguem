import { z } from "zod";
import { parseFrontmatter, splitFrontmatter } from "../../../shared/frontmatter.ts";
import { wikiDocumentFormat, wikiFileKind, type WikiFileKind } from "../../../shared/wiki/file-kind.ts";
import { WikiScope } from "../../../shared/wiki/graph.ts";
import { htmlMetadata } from "../../core/data/wiki/html-page.ts";
import type { WikiFolderNode } from "../../core/data/wiki/models.ts";
import type { WikiIndex } from "../../core/data/wiki/wiki-index.ts";
import type { BaseServices } from "../../core/host/services.ts";
import type { AppHost } from "../../core/host/host.ts";
import { readWikiFile, wikiImageSource } from "./wiki-files.ts";
import { htmlForView } from "./wiki-html.ts";
import { linkPreview } from "./wiki-preview.ts";
import { VaultIndexWatcher } from "./vault-index-watcher.ts";
import { wikiKnowledgeSource } from "./knowledge-source.ts";
import { VaultWikis } from "./vault-rules.ts";
import { markParts, queryTerms } from "../../core/data/retrieval/marks.ts";
import { classifyLink, linkTarget, outgoingLinks, rewriteForView, wikilinkResolver } from "./wiki-render.ts";
import type {
  WikiGraphValue, WikiImageValue, WikiLinkPreview, WikiLinkResolution, WikiPageValue, WikiSearchHitValue, WikiStateValue, WikiTreeNode,
} from "../../../shared/protocol/wiki.ts";
import type { KnowledgeSeam, WikiSeam } from "../../core/host/seams.ts";
import { characters, deletingPathExtension, errorMessage, lastPathComponent, trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

const SEARCH_LIMIT = 40;

export const WIKI_TOPIC = "wiki";

export const WIKI_PAGE_MAX_CHARACTERS = 1_000_000;

function oversizeMessage(length: number): string {
  const millions = (length / 1_000_000).toFixed(1);
  return t("This page is too large to open (about {millions} million characters). The file may be damaged. Open it in an editor to check.", { millions });
}

export interface WikiOptions {
  initialRefreshDelayMs?: number;
  indexWatcher?: VaultIndexWatcher;
}

const DEFAULT_INITIAL_REFRESH_DELAY_MS = 150;

export function install(host: AppHost, options: WikiOptions = {}): WikiSeam {
  return new WikiModule(host, options);
}

class WikiModule implements WikiSeam {
  readonly name = "wiki";

  private services: BaseServices | undefined;
  private wikiTree: WikiTreeNode | null = null;
  private wikiTreeSource: WikiIndex | undefined;
  private wikiRefreshing = false;
  private wikiRevision = 0;
  private wikiRefresh: { index: WikiIndex; task: Promise<void> } | undefined;

  private bootstrappedOnce = false;
  private initialRefreshPending = false;
  private initialTimer: ReturnType<typeof setTimeout> | undefined;
  private closed = false;
  private readonly indexWatcher: VaultIndexWatcher;
  private readonly vaults = new VaultWikis();

  constructor(private readonly host: AppHost, private readonly options: WikiOptions) {
    this.indexWatcher = options.indexWatcher ?? new VaultIndexWatcher({ onQuiet: () => { this.knowledge()?.changed("wiki"); } });
    this.knowledge()?.register(wikiKnowledgeSource(() => this.services?.wiki, this.vaults));
    const none = z.unknown();
    host.intent("wiki.refresh", none, () => this.refreshWiki());
    host.intent("wiki.page", z.object({ id: z.string() }), ({ id }) => this.wikiPage(id));
    host.intent(
      "wiki.image", z.object({ from: z.string(), href: z.string() }),
      ({ from, href }) => this.wikiImage(from, href),
    );
    host.intent(
      "wiki.search",
      z.object({ query: z.string(), limit: z.number().int().positive().optional(), rerank: z.boolean().optional() }),
      ({ query, limit, rerank }) => this.wikiSearch(query, limit, rerank ?? false),
    );
    host.intent(
      "wiki.graph",
      z.object({
        scope: z.enum(["wiki", "vault"]).optional(), includeUnresolved: z.boolean().optional(),
        includeOrphans: z.boolean().optional(), search: z.string().optional(),
      }),
      (args) => this.wikiGraph(args.scope ?? "wiki", args.includeUnresolved ?? true, args.includeOrphans ?? true, args.search ?? ""),
    );
    host.intent(
      "wiki.resolveLink", z.object({ from: z.string(), href: z.string() }),
      ({ from, href }) => this.resolveLink(from, href),
    );
    host.intent(
      "wiki.preview", z.object({ from: z.string(), href: z.string() }),
      ({ from, href }): WikiLinkPreview => linkPreview(this.requireWiki(), from, href),
    );
  }

  private knowledge(): KnowledgeSeam | undefined {
    return this.host.module<KnowledgeSeam>("knowledge");
  }

  assembled(services: BaseServices): void {
    this.services = services;
    this.knowledge()?.changed("wiki");
    if (services.wiki === undefined) {
      this.wikiTree = null;
      this.wikiTreeSource = undefined;
      this.indexWatcher.stop();
    } else {
      this.indexWatcher.start(services.wiki.vaultRoot);
    }
    this.publish();
    if (!this.bootstrappedOnce) return;
    void this.refreshWiki();
  }

  bootstrapped(): void {
    this.bootstrappedOnce = true;
    this.initialRefreshPending = true;
  }

  reload(): void {
    this.publish();
    if (!this.initialRefreshPending || this.closed) return;
    this.initialRefreshPending = false;
    this.initialTimer = setTimeout(() => {
      this.initialTimer = undefined;
      void this.refreshWiki();
    }, this.options.initialRefreshDelayMs ?? DEFAULT_INITIAL_REFRESH_DELAY_MS);
  }

  shutdown(): void {
    this.closed = true;
    if (this.initialTimer !== undefined) clearTimeout(this.initialTimer);
    this.initialTimer = undefined;
    this.indexWatcher.stop();
  }

  private publish(): void {
    const wiki: WikiStateValue = {
      available: this.services?.wiki !== undefined,
      refreshing: this.wikiRefreshing,
      tree: this.wikiTree,
      revision: this.wikiRevision,
    };
    this.host.publish(WIKI_TOPIC, wiki);
  }

  async refreshWiki(): Promise<void> {
    const wiki = this.services?.wiki;
    if (wiki === undefined) {
      this.wikiTree = null;
      this.wikiTreeSource = undefined;
      this.publish();
      return;
    }
    const running = this.wikiRefresh;
    if (running !== undefined && running.index === wiki) {
      await running.task;
      return;
    }
    this.wikiRefreshing = true;
    this.publish();
    const task = (async () => {
      await new Promise<void>((resolve) => { setTimeout(resolve, 0); });
      let tree: WikiFolderNode;
      let changed: boolean;
      try {
        changed = !(await wiki.refreshYielding()).isEmpty;
        tree = wiki.tree();
      } catch (error) {
        console.error(`[wiki] 위키 인덱스 갱신 실패: ${errorMessage(error)}`);
        return;
      }
      if (this.services?.wiki !== wiki) return;
      if (changed || this.wikiTreeSource !== wiki) this.wikiRevision += 1;
      this.wikiTree = treeValue(tree);
      this.wikiTreeSource = wiki;
    })();
    this.wikiRefresh = { index: wiki, task };
    await task;
    if (this.wikiRefresh?.index !== wiki) return;
    this.wikiRefresh = undefined;
    this.wikiRefreshing = false;
    this.publish();
  }

  private requireWiki(): WikiIndex {
    const wiki = this.services?.wiki;
    if (wiki === undefined) throw new Error(t("Couldn't find the vault."));
    return wiki;
  }

  private wikiPage(id: string): WikiPageValue {
    const wiki = this.requireWiki();
    const kind = wikiFileKind(id);
    if (kind !== undefined) return this.wikiFilePage(wiki, id, kind);
    const summary = wiki.page(id);
    const pageID = summary?.id ?? id;
    const filePath = wiki.filePath(pageID);
    let text: string | undefined;
    try {
      text = wiki.content(pageID);
    } catch {
      text = undefined;
    }
    const unreadableReason = text !== undefined && text.length > WIKI_PAGE_MAX_CHARACTERS ? oversizeMessage(text.length) : undefined;
    if (unreadableReason !== undefined) text = undefined;
    const links = text === undefined ? { outgoing: [], broken: [] } : outgoingLinks(wiki, pageID, text);
    const body = text === undefined ? { metadata: [] } : wikiDocumentFormat(pageID) === "html"
      ? { metadata: htmlMetadata(text), ...htmlForView(wiki, pageID, text) }
      : markdownBody(wiki, pageID, text);
    return {
      id: pageID,
      title: summary?.title ?? deletingPathExtension(lastPathComponent(pageID)),
      ...(summary === undefined ? {} : { modifiedAt: new Date(summary.modifiedAt * 1000).toISOString() }),
      ...(filePath === null ? {} : { filePath }),
      ...body,
      ...(unreadableReason === undefined ? {} : { unreadableReason }),
      backlinks: wiki.backlinks(pageID).map((page) => ({ id: page.id, title: page.title })),
      ...links,
    };
  }

  private wikiFilePage(wiki: WikiIndex, id: string, kind: WikiFileKind): WikiPageValue {
    const fileID = wiki.file(id)?.id ?? id;
    const read = readWikiFile(wiki, fileID, kind);
    return {
      id: fileID,
      title: lastPathComponent(fileID),
      ...(read.modifiedAt === undefined ? {} : { modifiedAt: new Date(read.modifiedAt * 1000).toISOString() }),
      ...(read.filePath === undefined ? {} : { filePath: read.filePath }),
      ...(read.image === undefined ? {} : { image: read.image }),
      ...(read.text === undefined ? {} : { text: read.text }),
      ...(read.unreadableReason === undefined ? {} : { unreadableReason: read.unreadableReason }),
      metadata: [],
      backlinks: [],
      outgoing: [],
      broken: [],
    };
  }

  private wikiImage(from: string, href: string): WikiImageValue {
    const wiki = this.requireWiki();
    const target = linkTarget(from, href);
    if (target === null) throw new Error(t("This image isn't inside the vault."));
    return { src: wikiImageSource(wiki, target.path) };
  }

  private async wikiSearch(query: string, limit: number | undefined, rerank: boolean): Promise<WikiSearchHitValue[]> {
    const wiki = this.services?.wiki;
    if (wiki === undefined) return [];
    const trimmed = trimWhitespacesAndNewlines(query);
    if (characters(trimmed).length < 2) return [];
    const terms = queryTerms(trimmed);
    const knowledge = this.knowledge();
    if (knowledge !== undefined && knowledge.documents("wiki") > 0) {
      try {
        const found = await knowledge.search({ query: trimmed, sources: ["wiki"], k: limit ?? SEARCH_LIMIT, rerank });
        return found.hits.map((hit) => ({ id: hit.id.slice("wiki:".length), title: hit.title, snippet: markParts(hit.snippet, terms) }));
      } catch (error) {
        console.error(`[wiki] 지식 검색 실패, 전문 검색으로: ${errorMessage(error)}`);
      }
    }
    return wiki.search(trimmed, limit).map((hit) => ({ id: hit.id, title: hit.title, snippet: markParts(hit.snippet, terms) }));
  }

  private async wikiGraph(scope: "wiki" | "vault", includeUnresolved: boolean, includeOrphans: boolean, search: string): Promise<WikiGraphValue> {
    const wiki = this.requireWiki();
    await this.refreshWiki();
    const query = trimWhitespacesAndNewlines(search);
    const searching = characters(query).length >= 2;
    const wikiFolders = [WikiScope.root, ...this.vaults.subWikiFolders(wiki.vaultRoot)];
    const inWiki = (id: string): boolean => wikiFolders.some((folder) => id.startsWith(`${folder}/`));
    let only: Set<string> | undefined;
    if (searching) {
      only = new Set((await this.wikiSearch(query, SEARCH_LIMIT, false)).map((hit) => hit.id));
      if (scope === "vault") {
        for (const hit of wiki.search(query, Math.max(1, wiki.pageCount()))) if (!inWiki(hit.id)) only.add(hit.id);
      }
    }
    const snapshot = wiki.graph(scope === "wiki" ? wikiFolders : undefined, includeUnresolved, { only, includeOrphans });
    const pages = snapshot.nodes.filter((node) => node.kind === "page").length;
    const filtered = searching || !includeOrphans;
    return {
      nodes: snapshot.nodes,
      edges: snapshot.edges,
      statsLabel: t("{pages, plural, one {# page} other {# pages}} · {nodesCount} unresolved · {edgesCount, plural, one {# link} other {# links}}", { pages, nodesCount: snapshot.nodes.length - pages, edgesCount: snapshot.edges.length }),
      emptyTitle: filtered ? t("No pages match.") : t("No pages to show."),
      emptyMessage: filtered
        ? t("Clear the filters in the graph settings.")
        : scope === "wiki"
          ? t("Add pages (Markdown or HTML) under {root}/ in the vault.", { root: WikiScope.root })
          : t("Add pages (Markdown or HTML) to the vault."),
    };
  }

  private resolveLink(from: string, href: string): Promise<WikiLinkResolution> {
    return classifyLink(this.requireWiki(), from, href, () => this.refreshWiki());
  }
}

function markdownBody(wiki: WikiIndex, pageID: string, text: string): Pick<WikiPageValue, "metadata" | "markdown"> {
  const split = splitFrontmatter(text);
  const metadata = split.frontmatterText === null ? [] : parseFrontmatter(split.frontmatterText).fields.map((field) => ({
    key: field.key,
    values: field.value.kind === "list" ? field.value.items : field.value.value === "" ? [] : [field.value.value],
  }));
  return { metadata, markdown: rewriteForView(split.body, pageID, wikilinkResolver(wiki, pageID)) };
}

function treeValue(node: WikiFolderNode): WikiTreeNode {
  return {
    name: node.name,
    relPath: node.relPath,
    folders: node.folders.map(treeValue),
    pages: node.pages.map((page) => ({ id: page.id, title: page.title })),
    files: node.files.map((file) => ({ id: file.id, title: file.name, kind: file.kind })),
  };
}
