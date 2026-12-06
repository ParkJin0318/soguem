import { LineBuffer } from "../../../shared/line-buffer.ts";

export interface CliIO {
  stdout(text: string): void;
  stderr(text: string): void;
  stdin(): Promise<string>;
  readonly interactive: boolean;
  stdinLines?(): AsyncIterable<string>;
}

export const PROCESS_IO: CliIO = {
  stdout: (text) => void process.stdout.write(text),
  stderr: (text) => void process.stderr.write(text),
  stdin: () => Bun.stdin.text(),
  stdinLines: () => stdinLines(),
  get interactive() {
    return process.stdin.isTTY === true;
  },
};

export interface MemoryIO extends CliIO {
  readonly written: { stdout: string; stderr: string };
}

export function memoryIO(input: { stdin?: string; interactive?: boolean } = {}): MemoryIO {
  const written = { stdout: "", stderr: "" };
  return {
    written,
    stdout: (text) => void (written.stdout += text),
    stderr: (text) => void (written.stderr += text),
    stdin: async () => input.stdin ?? "",
    interactive: input.interactive ?? false,
  };
}

async function* stdinLines(): AsyncGenerator<string> {
  const lines = new LineBuffer();
  for await (const chunk of Bun.stdin.stream()) yield* lines.push(chunk);
  const rest = lines.rest();
  if (rest !== "") yield rest;
}
