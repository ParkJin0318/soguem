const TERMINAL_LAUNCH_TARGET_KINDS = ["home", "repo", "worktree"] as const;

export type TerminalLaunchTargetKind = (typeof TERMINAL_LAUNCH_TARGET_KINDS)[number];

export interface TerminalLaunchTarget {
  kind: TerminalLaunchTargetKind;
  label: string;
  directory: string;
  worktreeOf?: string;
}
