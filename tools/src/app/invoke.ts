import { bindArgs, passArgs, type CommandDef, type Ctx, type Flags } from "../core/command.ts";
import { GLOBAL_FLAGS } from "../core/globals.ts";
import type { CliIO } from "../core/io.ts";
import { DEFAULT_OUTPUT, resolveFormat, type OutputOptions } from "../core/output.ts";
import { withCallScope } from "./call-scope.ts";
import type { AppTransport } from "./client.ts";

export interface InvokeScope {
  cwd?: string;
  transport?: AppTransport;
}

export async function invoke(cmd: CommandDef, argv: string[], depth: number, where: string, io: CliIO, scope: InvokeScope = {}): Promise<number> {
  const names = where.split(" ");
  const bound = cmd.passthrough
    ? { ...passArgs(argv, names, GLOBAL_FLAGS), depth: 0 }
    : { ...bindArgs(cmd, argv, GLOBAL_FLAGS, where), depth };
  const { positional, flags } = bound;

  const ctx: Ctx = {
    positional: positional.slice(bound.depth),
    flags,
    out: outputOptions(flags, cmd, io),
    confirm: flags.bool("confirm"),
    dryRun: flags.bool("dry-run"),
    io,
  };
  await withCallScope(
    {
      io, quiet: ctx.out.quiet, cwd: scope.cwd ?? process.cwd(),
      ...(scope.transport !== undefined ? { transport: scope.transport } : {}),
    },
    () => cmd.run(ctx),
  );
  return ctx.exitCode ?? 0;
}

function outputOptions(flags: Flags, cmd: CommandDef, io: CliIO): OutputOptions {
  const format = resolveFormat(flags.str("format"), cmd);
  const spoolDisabled = flags.has("spool") && !flags.bool("spool", true);
  return {
    format,
    fields: flags.list("fields"),
    limit: flags.num("limit"),
    spoolThreshold: spoolDisabled ? 0 : (flags.num("spool-threshold") ?? DEFAULT_OUTPUT.spoolThreshold),
    quiet: flags.bool("quiet"),
    io,
  };
}
