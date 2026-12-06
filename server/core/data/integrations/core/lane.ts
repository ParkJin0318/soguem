import { WtError } from "../../../../../shared/protocol/cli-errors.ts";
import { progress } from "./call.ts";

export class Lane {
  private running = 0;
  private readonly waiting: (() => void)[] = [];

  constructor(readonly label: string, readonly limit = 1) {}

  async run<T>(work: () => Promise<T>, signal?: AbortSignal): Promise<T> {
    await this.enter(signal);
    try {
      return await work();
    } finally {
      this.leave();
    }
  }

  get load(): { running: number; waiting: number } {
    return { running: this.running, waiting: this.waiting.length };
  }

  private enter(signal: AbortSignal | undefined): Promise<void> {
    if (signal?.aborted === true) return Promise.reject(new WtError(`${this.label}: 차례를 기다리기 전에 끊겼습니다.`));
    if (this.running < this.limit && this.waiting.length === 0) {
      this.running += 1;
      return Promise.resolve();
    }
    progress(`${this.label}: 앞선 ${this.running + this.waiting.length}건이 끝나기를 기다립니다`);
    return new Promise((resolve, reject) => {
      const go = (): void => {
        signal?.removeEventListener("abort", quit);
        this.running += 1;
        resolve();
      };
      const quit = (): void => {
        const at = this.waiting.indexOf(go);
        if (at >= 0) this.waiting.splice(at, 1);
        reject(new WtError(`${this.label}: 차례를 기다리다 끊겼습니다.`));
      };
      this.waiting.push(go);
      signal?.addEventListener("abort", quit, { once: true });
    });
  }

  private leave(): void {
    this.running -= 1;
    this.waiting.shift()?.();
  }
}
