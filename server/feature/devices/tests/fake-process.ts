import type { SpawnHelper, SpawnedHelper } from "../backend.ts";

export class FakeProcess implements SpawnedHelper {
  readonly stdout: ReadableStream<Uint8Array>;
  readonly stderr: ReadableStream<Uint8Array>;
  readonly exited: Promise<number>;
  readonly written: string[] = [];
  readonly signals: (string | undefined)[] = [];
  onWrite: ((text: string) => void) | undefined;
  private out!: ReadableStreamDefaultController<Uint8Array>;
  private err!: ReadableStreamDefaultController<Uint8Array>;
  private finish!: (code: number) => void;
  private done = false;

  constructor(readonly command: string[]) {
    this.stdout = new ReadableStream({ start: (controller) => { this.out = controller; } });
    this.stderr = new ReadableStream({ start: (controller) => { this.err = controller; } });
    this.exited = new Promise((resolve) => { this.finish = resolve; });
  }

  emit(data: string | Uint8Array): void {
    if (!this.done) this.out.enqueue(typeof data === "string" ? new TextEncoder().encode(data) : data);
  }

  error(text: string): void {
    if (!this.done) this.err.enqueue(new TextEncoder().encode(text));
  }

  end(code = 0): void {
    if (this.done) return;
    this.done = true;
    this.out.close();
    this.err.close();
    this.finish(code);
  }

  get ended(): boolean {
    return this.done;
  }

  write(text: string): void {
    this.written.push(text);
    this.onWrite?.(text);
  }

  onKill: ((signal: string | undefined) => void) | undefined;

  kill(signal?: NodeJS.Signals): void {
    this.signals.push(signal);
    this.onKill?.(signal);
    this.end(143);
  }
}

export function fakeSpawn(make?: (process: FakeProcess) => void): { spawn: SpawnHelper; spawned: FakeProcess[] } {
  const spawned: FakeProcess[] = [];
  return {
    spawned,
    spawn: (command) => {
      const process = new FakeProcess(command);
      spawned.push(process);
      make?.(process);
      return process;
    },
  };
}

export function shellResponder(process: FakeProcess, answer: (command: string) => { output?: string; code?: number } | undefined): string[] {
  const commands: string[] = [];
  process.onWrite = (text) => {
    const match = /^(.*) 2>&1; echo "(__soguem_\w+) (\d+) \$\?"\n$/s.exec(text);
    if (match === null) return;
    commands.push(match[1]!);
    const reply = answer(match[1]!);
    if (reply === undefined) return;
    queueMicrotask(() => process.emit(`${reply.output === undefined || reply.output === "" ? "" : `${reply.output}\n`}${match[2]} ${match[3]} ${reply.code ?? 0}\n`));
  };
  return commands;
}
