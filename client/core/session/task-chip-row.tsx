import { Card } from "../designsystem/ui/index.ts";
import { memo, useContext, useMemo, useState } from "react";
import { Sparkles } from "lucide-react";
import type { ToolCall } from "../../../shared/session/conversation-model.ts";
import { spawnedTask, spawnedTaskID } from "../../../shared/session/spawn-task.ts";
import { t } from "../../../shared/i18n.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { Button, Spinner } from "../designsystem/index.ts";
import { TurnBoxContext } from "./wrap-up-row.tsx";

export const TaskChipRow = memo(function TaskChipRow(props: { call: ToolCall }) {
  const { call } = props;
  const task = useMemo(() => spawnedTask(call.input), [call.input]);
  const taskID = spawnedTaskID(call.result);
  const actions = useContext(TurnBoxContext);
  const [state, setState] = useState<"idle" | "starting" | "started" | "hidden">("idle");
  const [error, setError] = useState<string | null>(null);
  if (call.state === "composing") return <div className="ss-genui-status"><Spinner size={12} /><span>{t("Preparing the task…")}</span></div>;
  if (task === undefined || state === "hidden") return null;
  const dismissed = taskID !== undefined && actions?.dismissedTasks.has(taskID) === true;
  const start = () => {
    if (taskID === undefined || actions === undefined) return;
    setState("starting");
    setError(null);
    actions.startTask(taskID, task).then(() => setState("started"), (failure: unknown) => {
      setState("idle");
      setError(errorMessage(failure));
    });
  };
  return (
    <Card className="ss-task-chip" padding={3} data-dismissed={dismissed || undefined}>
      <span className="ss-task-chip-icon"><Sparkles size={16} /></span>
      <div className="ss-task-chip-text">
        <span className="ss-task-chip-title">{task.title}</span>
        {task.tldr !== undefined && <span className="caption selectable">{task.tldr}</span>}
        {error !== null && <span className="caption ss-task-chip-error selectable">{error}</span>}
      </div>
      {dismissed ? <span className="caption">{t("The session withdrew it")}</span>
        : state === "started" ? <span className="caption">{t("Started in a new session")}</span>
          : (
            <>
              <Button variant="ghost" onClick={() => setState("hidden")}>{t("Hide")}</Button>
              <Button pending={state === "starting"} disabled={taskID === undefined || actions === undefined} onClick={start}>{t("Start in a new session")}</Button>
            </>
          )}
    </Card>
  );
});
