import { extraCa } from "../../core/data/integrations/core/tls.ts";

const IMAGE_HOSTS: ReadonlySet<string> = new Set(["upload.wikimedia.org", "thumb.wikimedia.org"]);
const USER_AGENT = "soguem-genui/1.0";
const TIMEOUT_MS = 12_000;
const CONCURRENCY = 4;

export const TRIP_TITLES_MAX = 8;
export const TRIP_TITLE_CHARS_MAX = 160;

export type TripStopImage =
  | {
    status: "available"; place: string; image_url: string; artist: string; license: string;
    credit_url: string; article_url: string; note: string;
  }
  | { status: "unavailable"; place: string; reason: string };

export interface TripStopImages {
  source: string;
  stops: TripStopImage[];
}

export type Fetch = (url: string, init?: RequestInit) => Promise<Response>;

const trustedFetch: Fetch = (url, init) => {
  const ca = extraCa();
  return fetch(url, { ...init, ...(ca === undefined ? {} : { tls: { ca } }) } as RequestInit);
};

export function commonsFilename(url: string): string | undefined {
  let path: string;
  try {
    path = new URL(url).pathname;
  } catch {
    return undefined;
  }
  const match = /^\/wikipedia\/commons\/(?:thumb\/)?[0-9a-f]\/[0-9a-f]{2}\/([^/]+)(?:\/[^/]+)?$/.exec(path);
  if (match === null) return undefined;
  try {
    return decodeURIComponent(match[1]!).replaceAll(" ", "_");
  } catch {
    return undefined;
  }
}

function isAllowedImage(url: unknown): url is string {
  if (typeof url !== "string") return false;
  try {
    const parsed = new URL(url);
    return parsed.protocol === "https:" && IMAGE_HOSTS.has(parsed.hostname);
  } catch {
    return false;
  }
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " " };

export function plainText(html: unknown): string {
  if (typeof html !== "string") return "";
  return html
    .replace(/<[^>]*>/g, "")
    .replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, name: string) => {
      if (name.startsWith("#x") || name.startsWith("#X")) return String.fromCodePoint(Number.parseInt(name.slice(2), 16));
      if (name.startsWith("#")) return String.fromCodePoint(Number.parseInt(name.slice(1), 10));
      return ENTITIES[name.toLowerCase()] ?? whole;
    })
    .trim()
    .slice(0, 500);
}

async function getJSON(fetcher: Fetch, url: string): Promise<unknown> {
  const response = await fetcher(url, { headers: { "User-Agent": USER_AGENT }, signal: AbortSignal.timeout(TIMEOUT_MS) });
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  return response.json();
}

async function fetchCard(title: string, fetcher: Fetch): Promise<TripStopImage> {
  const summary = await getJSON(fetcher, `https://en.wikipedia.org/api/rest_v1/page/summary/${encodeURIComponent(title)}`) as {
    thumbnail?: { source?: unknown }; originalimage?: { source?: unknown };
  };
  const image = summary.thumbnail?.source;
  const original = summary.originalimage?.source;
  if (!isAllowedImage(image) || !isAllowedImage(original)) throw new Error("no supported image");
  const filename = commonsFilename(original);
  if (filename === undefined) throw new Error("not backed by Commons");
  if (commonsFilename(image) !== filename) throw new Error("photo and attribution differ");

  const query = new URLSearchParams({
    action: "query", format: "json", prop: "imageinfo", iiprop: "extmetadata", titles: `File:${filename}`,
  });
  const metadata = await getJSON(fetcher, `https://commons.wikimedia.org/w/api.php?${query}`) as {
    query?: { pages?: Record<string, { imageinfo?: { extmetadata?: Record<string, { value?: unknown }> }[] }> };
  };
  const page = Object.values(metadata.query?.pages ?? {})[0];
  const info = page?.imageinfo?.[0]?.extmetadata ?? {};
  const license = plainText(info.LicenseShortName?.value);
  const artist = plainText(info.Artist?.value);
  if (artist === "" || license === "" || !(license.startsWith("CC") || license === "Public domain")) {
    throw new Error("no reusable attribution");
  }
  return {
    status: "available", place: title, image_url: image, artist, license,
    credit_url: `https://commons.wikimedia.org/wiki/File:${encodeURIComponent(filename)}`,
    article_url: `https://en.wikipedia.org/wiki/${encodeURIComponent(title)}`,
    note: "Photo from this Wikipedia article; confirm the pictured subject fits the destination. It is not a live camera view.",
  };
}

export function validTripTitles(titles: unknown): string[] | undefined {
  if (!Array.isArray(titles) || titles.length < 1 || titles.length > TRIP_TITLES_MAX) return undefined;
  const out: string[] = [];
  for (const title of titles) {
    if (typeof title !== "string" || title.trim() === "" || title.length > TRIP_TITLE_CHARS_MAX) return undefined;
    out.push(title.trim());
  }
  return out;
}

export async function tripStopImages(titles: readonly string[], fetcher: Fetch = trustedFetch): Promise<TripStopImages> {
  const stops: TripStopImage[] = new Array(titles.length);
  let next = 0;
  const worker = async (): Promise<void> => {
    for (;;) {
      const index = next;
      next += 1;
      if (index >= titles.length) return;
      const title = titles[index]!;
      try {
        stops[index] = await fetchCard(title, fetcher);
      } catch {
        stops[index] = {
          status: "unavailable", place: title,
          reason: "The photo source or reusable attribution could not be retrieved. Use a text card for this stop.",
        };
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(CONCURRENCY, titles.length) }, worker));
  return { source: "Wikipedia / Wikimedia Commons", stops };
}
