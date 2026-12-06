import { acquireLock } from "./lock.ts";
import { DaemonServer } from "./server.ts";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { AppHost } from "../core/host/host.ts";
import { assemble, defaultSettings } from "./assembly.ts";
import { installModules } from "./modules.ts";
import { cliEndpointPath, controlSocket, lockPath, supportDirectory } from "../core/data/paths.ts";
import { removeCliEndpoint, writeCliEndpoint } from "./cli-endpoint.ts";
import { describeLegacyImport, openDatabase, type OpenedDatabase } from "../core/data/database.ts";
import { APP_UPDATE, type AppUpdateModule } from "./app-update.ts";
import { ControlServer } from "./control.ts";
import { CodeSignaturePeer } from "./peer.ts";
import { runServiceCommand, runtimeBuild } from "./service.ts";
import { SERVER_EXIT } from "../../shared/protocol/server.ts";
import { errorMessage } from "../../shared/strings.ts";
import { setLocale, t, TRANSLATED_LOCALES } from "../../shared/i18n.ts";
import { loadCatalogs } from "../../shared/locales/index.ts";
import { SERVER_CATALOGS } from "../../shared/locales/server.ts";

if (process.argv[2] === "service") {
  process.exit(await runServiceCommand(process.argv.slice(3), supportDirectory()));
}

mkdirSync(supportDirectory(), { recursive: true });
const lock = acquireLock(lockPath());
if (!lock) {
  console.error("이 데이터 폴더의 서버가 이미 돌고 있습니다");
  process.exit(SERVER_EXIT.stop);
}
let database: OpenedDatabase;
try {
  database = openDatabase(supportDirectory());
} catch (error) {
  console.error(`데이터베이스를 열 수 없습니다: ${errorMessage(error)}`);
  lock.release();
  process.exit(SERVER_EXIT.config);
}
const store = database.store;
const imported = describeLegacyImport(database.legacy);
if (imported !== undefined) console.error(imported);

const build = (() => {
  const main = process.argv[1];
  return main !== undefined && main.endsWith("main.js") && existsSync(join(dirname(main), "bundle.json")) ? runtimeBuild(main) : undefined;
})();

const token = process.env.SOGUEM_CORE_TOKEN || randomBytes(32).toString("base64url");
const cliToken = randomBytes(32).toString("base64url");
const server = new DaemonServer({ token, cliToken, intents: {} });
await loadCatalogs(TRANSLATED_LOCALES, SERVER_CATALOGS);
const host = new AppHost({
  server, store, assemble, defaultSettings,
  backup: (target) => database.cluster.dumpTo(target),
  dataDirectory: supportDirectory(),
  restart: () => { setTimeout(() => shutdown(SERVER_EXIT.restart), 100); },
  locale: setLocale,
});
installModules(host, undefined, { autoSetup: true });

const control = new ControlServer({
  path: controlSocket(),
  verifier: new CodeSignaturePeer(process.env.SOGUEM_CLIENT_REQUIREMENT),
  clients: host.clients,
  endpoint: () => ({ port: server.port, token }),
  ...(build === undefined ? {} : { build }),
  quitting: async (client, relaunch) => {
    await host.clientQuitting();
    try {
      host.module<AppUpdateModule>(APP_UPDATE)?.handOff(client.pid, relaunch);
    } catch (error) {
      console.error(`받아 둔 빌드를 넘기지 못했습니다: ${errorMessage(error)}`);
    }
  },
  restart: () => {
    if (!host.idle) return t("Recording is in progress, so the server won't restart now. It tries again after the recording ends.");
    setTimeout(() => shutdown(SERVER_EXIT.restart), 100);
    return undefined;
  },
});

let closing = false;
function shutdown(code: number = SERVER_EXIT.stop): void {
  if (closing) return;
  closing = true;
  const finish = (): void => {
    removeCliEndpoint(cliEndpointPath(), process.pid);
    control.close();
    server.stop();
    try {
      store.close();
    } catch {
    }
    try {
      database.cluster.stopAndWait(5000);
    } catch {
    }
    lock!.release();
    process.exit(code);
  };
  const timer = setTimeout(finish, 3000);
  void host.shutdown().catch(() => {}).finally(() => {
    clearTimeout(timer);
    finish();
  });
}

process.on("SIGTERM", () => shutdown());
process.on("SIGINT", () => shutdown());

try {
  writeCliEndpoint(cliEndpointPath(), { port: server.port, token: cliToken, pid: process.pid });
} catch (error) {
  console.error(`CLI 접속 정보를 쓰지 못했습니다: ${errorMessage(error)}`);
}
try {
  await control.listen();
} catch (error) {
  console.error(`제어 소켓을 열지 못했습니다: ${errorMessage(error)}`);
}
console.log(JSON.stringify({ port: server.port }));

void host.bootstrap();
