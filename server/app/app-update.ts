import { existsSync, mkdirSync, readFileSync, readdirSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { basename, dirname, join } from "node:path";
import { z } from "zod";
import { fileSha256 } from "../core/data/file-hash.ts";
import { ShellProcessRunner, failureReason, succeeded, type ProcessRunning } from "../core/data/process-runner.ts";
import { supportDirectory, updatesDirectory } from "../core/data/paths.ts";
import type { AppHost, AppModule } from "../core/host/host.ts";
import type { MeetingsSeam } from "../core/host/seams.ts";
import type { AppUpdateStateValue, AppUpdateStatus } from "../../shared/protocol/app.ts";
import { describeError, splitLines } from "../../shared/strings.ts";
import { applyCommand, BACKUP_DUMP_FILE, detach } from "./app-update-apply.ts";
import { intlLocale, t } from "../../shared/i18n.ts";

export const APP_UPDATE = "update";
const APP_UPDATE_TOPIC = "app.update";
export const UPDATE_MANIFEST = "soguem-update.json";
export const UPDATE_CHANNEL = "desktop-latest";

const RELAUNCH_WINDOW_MS = 60_000;
const FIRST_CHECK_DELAY_MS = 60_000;
const CHECK_INTERVAL_MS = 60 * 60_000;
const DOWNLOAD_TIMEOUT_SECONDS = 15 * 60;
const VERIFY_TIMEOUT_SECONDS = 5 * 60;
const STAGED = "staged";
const UNPACKED = "staged.tmp";
const DOWNLOAD = "download";
export const TRUSTED_REQUIREMENT = "release-requirement";
const signerChanges = (): string => t("Its signing identity differs from builds made on this device, so macOS may ask again for microphone, system audio and screen recording permission the first time it opens.");

const buildStampSchema = z.object({
  version: z.string(),
  build: z.number().int().optional(),
  commit: z.string().optional(),
  committedAt: z.string().optional(),
  bundleId: z.string().regex(/^[A-Za-z0-9.-]+$/).optional(),
  repo: z.string().optional(),
  local: z.boolean().optional(),
});
type BuildStamp = z.infer<typeof buildStampSchema>;

const releaseManifestSchema = buildStampSchema.extend({
  build: z.number().int(),
  commit: z.string(),
  committedAt: z.string(),
  tag: z.string(),
  asset: z.string(),
  sha256: z.string(),
  size: z.number().int(),
});
type ReleaseManifest = z.infer<typeof releaseManifestSchema>;

export interface AppUpdateSeams {
  runner: ProcessRunning;
  bundlePath: string | undefined;
  directory: string;
  dataDirectory: string;
  backupDirectory: string;
  snapshot(directory: string): string | undefined;
  now(): number;
  detach(executable: string, args: string[], logPath: string): void;
}

export interface AppUpdateHooks {
  changed(state: AppUpdateStateValue): void;
  ready(message: string): void;
  busy(): string | undefined;
}

export function runningBundle(mainScript: string | undefined = process.argv[1]): string | undefined {
  if (mainScript === undefined || basename(mainScript) !== "main.js") return undefined;
  try {
    const { app } = JSON.parse(readFileSync(join(dirname(mainScript), "bundle.json"), "utf8")) as { app?: unknown };
    return typeof app === "string" && app.endsWith(".app") && existsSync(app) ? app : undefined;
  } catch {
    return undefined;
  }
}

function realSeams(): AppUpdateSeams {
  return {
    runner: new ShellProcessRunner(),
    bundlePath: runningBundle(),
    directory: updatesDirectory(),
    dataDirectory: supportDirectory(),
    backupDirectory: join(homedir(), "soguem-backup"),
    snapshot: () => undefined,
    now: () => Date.now(),
    detach,
  };
}

function readStamp(bundle: string): BuildStamp | undefined {
  try {
    const parsed = buildStampSchema.safeParse(JSON.parse(readFileSync(join(bundle, "Contents", "Resources", "build.json"), "utf8")));
    return parsed.success ? parsed.data : undefined;
  } catch {
    return undefined;
  }
}

function hasLiveMarker(bundle: string): boolean {
  return existsSync(join(bundle, "Contents", "Resources", "live"));
}

function appIn(directory: string): string | undefined {
  try {
    return readdirSync(directory).find((name) => name.endsWith(".app"));
  } catch {
    return undefined;
  }
}

function isNewer(release: ReleaseManifest, current: BuildStamp): boolean {
  return release.commit !== current.commit && Date.parse(release.committedAt) > (Date.parse(current.committedAt ?? "") || 0);
}

function buildLabel(release: ReleaseManifest): string {
  return t("Build {build} ({commit})", { build: release.build, commit: release.commit.slice(0, 7) });
}

function clock(ms: number): string {
  return new Date(ms).toLocaleTimeString(intlLocale(), { hour: "2-digit", minute: "2-digit", hour12: false });
}

type Text = () => string;

export class AppUpdater {
  private stamp: BuildStamp | undefined;
  private mode: "release" | "local" | undefined;
  private requirement: string | undefined;
  private live = false;
  private status: AppUpdateStatus = "off";
  private detail: Text = () => t("Checking whether to receive updates.");
  private staged: ReleaseManifest | undefined;
  private announced: string | undefined;
  private relaunchUntil = 0;
  private checking: Promise<void> | undefined;

  constructor(private readonly hooks: AppUpdateHooks, private readonly seams: AppUpdateSeams) {}

  get value(): AppUpdateStateValue {
    return {
      current: this.currentLabel(),
      status: this.status,
      detail: this.detail(),
      canCheck: this.receiving && this.status !== "checking" && this.status !== "downloading",
      canRestart: this.staged !== undefined,
    };
  }

  get receiving(): boolean {
    return this.mode !== undefined;
  }

  async start(): Promise<void> {
    const bundle = this.seams.bundlePath;
    if (bundle === undefined) return this.set("off", () => t("This is a development run, so it doesn't receive updates."));
    this.stamp = readStamp(bundle);
    if (this.stamp === undefined) {
      return this.set("off", () => t("Couldn't read the bundle's build info (build.json), so it doesn't receive updates."));
    }
    if (this.stamp.local === true) {
      if (this.stamp.repo === undefined || this.stamp.bundleId === undefined) {
        return this.set("off", () => t("This build was made on this device and has no release to receive, so it doesn't receive updates. It was built with a changed bundle ID, or from a checkout without the GitHub remote the release branch came from."));
      }
      this.mode = "local";
      this.requirement = this.trustedRequirement();
    } else {
      if (this.stamp.repo === undefined) {
        return this.set("off", () => t("This is an older build made on this device, so it doesn't receive updates. Rebuild and install it from the current code (scripts/install-app.sh) and it receives releases on its own from then on."));
      }
      let requirement: string;
      try {
        requirement = await this.designated(bundle);
      } catch (error) {
        const reason = describeError(error);
        return this.set("off", () => t("Couldn't read this bundle's signature, so it doesn't receive updates. {reason}", { reason }));
      }
      if (/\bcdhash\b/.test(requirement)) {
        return this.set("off", () => t("This build has no signing identity, so new builds' signatures can't be verified and it doesn't receive updates. Reinstall a release build."));
      }
      this.mode = "release";
      this.requirement = requirement;
      this.trust(requirement);
    }
    this.live = hasLiveMarker(bundle);
    this.restoreStaged();
    if (this.staged !== undefined) this.setReady();
    else this.set("idle", () => t("Checking for a new build soon."));
  }

  check(): Promise<void> {
    if (!this.receiving) return Promise.resolve();
    this.checking ??= this.runCheck().finally(() => {
      this.checking = undefined;
    });
    return this.checking;
  }

  restart(): void {
    if (this.staged === undefined) throw new Error(t("There's no downloaded build."));
    const busy = this.hooks.busy();
    if (busy !== undefined) throw new Error(busy);
    this.relaunchUntil = this.seams.now() + RELAUNCH_WINDOW_MS;
  }

  handOff(clientPID: number): boolean {
    const target = this.seams.bundlePath;
    if (this.staged === undefined || target === undefined) return false;
    const { directory, dataDirectory, backupDirectory } = this.seams;
    const copied = this.seams.snapshot(join(directory, "db-snapshot")) ?? dataDirectory;
    const { executable, args } = applyCommand({
      shellPID: clientPID, daemonPID: clientPID, directory, target, dataDirectory: copied, backupDirectory,
      relaunch: this.seams.now() <= this.relaunchUntil,
    });
    this.seams.detach(executable, args, join(directory, "apply.log"));
    return true;
  }

  private async runCheck(): Promise<void> {
    const current = this.stamp!;
    this.set("checking", () => t("Checking for a new build."));
    let release: ReleaseManifest;
    try {
      const result = await this.seams.runner.run(
        "gh", ["release", "download", UPDATE_CHANNEL, "--repo", current.repo!, "--pattern", UPDATE_MANIFEST, "--output", "-"], { timeout: 60 },
      );
      if (!succeeded(result)) return this.failCheck(failureReason(result));
      const parsed = releaseManifestSchema.safeParse(JSON.parse(result.stdout));
      if (!parsed.success) return this.failCheck(t("Couldn't read the release manifest."));
      release = parsed.data;
    } catch (error) {
      return this.failCheck(describeError(error));
    }
    if (this.staged?.commit === release.commit) return this.setReady();
    if (this.staged !== undefined) this.dropStaged();
    if (!isNewer(release, current)) {
      const checkedAt = this.seams.now();
      return this.set("idle", () => t("Up to date. Checked at {checkedAt}.", { checkedAt: clock(checkedAt) }));
    }

    this.set("downloading", () => t("Downloading {release}.", { release: buildLabel(release) }));
    const reason = await this.fetch(release, current.repo!);
    this.clean(DOWNLOAD, UNPACKED);
    if (reason !== undefined) {
      return this.fail(() => t("Didn't download {release}. {reason}", { release: buildLabel(release), reason }));
    }
    this.setReady();
    if (this.announced !== release.commit) {
      this.announced = release.commit;
      this.hooks.ready(this.withSignerNote(t("Downloaded a new build (build {build}). It takes effect when you quit the app.", { build: release.build })));
    }
  }

  private async fetch(release: ReleaseManifest, repo: string): Promise<string | undefined> {
    const { directory, runner } = this.seams;
    const download = join(directory, DOWNLOAD);
    const unpacked = join(directory, UNPACKED);
    this.clean(DOWNLOAD, UNPACKED);
    try {
      mkdirSync(download, { recursive: true });
      const fetched = await runner.run(
        "gh", ["release", "download", release.tag, "--repo", repo, "--pattern", release.asset, "--dir", download, "--clobber"],
        { timeout: DOWNLOAD_TIMEOUT_SECONDS },
      );
      if (!succeeded(fetched)) return failureReason(fetched);
      const zip = join(download, release.asset);
      if (await fileSha256(zip) !== release.sha256.toLowerCase()) return t("The downloaded file's checksum doesn't match the manifest.");
      const unzip = await runner.run("ditto", ["-x", "-k", zip, unpacked], { timeout: VERIFY_TIMEOUT_SECONDS });
      if (!succeeded(unzip)) return t("Couldn't unzip it. {unzip}", { unzip: failureReason(unzip) });
      const name = appIn(unpacked);
      if (name === undefined) return t("The downloaded file has no app bundle.");
      const app = join(unpacked, name);
      await runner.run("xattr", ["-dr", "com.apple.quarantine", app], { timeout: 60 });
      const sealed = await runner.run("codesign", ["--verify", "--deep", "--strict", app], { timeout: VERIFY_TIMEOUT_SECONDS });
      if (!succeeded(sealed)) return t("The signature isn't intact. {sealed}", { sealed: failureReason(sealed) });
      let requirement = this.requirement;
      if (requirement === undefined) {
        const id = await runner.run("codesign", ["--verify", "-R", `=identifier "${this.stamp!.bundleId}"`, app], { timeout: VERIFY_TIMEOUT_SECONDS });
        if (!succeeded(id)) return t("The bundle ID differs from this installation.");
        try {
          requirement = await this.designated(app);
        } catch (error) {
          return t("Couldn't read the downloaded bundle's signature. {error}", { error: describeError(error) });
        }
        if (/\bcdhash\b/.test(requirement)) return t("The build has no signing identity.");
      }
      const same = await runner.run("codesign", ["--verify", "-R", `=${requirement}`, app], { timeout: VERIFY_TIMEOUT_SECONDS });
      if (!succeeded(same)) return this.mode === "local"
        ? t("The signature differs from the release identity this Mac trusts.")
        : t("The signature differs from this installation.");
      if (readStamp(app)?.commit !== release.commit) return t("The bundle's build info doesn't match the manifest.");
      if (hasLiveMarker(app) !== this.live) return t("The live data folder marker differs from this installation.");

      const staged = join(directory, STAGED);
      rmSync(staged, { recursive: true, force: true });
      mkdirSync(staged);
      renameSync(app, join(staged, name));
      writeFileSync(join(staged, "release.json"), JSON.stringify(release));
      this.staged = release;
      if (this.requirement === undefined) {
        this.requirement = requirement;
        this.trust(requirement);
      }
      return undefined;
    } catch (error) {
      return describeError(error);
    }
  }

  private restoreStaged(): void {
    this.clean(DOWNLOAD, UNPACKED);
    const staged = join(this.seams.directory, STAGED);
    let release: ReleaseManifest | undefined;
    try {
      release = releaseManifestSchema.parse(JSON.parse(readFileSync(join(staged, "release.json"), "utf8")));
    } catch {
      release = undefined;
    }
    if (release !== undefined && appIn(staged) !== undefined && isNewer(release, this.stamp!)) {
      this.staged = release;
      this.announced = release.commit;
      return;
    }
    this.dropStaged();
  }

  private dropStaged(): void {
    this.staged = undefined;
    this.clean(STAGED);
  }

  private async designated(bundle: string): Promise<string> {
    const result = await this.seams.runner.run("codesign", ["-d", "-r-", bundle], { timeout: 60 });
    const line = splitLines(result.stdout, true).find((text) => text.startsWith("designated => "));
    if (!succeeded(result) || line === undefined) throw new Error(failureReason(result));
    return line.slice("designated => ".length).trim();
  }

  private trustedRequirement(): string | undefined {
    try {
      const text = readFileSync(join(this.seams.directory, TRUSTED_REQUIREMENT), "utf8").trim();
      return text === "" ? undefined : text;
    } catch {
      return undefined;
    }
  }

  private trust(requirement: string): void {
    if (this.trustedRequirement() === requirement) return;
    try {
      mkdirSync(this.seams.directory, { recursive: true });
      writeFileSync(join(this.seams.directory, TRUSTED_REQUIREMENT), `${requirement}\n`);
    } catch {
    }
  }

  private withSignerNote(message: string): string {
    return this.mode === "local" ? `${message} ${signerChanges()}` : message;
  }

  private clean(...names: string[]): void {
    for (const name of names) rmSync(join(this.seams.directory, name), { recursive: true, force: true });
  }

  private setReady(): void {
    const staged = this.staged!;
    this.set("ready", () => this.withSignerNote(t("{staged} is downloaded. It takes effect when you quit the app.", { staged: buildLabel(staged) })));
  }

  private failCheck(reason: string): void {
    this.fail(() => t("Couldn't check. {reason}", { reason }));
  }

  private fail(detail: Text): void {
    this.set("failed", detail);
  }

  private set(status: AppUpdateStatus, detail: Text): void {
    this.status = status;
    this.detail = detail;
    this.hooks.changed(this.value);
  }

  private currentLabel(): string {
    if (this.seams.bundlePath === undefined) return t("Development run");
    const stamp = this.stamp;
    if (stamp === undefined) return t("Unknown build");
    const parts = [stamp.version];
    if (stamp.build !== undefined) parts.push(t("Build {build}", { build: stamp.build }));
    if (stamp.commit !== undefined) parts.push(stamp.commit.slice(0, 7));
    if (stamp.local === true || stamp.repo === undefined) parts.push(t("Built on this device"));
    return parts.join(" · ");
  }
}

export interface AppUpdateModule extends AppModule {
  handOff(clientPID: number, relaunch?: boolean): boolean;
}

export function install(host: AppHost, seams: Partial<AppUpdateSeams> = {}): AppUpdateModule {
  const updater = new AppUpdater({
    changed: (state) => host.publish(APP_UPDATE_TOPIC, state),
    ready: (message) => { void host.notifier.notice(message); },
    busy: () => {
      const meetings = host.module<MeetingsSeam>("meetings");
      if (meetings?.isRecording()) return t("A meeting is recording. Stop the recording, then try again.");
      if (meetings?.isProcessing()) return t("A meeting is being transcribed and summarized. Try again when it's done.");
      return undefined;
    },
  }, {
    ...realSeams(),
    snapshot: (directory) => {
      rmSync(directory, { recursive: true, force: true });
      mkdirSync(directory, { recursive: true });
      if (!host.backup(join(directory, BACKUP_DUMP_FILE))) return undefined;
      return directory;
    },
    ...seams,
  });
  host.intent("app.update.check", z.unknown(), () => { void updater.check(); });
  host.intent("app.update.restart", z.unknown(), () => updater.restart());

  let first: ReturnType<typeof setTimeout> | undefined;
  let every: ReturnType<typeof setInterval> | undefined;
  let closed = false;
  void updater.start().then(() => {
    if (closed || !updater.receiving) return;
    first = setTimeout(() => void updater.check(), FIRST_CHECK_DELAY_MS);
    every = setInterval(() => void updater.check(), CHECK_INTERVAL_MS);
  });
  return {
    name: APP_UPDATE,
    reload: () => host.publish(APP_UPDATE_TOPIC, updater.value),
    shutdown: () => {
      closed = true;
      clearTimeout(first);
      clearInterval(every);
    },
    handOff: (clientPID, relaunch) => {
      if (relaunch === true) {
        try {
          updater.restart();
        } catch {
        }
      }
      return updater.handOff(clientPID);
    },
  };
}
