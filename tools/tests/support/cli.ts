import { parseArgv, type CommandDef, type Ctx } from "../../src/core/command.ts";
import { GLOBAL_ALIASES } from "../../src/core/globals.ts";
import { memoryIO, type MemoryIO } from "../../src/core/io.ts";
import { DEFAULT_OUTPUT } from "../../src/core/output.ts";
import { allNamespaces } from "../../src/registry.ts";
import { run } from "../../src/run.ts";

export interface Outcome {
  code: number;
  stdout: string;
  stderr: string;
}

export interface Input {
  stdin?: string;
  interactive?: boolean;
}

export async function runCli(argv: string[], input: Input = {}): Promise<Outcome> {
  const io = memoryIO(input);
  const code = await run(argv, io);
  return { code, ...io.written };
}

export function testCtx(argv: string[] = [], input: Input = {}): Ctx & { io: MemoryIO } {
  const { positional, flags } = parseArgv(argv, { ...GLOBAL_ALIASES });
  const io = memoryIO(input);
  return { positional, flags, out: { ...DEFAULT_OUTPUT, io }, confirm: flags.bool("confirm"), dryRun: flags.bool("dry-run"), io };
}

export function commandPath(cmd: CommandDef): string[] {
  for (const ns of allNamespaces()) {
    if (ns.commands.includes(cmd)) return ns.name === "" ? [cmd.name] : [ns.name, cmd.name];
  }
  throw new Error(`레지스트리에 없는 커맨드: ${cmd.name}`);
}
