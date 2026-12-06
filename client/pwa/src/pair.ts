import { REMOTE_PAIR_PATH, type RemotePairResult, type RemotePairState } from "../../../shared/protocol/remote.ts";

export type PairAttempt = RemotePairResult | "offline";

const CHECK_TIMEOUT_MS = 4_000;

export async function pairedState(): Promise<boolean | undefined> {
  try {
    const response = await fetch(REMOTE_PAIR_PATH, { cache: "no-store", signal: AbortSignal.timeout(CHECK_TIMEOUT_MS) });
    if (!response.ok) return undefined;
    return ((await response.json()) as RemotePairState).paired;
  } catch {
    return undefined;
  }
}

export async function pair(code: string): Promise<PairAttempt> {
  try {
    const response = await fetch(REMOTE_PAIR_PATH, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code }),
      cache: "no-store",
    });
    const body = (await response.json().catch(() => undefined)) as { result?: RemotePairResult } | undefined;
    return body?.result ?? (response.ok ? "paired" : "wrong");
  } catch {
    return "offline";
  }
}

export function takePairCode(): string | undefined {
  const url = new URL(location.href);
  const code = url.searchParams.get("pair");
  if (code === null) return undefined;
  url.searchParams.delete("pair");
  history.replaceState(history.state, "", `${url.pathname}${url.search}${url.hash}`);
  return code;
}
