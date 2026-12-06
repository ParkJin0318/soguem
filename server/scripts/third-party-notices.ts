import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const REPO = join(import.meta.dir, "..", "..");
const LICENSE_FILE = /^(licen[cs]e|copying)(\.|-|$)/i;

interface LockEntry { version?: string; license?: string; dev?: boolean; link?: boolean }

const [out, postgres, ...rest] = process.argv.slice(2);
const strict = rest.includes("--strict");
if (out === undefined || postgres === undefined) {
  console.error("쓰는 법: bun server/scripts/third-party-notices.ts <내보낼 폴더> <PostgreSQL 실행본 폴더> [--strict]");
  process.exit(2);
}

function fail(message: string): never {
  console.error(message);
  process.exit(1);
}

function copy(from: string, name: string): string {
  if (!existsSync(from)) fail(`고지 파일이 없습니다: ${from}`);
  copyFileSync(from, join(out!, name));
  return name;
}

function npmNotices(): string {
  const lock = JSON.parse(readFileSync(join(REPO, "package-lock.json"), "utf8")) as { packages: Record<string, LockEntry> };
  const sections: string[] = [];
  for (const [path, entry] of Object.entries(lock.packages)) {
    if (!path.startsWith("node_modules/") || entry.dev === true || entry.link === true) continue;
    const name = path.slice(path.lastIndexOf("node_modules/") + "node_modules/".length);
    if (name.startsWith("@types/")) continue;
    const directory = join(REPO, path);
    const files = existsSync(directory) ? readdirSync(directory).filter((file) => LICENSE_FILE.test(file)).sort() : [];
    const texts = files.map((file) => readFileSync(join(directory, file), "utf8").trim());
    sections.push([`## ${name} ${entry.version ?? ""} (${entry.license ?? "라이선스 표기 없음"})`, ...texts].join("\n\n"));
  }
  return `# 앱에 묶인 npm 패키지\n\n${sections.join("\n\n")}\n`;
}

async function bunNotice(): Promise<string> {
  const url = `https://raw.githubusercontent.com/oven-sh/bun/bun-v${Bun.version}/LICENSE.md`;
  try {
    const response = await fetch(url, { signal: AbortSignal.timeout(30_000) });
    if (!response.ok) throw new Error(`HTTP ${response.status}`);
    return `# Bun ${Bun.version}\n\n출처: ${url}\n\n${await response.text()}`;
  } catch (error) {
    if (strict) fail(`Bun 라이선스를 받지 못했습니다(${url}): ${String(error)}`);
    console.error(`  (Bun 라이선스를 받지 못해 주소만 적습니다: ${String(error)})`);
    return `# Bun ${Bun.version}\n\n이 빌드는 Bun 의 라이선스를 받지 못했습니다. 원문: ${url}\n`;
  }
}

mkdirSync(out, { recursive: true });
const electron = join(REPO, "node_modules", "electron", "dist");
const pgLicenses = join(postgres, "share", "licenses");
if (!existsSync(join(pgLicenses, "postgresql.txt"))) fail(`${pgLicenses} 에 PostgreSQL 고지가 없습니다. scripts/build-postgres.sh 를 다시 돌려 주십시오.`);

const files = [
  copy(join(REPO, "LICENSE"), "soguem.txt"),
  copy(join(electron, "LICENSE"), "electron.txt"),
  copy(join(electron, "LICENSES.chromium.html"), "chromium.html"),
  ...readdirSync(pgLicenses).sort().map((file) => copy(join(pgLicenses, file), file)),
  copy(join(REPO, "client", "core", "designsystem", "theme", "fonts", "LICENSE-Pretendard.txt"), "font-pretendard.txt"),
  copy(join(REPO, "client", "pwa", "src", "styles", "fonts", "LICENSE-Geist.txt"), "font-geist.txt"),
  copy(join(REPO, "client", "pwa", "src", "styles", "fonts", "LICENSE-GeistMono.txt"), "font-geist-mono.txt"),
  copy(join(REPO, "client", "core", "session", "generated-ui", "vendor", "NOTICE.md"), "generated-ui.md"),
];
writeFileSync(join(out, "bun.md"), await bunNotice());
writeFileSync(join(out, "npm.md"), npmNotices());
files.push("bun.md", "npm.md");

writeFileSync(join(out, "README.txt"), [
  "soguem 은 MIT 라이선스입니다(soguem.txt). 이 앱에 함께 실린 다른 소프트웨어의 라이선스와 고지는 아래 파일에 있습니다.",
  "",
  ...files.sort().map((file) => `- ${file}`),
  "",
].join("\n"));
console.log(`▸ 고지 ${files.length}개 → ${out}`);
