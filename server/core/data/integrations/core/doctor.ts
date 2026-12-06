import { caSummary } from "./tls.ts";
import { cacheDir } from "../../../../../tools/src/core/paths.ts";
import { userToolPath } from "../../process-runner.ts";

export type CheckStatus = "ok" | "warn" | "fail" | "skip";

export interface CheckResult {
  name: string;
  status: CheckStatus;
  detail: string;
  hint?: string;
}

export async function runDoctor(only?: string): Promise<CheckResult[]> {
  const results: CheckResult[] = [];
  const want = (group: string): boolean => !only || only === group;

  if (want("env")) {
    results.push(checkRuntime(), checkProxy(), checkCa(), checkPaths(), checkTools());
  }
  return results;
}

function checkRuntime(): CheckResult {
  return {
    name: "runtime",
    status: "ok",
    detail: `bun ${Bun.version} · ${process.platform}/${process.arch}`,
  };
}

function checkProxy(): CheckResult {
  const proxy = process.env.HTTPS_PROXY || process.env.https_proxy;
  if (!proxy) {
    return { name: "proxy", status: "ok", detail: "HTTPS_PROXY 미설정 (직접 연결)" };
  }
  return { name: "proxy", status: "ok", detail: `HTTPS_PROXY=${proxy}` };
}

function checkCa(): CheckResult {
  const { sources, total } = caSummary();
  const rejectDisabled = process.env.NODE_TLS_REJECT_UNAUTHORIZED === "0";

  if (rejectDisabled) {
    return {
      name: "tls",
      status: "warn",
      detail: "NODE_TLS_REJECT_UNAUTHORIZED=0 — 인증서 검증이 꺼져 있습니다",
      hint: "soguem는 시스템이 신뢰하는 CA를 직접 실어 보내므로 이 값은 필요 없습니다. 해제하세요.",
    };
  }
  if (total === 0) {
    return {
      name: "tls",
      status: process.env.SOGUEM_CLI_CA_AUTO === "0" ? "warn" : "ok",
      detail:
        process.env.SOGUEM_CLI_CA_AUTO === "0"
          ? "SOGUEM_CLI_CA_AUTO=0 — CA 자동 수집이 꺼져 있습니다 (기본 신뢰 목록만 사용)"
          : "추가 CA 없음 (기본 신뢰 목록만 사용)",
      hint: "사내 프록시 환경이라면 `SOGUEM_CLI_CA_BUNDLE=<CA 번들 경로>`로 직접 지정하세요.",
    };
  }
  const detail = sources.map((src) => `${shortenCaLabel(src.label)}(${src.count})`).join(" + ");
  return { name: "tls", status: "ok", detail: `CA ${total}개 · ${detail}` };
}

function shortenCaLabel(label: string): string {
  const home = process.env.HOME;
  return home && label.startsWith(home) ? `~${label.slice(home.length)}` : label;
}

function checkPaths(): CheckResult {
  try {
    return { name: "paths", status: "ok", detail: `cache=${cacheDir()}` };
  } catch (err) {
    return {
      name: "paths",
      status: "fail",
      detail: `캐시 디렉터리를 만들 수 없습니다: ${String(err)}`,
      hint: "HOME 권한 또는 XDG_CACHE_HOME 설정을 확인하세요.",
    };
  }
}

const TOOLS: readonly (readonly [name: string, uses: string])[] = [
  ["git", "wiki check·verify·hook"],
  ["gh", "Git 탭의 GitHub 클론"],
  ["uv", "wiki extract·transcribe·add·setup"],
  ["pandoc", "wiki add 의 docx"],
];

export function checkTools(found: (name: string) => boolean = (name) => Bun.which(name, { PATH: userToolPath() }) !== null): CheckResult {
  const missing = TOOLS.filter(([name]) => !found(name));
  if (missing.length === 0) return { name: "tools", status: "ok", detail: `${TOOLS.map(([name]) => name).join(" · ")} (서버의 PATH)` };
  return {
    name: "tools",
    status: "warn",
    detail: `서버의 PATH 에 없음: ${missing.map(([name, uses]) => `${name}(${uses})`).join(", ")}`,
    hint: "서버는 셸의 PATH 대신 ~/.local/bin·/opt/homebrew/bin·/usr/local/bin 을 더해 찾습니다. 다른 자리에 깔았다면 그 가운데 한 곳에 링크하세요.",
  };
}
