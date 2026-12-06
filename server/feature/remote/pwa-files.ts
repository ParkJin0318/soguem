import { existsSync, statSync } from "node:fs";
import { extname, join, normalize, resolve, sep } from "node:path";
import { t } from "../../../shared/i18n.ts";

const MIME: Readonly<Record<string, string>> = {
  ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8",
  ".json": "application/json", ".webmanifest": "application/manifest+json", ".png": "image/png", ".svg": "image/svg+xml",
  ".ico": "image/x-icon", ".woff2": "font/woff2", ".txt": "text/plain; charset=utf-8",
};

const HTML_POLICY = "default-src 'self'; img-src 'self' blob: data:; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'";

export function pwaRoot(environment: Readonly<Record<string, string | undefined>> = process.env): string {
  return environment.PWA_RESOURCES ?? resolve(import.meta.dir, "../../../client/pwa/dist");
}

export function pwaAvailable(root: string): boolean {
  return existsSync(join(root, "index.html"));
}

export function servePwa(root: string, request: Request): Response {
  if (request.method !== "GET" && request.method !== "HEAD") return new Response("GET only", { status: 405 });
  const base = resolve(root);
  let relative: string;
  try {
    relative = normalize(decodeURIComponent(new URL(request.url).pathname)).replace(/^\/+/, "");
  } catch {
    return new Response(t("Not found."), { status: 404 });
  }
  let path = resolve(base, relative);
  if (path !== base && !path.startsWith(`${base}${sep}`)) return new Response(t("Not found."), { status: 404 });
  if (relative === "" || !existsSync(path) || statSync(path).isDirectory()) path = join(base, "index.html");
  if (!existsSync(path)) {
    return new Response(t("The PWA hasn't been built yet. Run `cd client/pwa && bun run build`."), {
      status: 503, headers: { "Content-Type": "text/plain; charset=utf-8" },
    });
  }
  const extension = extname(path);
  const headers: Record<string, string> = {
    "Content-Type": MIME[extension] ?? "application/octet-stream",
    "Cache-Control": path.includes(`${join(base, "assets")}${sep}`) ? "public, max-age=31536000, immutable" : "no-cache",
    "X-Content-Type-Options": "nosniff",
  };
  if (path.endsWith("sw.js")) headers["Service-Worker-Allowed"] = "/";
  if (extension === ".html") headers["Content-Security-Policy"] = HTML_POLICY;
  return new Response(Bun.file(path), { headers });
}
