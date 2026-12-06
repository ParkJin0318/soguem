import { DryRunAbort, WtError } from "../../../shared/protocol/cli-errors.ts";
import { PROCESS_IO, type CliIO } from "./io.ts";

export {
  ApiError, AppUnavailableError, AuthError, DryRunAbort, UsageError, WtError, redactUrl,
} from "../../../shared/protocol/cli-errors.ts";

export function reportError(err: unknown, io: CliIO = PROCESS_IO): number {
  if (err instanceof DryRunAbort) {
    io.stdout(`${err.message}\n`);
    return 0;
  }
  if (err instanceof WtError) {
    io.stderr(`error: ${err.message}\n`);
    if (err.hint) io.stderr(`hint:  ${err.hint}\n`);
    return err.exitCode;
  }
  const message = err instanceof Error ? err.stack || `${err.name}: ${err.message}` : String(err);
  io.stderr(`error: ${message}\n`);
  return 1;
}
