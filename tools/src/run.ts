import { booleansOf, parseArgv, renderCommandHelp, renderNamespaceHelp, type NamespaceDef } from "./core/command.ts";
import { reportError, UsageError } from "./core/errors.ts";
import { GLOBAL_ALIASES, GLOBAL_FLAGS } from "./core/globals.ts";
import { PROCESS_IO, type CliIO } from "./core/io.ts";
import { invoke } from "./app/invoke.ts";
import { globalHelp, NAMESPACES, TOP_LEVEL, VERSION } from "./registry.ts";

export async function run(argv: string[], io: CliIO = PROCESS_IO): Promise<number> {
  try {
    return await dispatch(argv, io);
  } catch (err) {
    return reportError(err, io);
  }
}

const TOP: NamespaceDef = { name: "", summary: "", commands: [] };

async function dispatch(argv: string[], io: CliIO): Promise<number> {
  const { positional, flags } = parseArgv(argv, GLOBAL_ALIASES, booleansOf(GLOBAL_FLAGS));

  if (flags.bool("version")) {
    io.stdout(`${VERSION}\n`);
    return 0;
  }
  if (positional.length === 0) {
    io.stdout(`${globalHelp()}\n`);
    return 0;
  }
  const help = flags.bool("help");
  const head = positional[0]!;

  const topLevel = TOP_LEVEL.find((c) => c.name === head);
  if (topLevel) {
    if (help) {
      io.stdout(`${renderCommandHelp(TOP, topLevel)}\n`);
      return 0;
    }
    return invoke(topLevel, argv, 1, head, io);
  }

  const ns = NAMESPACES.find((n) => n.name === head);
  if (!ns) {
    throw new UsageError(
      `알 수 없는 커맨드: ${head}`,
      `사용 가능: ${[...NAMESPACES.map((n) => n.name), ...TOP_LEVEL.map((c) => c.name)].join(", ")} (전체 목록은 \`soguem commands\`)`,
    );
  }

  const cmdName = positional[1];
  if (!cmdName) {
    io.stdout(`${renderNamespaceHelp(ns)}\n`);
    return 0;
  }

  const cmd = ns.commands.find((c) => c.name === cmdName);
  if (!cmd) {
    throw new UsageError(
      `${ns.name}에 없는 커맨드: ${cmdName}`,
      `사용 가능: ${ns.commands.map((c) => c.name).join(", ")}`,
    );
  }
  if (help) {
    io.stdout(`${renderCommandHelp(ns, cmd)}\n`);
    return 0;
  }
  return invoke(cmd, argv, 2, `${ns.name} ${cmd.name}`, io);
}
