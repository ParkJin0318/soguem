import { createRoot } from "react-dom/client";
import { CoreClient } from "../../core/data/client.ts";
import { UIHostProvider, type UIHost } from "../../core/data/host.tsx";
import { REMOTE_SOCKET_PATH } from "../../../shared/protocol/remote.ts";
import { App } from "./components/App.tsx";
import { Pair } from "./components/Pair.tsx";
import { navigate } from "./hooks.ts";
import { pair, pairedState, takePairCode, type PairAttempt } from "./pair.ts";
import { startPresence } from "./presence.ts";
import { refreshPush, registerServiceWorker } from "./push.ts";
import { migrateLegacyStorage } from "./storage.ts";

const PAIR_CHECK_MS = 10_000;

migrateLegacyStorage();

const root = createRoot(document.getElementById("root")!);

function start(): void {
  const client = new CoreClient();
  const endpoint = { url: `${location.protocol === "https:" ? "wss" : "ws"}://${location.host}${REMOTE_SOCKET_PATH}` };
  client.connect(endpoint);
  startPresence(client, endpoint);

  const host: UIHost = { client, showMeeting: () => undefined };

  const ready = registerServiceWorker();
  const stopWaiting = client.onStatus(() => {
    if (client.status !== "open") return;
    stopWaiting();
    void ready.then(() => refreshPush(client));
  });

  let checkedAt = 0;
  client.onStatus(() => {
    if (client.status !== "down" || Date.now() - checkedAt < PAIR_CHECK_MS) return;
    checkedAt = Date.now();
    void pairedState().then((paired) => {
      if (paired === false) location.reload();
    });
  });

  navigator.serviceWorker?.addEventListener("message", (event: MessageEvent<{ type?: string; url?: string }>) => {
    if (event.data?.type !== "navigate" || typeof event.data.url !== "string") return;
    const hash = new URL(event.data.url, location.origin).hash;
    if (hash !== "") {
      location.hash = hash;
    } else {
      navigate({ name: "list" });
    }
  });

  root.render(
    <UIHostProvider host={host}>
      <App />
    </UIHostProvider>,
  );
}

async function boot(): Promise<void> {
  const code = takePairCode();
  const attempt: PairAttempt | undefined = code === undefined ? undefined : await pair(code);
  if (attempt !== "paired" && await pairedState() === false) {
    root.render(<Pair {...(attempt !== undefined ? { initialFailure: attempt } : {})} onPaired={() => location.reload()} />);
    return;
  }
  start();
}

window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => {
  const style = document.createElement("style");
  style.append(document.createTextNode("*,*::before,*::after{transition:none !important}"));
  document.head.append(style);
  void document.body.offsetHeight;
  requestAnimationFrame(() => requestAnimationFrame(() => style.remove()));
});

void boot();
