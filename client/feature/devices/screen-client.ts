import { decodeScreenFrame, rgbToRgba, type ScreenInput, type ScreenNotice } from "../../../shared/devices/screen.ts";

export interface ScreenClientEvents {
  notice(notice: ScreenNotice): void;
  painted(): void;
  closed(reason: string | undefined): void;
}

export class ScreenClient {
  private decoder: VideoDecoder | undefined;
  private keyed = false;
  private timestamp = 0;
  private rgba: Uint8ClampedArray | undefined;
  private painted = false;
  private disposed = false;
  private readonly context: CanvasRenderingContext2D | null;

  constructor(private readonly socket: WebSocket, private readonly canvas: HTMLCanvasElement, private readonly events: ScreenClientEvents) {
    this.context = canvas.getContext("2d", { alpha: false, desynchronized: true });
    socket.onmessage = (event) => {
      if (typeof event.data === "string") {
        try {
          events.notice(JSON.parse(event.data) as ScreenNotice);
        } catch {
        }
        return;
      }
      this.receive(new Uint8Array(event.data as ArrayBuffer));
    };
    socket.onclose = (event) => {
      if (!this.disposed) events.closed(event.reason === "" ? undefined : event.reason);
    };
  }

  send(input: ScreenInput): void {
    if (this.socket.readyState === WebSocket.OPEN) this.socket.send(JSON.stringify(input));
  }

  dispose(): void {
    this.disposed = true;
    this.socket.onmessage = null;
    this.socket.onclose = null;
    this.socket.close();
    if (this.decoder !== undefined && this.decoder.state !== "closed") this.decoder.close();
    this.decoder = undefined;
  }

  private receive(bytes: Uint8Array): void {
    const frame = decodeScreenFrame(bytes);
    if (frame === null) return;
    switch (frame.kind) {
      case "config":
        this.configure(frame.codec, frame.description);
        return;
      case "key":
      case "delta": {
        const decoder = this.decoder;
        if (decoder === undefined || decoder.state !== "configured") return;
        if (frame.kind === "key") this.keyed = true;
        if (!this.keyed) return;
        this.timestamp += 16_667;
        try {
          decoder.decode(new EncodedVideoChunk({ type: frame.kind, timestamp: this.timestamp, data: frame.data }));
        } catch {
          this.keyed = false;
        }
        return;
      }
      case "jpeg":
      case "png":
        void createImageBitmap(new Blob([frame.data as Uint8Array<ArrayBuffer>], { type: `image/${frame.kind}` })).then((bitmap) => {
          if (!this.disposed) this.draw(bitmap, bitmap.width, bitmap.height);
          bitmap.close();
        }, () => undefined);
        return;
      case "rgb": {
        this.rgba = rgbToRgba(frame.pixels, this.rgba);
        this.resize(frame.width, frame.height);
        this.context?.putImageData(new ImageData(this.rgba as Uint8ClampedArray<ArrayBuffer>, frame.width, frame.height), 0, 0);
        this.markPainted();
        return;
      }
    }
  }

  private configure(codec: string, description: Uint8Array): void {
    if (this.decoder === undefined || this.decoder.state === "closed") {
      this.decoder = new VideoDecoder({
        output: (videoFrame) => {
          if (!this.disposed) this.draw(videoFrame, videoFrame.displayWidth, videoFrame.displayHeight);
          videoFrame.close();
        },
        error: () => { this.keyed = false; },
      });
    }
    this.keyed = false;
    this.decoder.configure({ codec, description, optimizeForLatency: true, hardwareAcceleration: "prefer-hardware" });
  }

  private draw(image: CanvasImageSource, width: number, height: number): void {
    this.resize(width, height);
    this.context?.drawImage(image, 0, 0, width, height);
    this.markPainted();
  }

  private resize(width: number, height: number): void {
    if (this.canvas.width !== width) this.canvas.width = width;
    if (this.canvas.height !== height) this.canvas.height = height;
  }

  private markPainted(): void {
    if (this.painted) return;
    this.painted = true;
    this.events.painted();
  }
}
