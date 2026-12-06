import { existsSync } from "node:fs";
import { readFile, stat } from "node:fs/promises";
import { extname, join } from "node:path";
import type { GitDiffArgs, GitDiffSource, GitDiffValue, GitImage, GitSubmoduleDiff } from "../../../shared/protocol/git.ts";
import { diffLines, isSubmoduleDiff, parseDiff, submoduleCommits, type ParsedDiff } from "./diff.ts";
import { GitError, type GitAt } from "./git-runner.ts";
import { parentTree } from "./history.ts";
import { requireCommit } from "./log.ts";
import { bytesLabel, diffWarnings, emptyDiffMessage, sizeChange } from "./presentation.ts";
import { includesLine, type FileSelection } from "./selection.ts";
import type { StashEntry } from "./snapshot.ts";
import { isNewFile, type StatusEntry, type SubmoduleState } from "./status.ts";
import { t } from "../../../shared/i18n.ts";

const DIFF_ARGS = ["diff", "--no-ext-diff", "--no-textconv", "--no-color", "--no-relative", "--src-prefix=a/", "--dst-prefix=b/"];

const IMAGE_TYPES: Readonly<Record<string, string>> = {
  ".png": "image/png", ".jpg": "image/jpeg", ".jpeg": "image/jpeg", ".gif": "image/gif", ".ico": "image/x-icon",
  ".webp": "image/webp", ".bmp": "image/bmp", ".avif": "image/avif",
};
const IMAGE_BYTES = 10 * 1024 * 1024;
const LARGE_DIFF_CHARS = 4_375_000;
const MAX_DIFF_CHARS = 70_000_000;

interface DiffSides {
  before?: string;
  after?: { blob: string } | { file: string };
}

interface RenderOptions {
  force: boolean;
  hide: boolean;
  conflicted: boolean;
  created: boolean;
  renamed: boolean;
  included?: (id: number) => boolean;
}

export async function workingDiff(
  git: GitAt, entry: StatusEntry, options: { hide: boolean; oid: string | undefined; base?: "head" | "index" },
): Promise<ParsedDiff> {
  const base = options.base ?? "head";
  const args = [...DIFF_ARGS, ...(options.hide ? ["-w"] : [])];
  const run = { action: t("Couldn't read the diff") };
  if (isNewFile(entry.status) && !entry.submodule) {
    const output = await git.decoded([...args, "--no-index", "--", "/dev/null", entry.path], { ...run, okCodes: [0, 1] });
    return parseDiff(output.text, { lossy: output.lossy, stderr: output.stderr });
  }
  const head = options.oid === undefined || base === "index" ? (entry.submodule ? ["--cached"] : []) : ["HEAD"];
  const paths = entry.status === "renamed" && entry.oldPath !== undefined && base === "head"
    ? ["-M", ...head, "--", entry.oldPath, entry.path] : [...head, "--", entry.path];
  const output = await git.decoded([...args, ...paths], run);
  return parseDiff(output.text, { lossy: output.lossy, stderr: output.stderr });
}

export async function workingFileDiff(
  git: GitAt, entry: StatusEntry, options: { hide: boolean; force: boolean; oid: string | undefined; selection?: FileSelection },
): Promise<GitDiffValue> {
  const { hide, force, oid, selection } = options;
  const diff = await workingDiff(git, entry, { hide, oid });
  if (entry.submodule || isSubmoduleDiff(diff)) {
    return submoduleDiff(git, entry.path, diff, { readOnly: false, ...(entry.submoduleState !== undefined ? { state: entry.submoduleState } : {}) });
  }
  const created = isNewFile(entry.status);
  const conflicted = entry.status === "conflicted";
  const special = await binaryDiff(git, entry.path, diff, {
    ...(created || oid === undefined ? {} : { before: `HEAD:${entry.oldPath ?? entry.path}` }),
    ...(entry.status === "deleted" ? {} : { after: { file: join(git.root, entry.path) } }),
  });
  if (special !== undefined) return special;
  return render(entry.path, diff, {
    force, hide, conflicted, created: created || diff.header.created, renamed: entry.status === "renamed" || diff.header.renamed,
    ...(selection !== undefined && !conflicted ? { included: (id: number) => includesLine(selection, diff.version, id) } : {}),
  });
}

export async function storedFileDiff(
  git: GitAt, args: GitDiffArgs, source: Exclude<GitDiffSource, { kind: "working" }>, stash: StashEntry | undefined,
): Promise<GitDiffValue> {
  const hide = args.hideWhitespace === true;
  const paths = ["--", args.path, ...(args.oldPath !== undefined ? [args.oldPath] : [])];
  let sides: (diff: ParsedDiff) => DiffSides;
  let output: { text: string; lossy: boolean };
  if (source.kind === "commit") {
    output = await git.decoded([
      "log", source.sha, "-m", "-1", "--first-parent", "-M", "--patch", "--format=", "--no-ext-diff", "--no-textconv", "--no-color",
      "--src-prefix=a/", "--dst-prefix=b/", ...(hide ? ["-w"] : []), ...paths,
    ], { action: t("Couldn't read the diff") });
    sides = (diff) => ({
      ...(diff.header.created ? {} : { before: `${source.sha}^:${args.oldPath ?? args.path}` }),
      ...(diff.header.deleted ? {} : { after: { blob: `${source.sha}:${args.path}` } }),
    });
  } else if (source.kind === "range") {
    const oldest = await requireCommit(git, source.from);
    const before = await parentTree(git, oldest);
    output = await git.decoded([...DIFF_ARGS, "-M", ...(hide ? ["-w"] : []), before, source.to, ...paths], { action: t("Couldn't read the diff") });
    sides = (diff) => ({
      ...(diff.header.created ? {} : { before: `${before}:${args.oldPath ?? args.path}` }),
      ...(diff.header.deleted ? {} : { after: { blob: `${source.to}:${args.path}` } }),
    });
  } else {
    if (stash === undefined) throw new GitError(t("There are no stashed changes."));
    output = await git.decoded([...DIFF_ARGS, ...(hide ? ["-w"] : []), `${stash.sha}^1`, stash.sha, "--", args.path], { action: t("Couldn't read the diff") });
    sides = (diff) => ({
      ...(diff.header.created ? {} : { before: `${stash.sha}^1:${args.path}` }),
      ...(diff.header.deleted ? {} : { after: { blob: `${stash.sha}:${args.path}` } }),
    });
  }
  const diff = parseDiff(output.text, { lossy: output.lossy });
  if (isSubmoduleDiff(diff)) return submoduleDiff(git, args.path, diff, { readOnly: true });
  const special = await binaryDiff(git, args.path, diff, sides(diff));
  if (special !== undefined) return special;
  return render(args.path, diff, {
    force: args.force === true, hide, conflicted: false, created: diff.header.created, renamed: diff.header.renamed || args.oldPath !== undefined,
  });
}

async function binaryDiff(git: GitAt, path: string, diff: ParsedDiff, sides: DiffSides): Promise<GitDiffValue | undefined> {
  if (!diff.binary) return undefined;
  const before = sides.before === undefined ? undefined : await git.blobSize(sides.before);
  const after = sides.after === undefined ? undefined
    : "file" in sides.after ? (await stat(sides.after.file).catch(() => undefined))?.size
    : await git.blobSize(sides.after.blob);
  const mediaType = IMAGE_TYPES[extname(path).toLowerCase()];
  const fits = (size: number | undefined) => size === undefined || size <= IMAGE_BYTES;
  if (mediaType !== undefined && (before !== undefined || after !== undefined) && fits(before) && fits(after)) {
    const image = async (bytes: Uint8Array | undefined): Promise<GitImage | undefined> =>
      bytes === undefined ? undefined : { src: `data:${mediaType};base64,${Buffer.from(bytes).toString("base64")}`, sizeLabel: bytesLabel(bytes.length) };
    const previous = await image(sides.before === undefined ? undefined : await git.blob(sides.before));
    const current = await image(sides.after === undefined ? undefined
      : "file" in sides.after ? await readFile(sides.after.file).catch(() => undefined) : await git.blob(sides.after.blob));
    if (previous !== undefined || current !== undefined) {
      return {
        path, kind: "image", version: diff.version, lines: [], selectable: false,
        image: {
          ...(previous !== undefined ? { before: previous } : {}), ...(current !== undefined ? { after: current } : {}),
          ...(before !== undefined && after !== undefined ? sizeChange(before, after) : {}),
        },
      };
    }
  }
  const large = mediaType !== undefined && !(fits(before) && fits(after));
  return {
    path, kind: "binary", version: diff.version, lines: [], selectable: false,
    message: large ? t("This image is too large to preview (over {IMAGE_BYTES}).", { IMAGE_BYTES: bytesLabel(IMAGE_BYTES) }) : t("This binary file has changed."),
    binary: {
      ...(before !== undefined ? { beforeLabel: bytesLabel(before) } : {}), ...(after !== undefined ? { afterLabel: bytesLabel(after) } : {}),
      openable: sides.after !== undefined && "file" in sides.after && after !== undefined,
    },
  };
}

async function submoduleDiff(git: GitAt, path: string, diff: ParsedDiff, options: { readOnly: boolean; state?: SubmoduleState }): Promise<GitDiffValue> {
  const { before, after, dirty } = submoduleCommits(diff);
  const url = (await git.optional(["config", "--get", `submodule.${path}.url`]))?.trim()
    || (await git.optional(["config", "-f", ".gitmodules", "--get", `submodule.${path}.url`]))?.trim();
  const short = (sha: string) => sha.slice(0, 7);
  const commit = options.readOnly ? "" : t(" This change can be committed to the parent repository.");
  const lines: GitSubmoduleDiff["lines"] = [];
  if (url !== undefined && url !== "") {
    const name = repositoryName(url);
    lines.push({ tone: "info", text: t("This is a submodule based on the {name} repository.", { name }) });
  }
  if (before !== undefined && after !== undefined && before !== after) {
    lines.push({
      tone: "modified",
      text: t("This submodule changed its commit from {before} to {after}.{commit}", { before: short(before), after: short(after), commit }),
      shas: [before, after],
    });
  } else if (before === undefined && after !== undefined) {
    lines.push({ tone: "added", text: t("This submodule was added pointing at commit {after}.{commit}", { after: short(after), commit }), shas: [after] });
  } else if (before !== undefined && after === undefined) {
    lines.push({ tone: "removed", text: t("This submodule was removed while it pointed at commit {before}.{commit}", { before: short(before), commit }), shas: [before] });
  }
  const modified = options.state?.modified === true || (options.state === undefined && dirty);
  const untracked = options.state?.untracked === true;
  if (modified || untracked) {
    const whatEn = modified && untracked ? "modified and untracked files" : untracked ? "untracked files" : "modified files";
    const what = modified && untracked ? "고친 파일과 추적하지 않는 파일" : untracked ? "추적하지 않는 파일" : "고친 파일";
    lines.push({
      tone: "changes",
      text: t("This submodule has {whatEn}. Those changes must be committed inside the submodule before they can be part of the parent repository.", { whatEn, what }),
    });
  }
  const absolute = join(git.root, path);
  return {
    path, kind: "submodule", version: diff.version, lines: [], selectable: false,
    submodule: { lines, ...(url !== undefined && url !== "" ? { url } : {}), ...(existsSync(join(absolute, ".git")) ? { openPath: absolute } : {}) },
  };
}

function render(path: string, diff: ParsedDiff, options: RenderOptions): GitDiffValue {
  const base = { path, version: diff.version, lines: [], selectable: false };
  if (diff.size > MAX_DIFF_CHARS) return { ...base, kind: "notice", message: t("The diff is too large to be displayed.") };
  if (diff.binary) return { ...base, kind: "binary", message: t("This binary file has changed."), binary: { openable: false } };
  const { oldMode, newMode } = diff.header;
  if (diff.hunks.length === 0) {
    return {
      ...base, kind: "notice",
      message: emptyDiffMessage({ created: options.created, renamed: options.renamed, hideWhitespace: options.hide, conflicted: options.conflicted, lossy: diff.lossy, ...(oldMode !== undefined ? { oldMode } : {}), ...(newMode !== undefined ? { newMode } : {}) }),
    };
  }
  const warnings = diffWarnings({
    hiddenBidi: diff.hiddenBidi, lossy: diff.lossy,
    ...(diff.lineEndings !== undefined ? { lineEndings: diff.lineEndings } : {}),
    ...(oldMode !== undefined && newMode !== undefined ? { oldMode, newMode } : {}),
  });
  const extra = { ...(warnings.length > 0 ? { warnings } : {}), ...(diff.truncated ? { truncated: true } : {}) };
  if (!options.force && (diff.size >= LARGE_DIFF_CHARS || diff.tooLong)) {
    return { ...base, kind: "large", message: t("This diff is too large to show by default. Showing it anyway may slow things down."), ...extra };
  }
  const included = options.included !== undefined && !diff.truncated && !diff.lossy ? options.included : undefined;
  return { ...base, kind: "text", lines: diffLines(diff, included), selectable: included !== undefined, ...extra };
}

function repositoryName(url: string): string {
  const match = /[:/]([^/:]+)\/([^/]+?)(?:\.git)?\/?$/.exec(url);
  return match === null ? url : `${match[1]}/${match[2]}`;
}
