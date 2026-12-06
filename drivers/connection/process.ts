import type { Subprocess } from "bun";

export interface AgentLaunchCommand {
  argv: string[];
  cwd: string;
  env: Record<string, string>;
}

export interface AgentTransportEvents {
  line(line: string): void;
  exited(code: number, stderrTail: string): void;
}

export interface AgentTransport {
  start(events: AgentTransportEvents): number | undefined;
  write(line: string): void;
  closeInput(): void;
  signal(signal: number): void;
  readonly isRunning: boolean;
}

const STDERR_TAIL = 4096;

export class AgentProcess implements AgentTransport {
  private child: Subprocess<"pipe", "pipe", "pipe"> | undefined;
  private running = false;
  private stderrTail = "";

  constructor(private readonly command: AgentLaunchCommand) {}

  get isRunning(): boolean {
    return this.running;
  }

  start(events: AgentTransportEvents): number | undefined {
    const child = Bun.spawn(this.command.argv, {
      cwd: this.command.cwd, env: this.command.env, stdin: "pipe", stdout: "pipe", stderr: "pipe",
    });
    this.child = child;
    this.running = true;
    const stdout = this.pumpLines(child.stdout, (line) => events.line(line));
    const stderr = this.pumpText(child.stderr, (text) => {
      this.stderrTail = (this.stderrTail + text).slice(-STDERR_TAIL);
    });
    void child.exited.then(async (code) => {
      await Promise.allSettled([stdout, stderr]);
      this.running = false;
      events.exited(code ?? -1, this.stderrTail);
    });
    return child.pid;
  }

  write(line: string): void {
    const child = this.child;
    if (child === undefined || !this.running) return;
    child.stdin.write(`${line}\n`);
    child.stdin.flush();
  }

  closeInput(): void {
    try {
      void this.child?.stdin.end();
    } catch {
    }
  }

  signal(signal: number): void {
    try {
      this.child?.kill(signal);
    } catch {
    }
  }

  private async pumpLines(stream: ReadableStream<Uint8Array>, onLine: (line: string) => void): Promise<void> {
    const decoder = new TextDecoder();
    let buffer = "";
    for await (const chunk of stream) {
      buffer += decoder.decode(chunk, { stream: true });
      for (;;) {
        const newline = buffer.indexOf("\n");
        if (newline < 0) break;
        const line = buffer.slice(0, newline);
        buffer = buffer.slice(newline + 1);
        if (line.trim() !== "") onLine(line);
      }
    }
    buffer += decoder.decode();
    if (buffer.trim() !== "") onLine(buffer);
  }

  private async pumpText(stream: ReadableStream<Uint8Array>, onText: (text: string) => void): Promise<void> {
    const decoder = new TextDecoder();
    for await (const chunk of stream) onText(decoder.decode(chunk, { stream: true }));
  }
}
