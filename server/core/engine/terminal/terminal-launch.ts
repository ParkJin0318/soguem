import { readdirSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { expandTilde } from "../../data/home-path.ts";
import { type TerminalLaunchTarget } from "../../../../shared/session/launch-target.ts";

function nameCollator(): Intl.Collator {
  const posix = process.env.LC_ALL || process.env.LC_COLLATE || process.env.LANG || "";
  const tag = posix.split(".")[0]!.replace("_", "-");
  try {
    return new Intl.Collator(/^[A-Za-z]{2,3}(-[A-Za-z]{2})?$/.test(tag) ? tag : undefined, { numeric: true });
  } catch {
    return new Intl.Collator(undefined, { numeric: true });
  }
}

function directoryExists(path: string): boolean {
  try {
    return statSync(path).isDirectory();
  } catch {
    return false;
  }
}

export const TerminalLaunchTargets = {
  workspaceRoot(soguemRepoPath: string, home: string = homedir(), isDirectory: (path: string) => boolean = directoryExists): string {
    const expanded = expandTilde(soguemRepoPath);
    if (expanded !== "") {
      const parent = dirname(resolve(expanded));
      if (parent !== "/") return parent;
    }
    const github = join(home, "Documents/GitHub");
    return isDirectory(github) ? github : home;
  },

  workspaceTargets(
    root: string,
    contents: (path: string) => string[] = (path) => {
      try {
        return readdirSync(path);
      } catch {
        return [];
      }
    },
    isDirectory: (path: string) => boolean = directoryExists,
  ): TerminalLaunchTarget[] {
    const nameOrder = nameCollator();
    return contents(root)
      .filter((name) => !name.startsWith("."))
      .sort((a, b) => nameOrder.compare(a, b))
      .map((name) => ({ name, path: join(root, name) }))
      .filter((entry) => isDirectory(entry.path))
      .map((entry) => ({ kind: "repo" as const, label: entry.name, directory: entry.path }));
  },
} as const;

export const TerminalShellPlanner = {
  loginShell(passwdShell: string | undefined, environmentShell: string | undefined): string {
    if (passwdShell !== undefined && passwdShell !== "") return passwdShell;
    if (environmentShell !== undefined && environmentShell !== "") return environmentShell;
    return "/bin/zsh";
  },

  augmentedPATH(current: string | undefined, home: string): string {
    const path = current ?? "";
    const prepend = [`${home}/.local/bin`, "/opt/homebrew/bin", "/usr/local/bin"]
      .filter((dir) => !path.includes(dir));
    return [...prepend, ...(path === "" ? [] : [path])].join(":");
  },

  environment(input: {
    base: readonly string[];
    inherited: Readonly<Record<string, string | undefined>>;
    home: string;
    shell: string;
    extra?: Readonly<Record<string, string>>;
  }): string[] {
    const byKey = new Map<string, string>();
    for (const entry of input.base) {
      const eq = entry.indexOf("=");
      if (eq < 0) continue;
      byKey.set(entry.slice(0, eq), entry.slice(eq + 1));
    }
    for (const key of ["USER", "LOGNAME", "TMPDIR", "LANG"]) {
      const value = input.inherited[key];
      if (value !== undefined && value !== "") byKey.set(key, value);
    }
    byKey.set("HOME", input.home);
    byKey.set("SHELL", input.shell);
    byKey.set("PATH", TerminalShellPlanner.augmentedPATH(input.inherited.PATH, input.home));
    if ((byKey.get("LANG") ?? "") === "") byKey.set("LANG", "en_US.UTF-8");
    byKey.set("TERM_PROGRAM", "soguem");
    for (const [key, value] of Object.entries(input.extra ?? {})) byKey.set(key, value);
    return [...byKey].map(([key, value]) => `${key}=${value}`).sort();
  },
} as const;
