import { useEffect, useState } from "react";
import { t } from "../../../shared/i18n.ts";
import { Text } from "../designsystem/ui/index.ts";
import { useSessionIntent } from "./use-session.ts";

export function BackgroundOutput(props: { sessionID: string; taskID: string }) {
  const intent = useSessionIntent();
  const [output, setOutput] = useState<{ text: string; truncated: boolean } | null>(null);

  useEffect(() => {
    let cancelled = false;
    setOutput(null);
    intent("session.backgroundOutput", { id: props.sessionID, taskID: props.taskID }).then(
      (reply) => { if (!cancelled) setOutput({ text: reply.text, truncated: reply.truncated === true }); },
      () => { if (!cancelled) setOutput({ text: "", truncated: false }); },
    );
    return () => { cancelled = true; };
  }, [intent, props.sessionID, props.taskID]);

  return (
    <>
      {output?.truncated === true && (
        <Text as="div" type="supporting" color="tertiary" className="ss-background-cut">{t("The beginning was cut off. Only the end of the output is shown.")}</Text>
      )}
      <pre className="ss-background-output selectable">
        {output === null ? t("Reading output…") : output.text.trim() === "" ? t("No output yet.") : output.text}
      </pre>
    </>
  );
}
