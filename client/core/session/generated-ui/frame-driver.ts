import {
  clampFrameHeight, previewBody, previewStyles, type GeneratedUIContent,
} from "../../../../shared/session/generated-ui.ts";
import { t } from "../../../../shared/i18n.ts";
import { FRAME_MESSAGE, finalDocument, previewCSS, previewDocument } from "./frame-document.ts";

export type FrameStage = "none" | "preview" | "final";

export type FrameEvent =
  | { kind: "resize"; height: number }
  | { kind: "call"; id: string; name: string; args: unknown }
  | { kind: "error"; message: string };

export class FrameDriver {
  private loaderReady = false;
  private stage: FrameStage = "none";
  private runtimeReady = false;
  private lastPreview = "";
  private functionsRun = false;
  private expressionsRun = 0;
  private content: GeneratedUIContent | undefined;
  private themeCSS = "";
  private themeInDocument = "";

  constructor(private readonly post: (message: Record<string, unknown>) => void) {}

  get currentStage(): FrameStage {
    return this.stage;
  }

  get isSettled(): boolean {
    const content = this.content;
    return content !== undefined && !content.generating && this.stage === "final" && this.runtimeReady
      && this.functionsRun && this.expressionsRun >= content.jsExpressions.length;
  }

  update(content: GeneratedUIContent, themeCSS: string): void {
    this.content = content;
    this.themeCSS = themeCSS;
    this.sync();
  }

  receive(data: unknown): FrameEvent | undefined {
    if (typeof data !== "object" || data === null) return undefined;
    const message = data as { type?: unknown; kind?: unknown; height?: unknown; id?: unknown; name?: unknown; args?: unknown; message?: unknown };
    switch (message.type) {
      case FRAME_MESSAGE.loader:
        this.loaderReady = true;
        this.stage = "none";
        this.runtimeReady = false;
        this.lastPreview = "";
        this.functionsRun = false;
        this.expressionsRun = 0;
        this.themeInDocument = "";
        this.sync();
        return undefined;
      case FRAME_MESSAGE.ready:
        if (message.kind !== this.stage) return undefined;
        this.runtimeReady = true;
        this.sync();
        return undefined;
      case FRAME_MESSAGE.resize: {
        const height = clampFrameHeight(message.height);
        return height === undefined ? undefined : { kind: "resize", height };
      }
      case FRAME_MESSAGE.call:
        if (typeof message.id !== "string" || typeof message.name !== "string") return undefined;
        return { kind: "call", id: message.id, name: message.name, args: message.args };
      case FRAME_MESSAGE.error:
        return { kind: "error", message: typeof message.message === "string" ? message.message.slice(0, 500) : t("Script error") };
      default:
        return undefined;
    }
  }

  reply(id: string, result: { ok: true; value: unknown } | { ok: false; error: string }): void {
    this.post({ type: FRAME_MESSAGE.reply, id, ...result });
  }

  private write(stage: Exclude<FrameStage, "none">, html: string): void {
    this.stage = stage;
    this.runtimeReady = false;
    this.themeInDocument = this.themeCSS;
    this.post({ type: FRAME_MESSAGE.document, html });
  }

  private sync(): void {
    const content = this.content;
    if (content === undefined || !this.loaderReady) return;

    if (!content.htmlComplete) {
      if (!content.cssComplete) return;
      if (this.stage === "none") {
        this.write("preview", previewDocument(this.themeCSS));
        return;
      }
      if (this.stage !== "preview" || !this.runtimeReady) return;
      this.syncTheme();
      const css = previewCSS(content.css, previewStyles(content.html));
      const body = previewBody(content.html);
      const key = `${css.length}:${body.length}:${body.slice(-64)}`;
      if (key === this.lastPreview) return;
      this.lastPreview = key;
      this.post({ type: FRAME_MESSAGE.preview, css, body });
      return;
    }

    if (this.stage !== "final") {
      this.functionsRun = false;
      this.expressionsRun = 0;
      this.write("final", finalDocument({ html: content.html, css: content.css, themeCSS: this.themeCSS }));
      return;
    }
    if (!this.runtimeReady) return;
    this.syncTheme();
    if (!this.functionsRun) {
      if (!content.jsFunctionsComplete) return;
      this.functionsRun = true;
      if (content.jsFunctions !== "") this.post({ type: FRAME_MESSAGE.run, code: content.jsFunctions });
    }
    while (this.expressionsRun < content.jsExpressions.length) {
      const code = content.jsExpressions[this.expressionsRun]!;
      this.expressionsRun += 1;
      this.post({ type: FRAME_MESSAGE.run, code });
    }
  }

  private syncTheme(): void {
    if (this.themeCSS === this.themeInDocument) return;
    this.themeInDocument = this.themeCSS;
    this.post({ type: FRAME_MESSAGE.theme, css: this.themeCSS });
  }
}
