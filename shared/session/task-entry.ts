import type { ConversationModel } from "./conversation-model.ts";
import { t } from "../i18n.ts";

const TASK_STATUSES = ["pending", "in_progress", "completed"] as const;
export type TaskStatus = (typeof TASK_STATUSES)[number];

export interface TaskEntry {
  id: string;
  subject: string;
  status: TaskStatus;
  activeForm?: string;
}

export function taskStatus(raw: string): TaskStatus | undefined {
  return (TASK_STATUSES as readonly string[]).includes(raw) ? (raw as TaskStatus) : undefined;
}

export function taskProgressLabel(model: ConversationModel): string | undefined {
  if (model.tasks.length === 0) return undefined;
  const done = model.tasks.filter((task) => task.status === "completed").length;
  return t("{done}/{tasksCount} done", { done, tasksCount: model.tasks.length });
}
