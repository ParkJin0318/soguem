import { memo, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { Download, TriangleAlert } from "lucide-react";
import type { ToolCall } from "../../../../shared/session/conversation-model.ts";
import { t } from "../../../../shared/i18n.ts";
import {
  FRAME_DEFAULT_HEIGHT, generatedUIContent, openLinkURL, sendPromptText, type GeneratedUIContent,
} from "../../../../shared/session/generated-ui.ts";
import { Button, CopyButton, Dialog, IconButton, Spinner } from "../../designsystem/index.ts";
import { composerState } from "../composer-state.ts";
import { useImageSession } from "../session-image.tsx";
import { exportDocument } from "./frame-document.ts";
import { FrameDriver } from "./frame-driver.ts";
import { frameTheme } from "./theme.ts";

const PREVIEW_INTERVAL = 120;

function frameURL(): string {
  return new URL("genui-frame.html", document.baseURI).href;
}

function milestone(content: GeneratedUIContent): string {
  return `${content.cssComplete}|${content.htmlComplete}|${content.jsFunctionsComplete}|${content.jsExpressions.length}|${content.generating}`;
}

interface LinkRequest {
  id: string;
  url: string;
}

export const GeneratedUIRow = memo(function GeneratedUIRow(props: { call: ToolCall }) {
  const { call } = props;
  const content = useMemo(() => generatedUIContent(call), [call.state, call.input, call.partialInput]);
  const themeCSS = useSyncExternalStore(frameTheme.subscribe, frameTheme.snapshot);
  const sessionID = useImageSession();

  const frame = useRef<HTMLIFrameElement>(null);
  const driver = useRef<FrameDriver | null>(null);
  const [height, setHeight] = useState<number | undefined>();
  const [settled, setSettled] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const [link, setLink] = useState<LinkRequest | undefined>();
  const linkOpen = useRef(false);
  const sessionRef = useRef(sessionID);
  sessionRef.current = sessionID;

  const showsFrame = content.cssComplete && (content.html !== "" || content.htmlComplete);
  const failed = call.state === "failed";

  useEffect(() => {
    const element = frame.current;
    if (!showsFrame || element === null) return;
    const created = new FrameDriver((message) => element.contentWindow?.postMessage(message, "*"));
    driver.current = created;

    const onMessage = (event: MessageEvent): void => {
      if (event.source !== element.contentWindow) return;
      const received = created.receive(event.data);
      setSettled(created.isSettled);
      if (received === undefined) return;
      if (received.kind === "resize") {
        setHeight(received.height);
      } else if (received.kind === "error") {
        setError(received.message);
      } else if (received.name === "sendPrompt") {
        const text = sendPromptText(received.args);
        const session = sessionRef.current;
        if (text === undefined) {
          created.reply(received.id, { ok: false, error: t("text must be 1 to 4,000 characters.") });
        } else if (session === undefined) {
          created.reply(received.id, { ok: false, error: t("This conversation is read-only, so nothing can be sent.") });
        } else {
          composerState(session).inject({ draft: text });
          created.reply(received.id, { ok: true, value: { ok: true, drafted: true } });
        }
      } else if (received.name === "openLink") {
        const url = openLinkURL(received.args);
        if (url === undefined) {
          created.reply(received.id, { ok: false, error: t("Only https addresses can be opened.") });
        } else if (linkOpen.current) {
          created.reply(received.id, { ok: false, error: t("Another link confirmation is already open.") });
        } else {
          linkOpen.current = true;
          setLink({ id: received.id, url });
        }
      } else {
        created.reply(received.id, { ok: false, error: t("The host has no such function: {name}", { name: received.name }) });
      }
    };
    window.addEventListener("message", onMessage);
    return () => {
      window.removeEventListener("message", onMessage);
      driver.current = null;
    };
  }, [showsFrame]);

  const latest = useRef({ content, themeCSS });
  latest.current = { content, themeCSS };
  const sentMilestone = useRef("");
  const pending = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    if (!showsFrame) return;
    const flush = (): void => {
      pending.current = undefined;
      const current = driver.current;
      if (current === null) return;
      sentMilestone.current = milestone(latest.current.content);
      current.update(latest.current.content, latest.current.themeCSS);
      setSettled(current.isSettled);
    };
    if (milestone(content) !== sentMilestone.current || !content.generating) {
      clearTimeout(pending.current);
      flush();
    } else if (pending.current === undefined) {
      pending.current = setTimeout(flush, PREVIEW_INTERVAL);
    }
  }, [content, themeCSS, showsFrame]);
  useEffect(() => () => clearTimeout(pending.current), []);

  const answerLink = (opened: boolean): void => {
    const request = link;
    if (request === undefined) return;
    linkOpen.current = false;
    setLink(undefined);
    if (opened) {
      window.open(request.url, "_blank", "noopener,noreferrer");
      driver.current?.reply(request.id, { ok: true, value: { ok: true } });
    } else {
      driver.current?.reply(request.id, { ok: false, error: t("The user didn't open the link.") });
    }
  };

  const exported = (): string => exportDocument({
    html: content.html, css: content.css, themeCSS, jsFunctions: content.jsFunctions, jsExpressions: content.jsExpressions,
  });
  const download = (): void => {
    const url = URL.createObjectURL(new Blob([exported()], { type: "text/html" }));
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = "generated-ui.html";
    anchor.click();
    setTimeout(() => URL.revokeObjectURL(url), 10_000);
  };

  const message = content.placeholderMessages.at(-1) ?? t("Building the view…");
  return (
    <div className="ss-genui" data-generating={content.generating ? true : undefined}>
      {failed && (
        <div className="ss-genui-note" data-tone="danger">
          <TriangleAlert size={13} />
          <span className="selectable">{call.result === undefined || call.result === "" ? t("Couldn't build the view.") : call.result}</span>
        </div>
      )}
      {!failed && content.generating && (
        <div className="ss-genui-status"><Spinner size={12} /><span className="truncate">{message}</span></div>
      )}
      {!failed && !showsFrame && !content.generating && <div className="ss-genui-note">{t("Nothing to draw.")}</div>}
      {showsFrame && (
        <div className="ss-genui-stage">
          {settled && (
            <div className="ss-genui-tools">
              <CopyButton text={exported} />
              <IconButton label={t("Save as HTML file")} size="sm" onClick={download}><Download size={13} /></IconButton>
            </div>
          )}
          <iframe
            ref={frame} className="ss-genui-frame" title={t("Generated view")} src={frameURL()}
            sandbox="allow-scripts" allow="" referrerPolicy="no-referrer"
            style={{ height: height ?? content.initialHeight ?? FRAME_DEFAULT_HEIGHT }}
          />
        </div>
      )}
      {error !== undefined && (
        <div className="ss-genui-note" data-tone="warning">
          <TriangleAlert size={13} />
          <span className="selectable truncate">{t("View script error: {error}", { error })}</span>
        </div>
      )}
      <Dialog
        open={link !== undefined} onClose={() => answerLink(false)} title={t("Open this link?")}
        actions={
          <>
            <Button onClick={() => answerLink(false)}>{t("Cancel")}</Button>
            <Button variant="primary" onClick={() => answerLink(true)}>{t("Open in browser")}</Button>
          </>
        }
      >
        <div className="muted">{t("The generated view wants to open this address. Check that it doesn't carry anything you don't want to send.")}</div>
        <div className="ss-genui-link selectable">{link?.url}</div>
      </Dialog>
    </div>
  );
});
