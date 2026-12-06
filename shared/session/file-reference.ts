export interface FileReference {
  path: string;
  line?: number;
  lineEnd?: number;
}

const KNOWN_EXTENSIONS: ReadonlySet<string> = new Set([
  "ts", "tsx", "js", "jsx", "mjs", "cjs", "json", "md", "mdx", "css", "scss", "html", "yml", "yaml", "toml",
  "kt", "kts", "java", "swift", "m", "mm", "h", "c", "cc", "cpp", "hpp", "rs", "go", "py", "rb", "sh", "zsh",
  "gradle", "xml", "plist", "sql", "txt", "lock", "env",
]);

const REFERENCE = /^((?:~|\.{1,2})?\/?(?:[\w@.+-]+\/)*[\w@+-][\w@.+-]*\.([A-Za-z0-9]{1,8}))(?::(\d+)(?:-(\d+)|:\d+)?|#L(\d+)(?:-L(\d+))?)?$/;

export function fileReference(text: string): FileReference | undefined {
  const match = REFERENCE.exec(text.trim());
  if (match === null) return undefined;
  const path = match[1]!;
  const extension = match[2]!.toLowerCase();
  const lineText = match[3] ?? match[5];
  const endText = match[4] ?? match[6];
  const line = lineText === undefined ? undefined : Number(lineText);
  const lineEnd = endText === undefined ? undefined : Number(endText);
  if (/^\d+$/.test(extension)) return undefined;
  if (!path.includes("/") && line === undefined && !KNOWN_EXTENSIONS.has(extension)) return undefined;
  return {
    path, ...(line !== undefined && line > 0 ? { line } : {}),
    ...(line !== undefined && lineEnd !== undefined && lineEnd > line ? { lineEnd } : {}),
  };
}

const FILE_LINK_PREFIX = "#file:";

export function fileLinkTarget(href: string): FileReference | undefined {
  if (!href.startsWith(FILE_LINK_PREFIX)) return undefined;
  let body: string;
  try {
    body = decodeURIComponent(href.slice(FILE_LINK_PREFIX.length));
  } catch {
    return undefined;
  }
  return fileReference(body);
}

const PROSE_REFERENCE = /(^|[\s(（「“"'])((?:~|\.{1,2})?\/?(?:[\w@.+-]+\/)+[\w@+-][\w@.+-]*\.[A-Za-z0-9]{1,8}(?::\d+(?:[-:]\d+)?|#L\d+(?:-L\d+)?))(?=$|[\s),.;:!?）」”"'])/g;

export function linkFileReferences(markdown: string): string {
  if (!markdown.includes("/") || !/:\d|#L\d/.test(markdown)) return markdown;
  const protectedSpan = /(`+)[\s\S]*?\1|!?\[[^\]]*\]\([^)]*\)|<[^>\s]+>|https?:\/\/\S+/g;
  let out = "";
  let cursor = 0;
  for (const match of markdown.matchAll(protectedSpan)) {
    out += linkProse(markdown.slice(cursor, match.index));
    out += match[0];
    cursor = match.index + match[0].length;
  }
  return out + linkProse(markdown.slice(cursor));
}

function linkProse(text: string): string {
  return text.replace(PROSE_REFERENCE, (_whole, lead: string, reference: string) => {
    if (fileReference(reference) === undefined) return `${lead}${reference}`;
    return `${lead}[${reference}](${FILE_LINK_PREFIX}${encodeURIComponent(reference)})`;
  });
}
