import { useEffect, useState } from "react";
import type { SessionTranscript } from "../../../shared/protocol/sessions.ts";
import type { SessionSearchHit } from "../../../shared/session/history.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, Empty, Spinner } from "../../core/designsystem/index.ts";
import { Transcript } from "../../core/session/transcript.tsx";
import { useSessionIntent } from "../../core/session/use-session.ts";
import "../../core/session/sessions.css";

type Reading = { kind: "loading" } | { kind: "ready"; transcript: SessionTranscript } | { kind: "failed"; reason: string };

export function PastTranscript(props: { hit: SessionSearchHit; active: boolean; onResume?: (() => void) | undefined }) {
  const { hit } = props;
  const intent = useSessionIntent();
  const [reading, setReading] = useState<Reading>({ kind: "loading" });
  const [slow, setSlow] = useState(false);

  useEffect(() => {
    if (hit.cwd === undefined) return;
    let cancelled = false;
    setReading({ kind: "loading" });
    setSlow(false);
    const timer = setTimeout(() => { if (!cancelled) setSlow(true); }, 500);
    intent("sessions.transcript", {
      sessionID: hit.sessionID, cwd: hit.cwd, ...(hit.agent !== undefined ? { agent: hit.agent } : {}),
    }).then(
      (transcript) => { if (!cancelled) setReading({ kind: "ready", transcript }); },
      (error: unknown) => { if (!cancelled) setReading({ kind: "failed", reason: error instanceof Error ? error.message : String(error) }); },
    );
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [intent, hit.sessionID, hit.cwd]);

  const resume = props.onResume !== undefined && <Button variant="primary" size="sm" onClick={props.onResume}>{t("Continue")}</Button>;
  if (hit.cwd === undefined) {
    return <div className="ss-conversation"><Empty title={t("Can't read the conversation.")} hint={t("The folder this session ran in is unknown.")} /></div>;
  }
  if (reading.kind === "failed") {
    return (
      <div className="ss-conversation">
        <Empty
          title={t("Couldn't read the past conversation.")}
          hint={t("{reason} If you continue it, the agent loads the conversation again.", { reason: reading.reason })}
        >{resume}</Empty>
      </div>
    );
  }
  if (reading.kind === "loading") {
    return <div className="ss-conversation"><div className="empty" role="status">{slow && <><Spinner /><span>{t("Reading the past conversation…")}</span></>}</div></div>;
  }
  const { head, items } = reading.transcript;
  return (
    <div className="ss-conversation">
      <Transcript head={head} items={items} loaded place={hit.directoryLabel} active={props.active} findable ended scrollKey={`past:${hit.sessionID}`} />
    </div>
  );
}
