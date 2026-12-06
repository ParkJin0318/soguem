import { t } from "../i18n.ts";

export const BACKGROUND_TASK_STATES = ["running", "completed", "failed", "stopped"] as const;
export type BackgroundTaskState = (typeof BACKGROUND_TASK_STATES)[number];

export interface BackgroundTask {
  id: string;
  title: string;
  state: BackgroundTaskState;
  backgrounded: boolean;
  startedAt: number;
  finishedAt?: number;
  toolUseID?: string;
  outputFile?: string;
  summary?: string;
}

export interface BackgroundTaskUpdate {
  id: string;
  title?: string;
  state?: BackgroundTaskState;
  backgrounded?: boolean;
  toolUseID?: string;
  outputFile?: string;
  summary?: string;
}

const KEPT = 50;

export function applyBackgroundUpdate(tasks: readonly BackgroundTask[], update: BackgroundTaskUpdate, at: number): readonly BackgroundTask[] {
  const index = tasks.findIndex((task) => task.id === update.id);
  if (index === -1) {
    if (update.title === undefined) return tasks;
    const state = update.state ?? "running";
    const task: BackgroundTask = {
      id: update.id, title: update.title, state, backgrounded: update.backgrounded ?? true, startedAt: at,
      ...(state !== "running" ? { finishedAt: at } : {}),
      ...(update.toolUseID !== undefined ? { toolUseID: update.toolUseID } : {}),
      ...(update.outputFile !== undefined ? { outputFile: update.outputFile } : {}),
      ...(update.summary !== undefined ? { summary: update.summary } : {}),
    };
    const next = [...tasks, task];
    while (next.length > KEPT) {
      const done = next.findIndex((candidate) => candidate.state !== "running");
      next.splice(done === -1 ? 0 : done, 1);
    }
    return next;
  }
  const previous = tasks[index]!;
  const state = previous.state !== "running" ? previous.state : update.state ?? previous.state;
  const task: BackgroundTask = {
    ...previous, state,
    ...(update.title !== undefined ? { title: update.title } : {}),
    ...(update.backgrounded !== undefined ? { backgrounded: update.backgrounded } : {}),
    ...(update.toolUseID !== undefined ? { toolUseID: update.toolUseID } : {}),
    ...(update.outputFile !== undefined ? { outputFile: update.outputFile } : {}),
    ...(update.summary !== undefined ? { summary: update.summary } : {}),
    ...(state !== "running" && previous.finishedAt === undefined ? { finishedAt: at } : {}),
  };
  if (JSON.stringify(task) === JSON.stringify(previous)) return tasks;
  const next = [...tasks];
  next[index] = task;
  return next;
}

const FINISHED_SHOWN_MS = 10 * 60_000;

export function shownBackgroundTasks(tasks: readonly BackgroundTask[], now: number): BackgroundTask[] {
  const shown = tasks.filter((task) => task.backgrounded && (task.state === "running" || now - (task.finishedAt ?? now) < FINISHED_SHOWN_MS));
  return [...shown.filter((task) => task.state === "running"), ...shown.filter((task) => task.state !== "running").reverse()];
}

export function backgroundHeadline(tasks: readonly BackgroundTask[]): string {
  const running = tasks.filter((task) => task.state === "running");
  if (running.length === 1) return running[0]!.title;
  if (running.length > 1) return t("{runningCount, plural, one {# background task} other {# background tasks}} running", { runningCount: running.length });
  const failed = tasks.filter((task) => task.state === "failed").length;
  return failed > 0
    ? t("{tasksCount, plural, one {# background task} other {# background tasks}} finished · {failed} failed", { tasksCount: tasks.length, failed })
    : t("{tasksCount, plural, one {# background task} other {# background tasks}} finished", { tasksCount: tasks.length });
}

export function stopBackgroundPrompt(task: Pick<BackgroundTask, "id" | "title">): string {
  const id = task.id.startsWith("tool:") ? "" : ` (task id ${task.id})`;
  return `Stop the background task you started earlier: \`${task.title}\`${id}. Use your own tool for stopping background tasks or shells, do not start anything new, and reply with one short line once it has stopped.`;
}

export function stopBackgroundDisplay(title: string): string {
  return t("Please stop the background task · {title}", { title });
}

const STOP_PROMPT = /^Stop the background task you started earlier: `([\s\S]*?)`(?: \(task id [^)\n]*\))?\. Use your own tool for stopping /;

export function stopBackgroundPromptDisplay(text: string): string | undefined {
  const match = STOP_PROMPT.exec(text);
  return match === null ? undefined : stopBackgroundDisplay(match[1]!);
}

export function backgroundStateLabel(state: BackgroundTaskState): string {
  switch (state) {
    case "running": return t("Running");
    case "completed": return t("Finished");
    case "failed": return t("Failed");
    case "stopped": return t("Stopped");
  }
}
