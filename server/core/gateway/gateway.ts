import type { z } from "zod";
import type { CliCall } from "../../../shared/protocol/daemon.ts";
import { DryRunAbort } from "../../../shared/protocol/cli-errors.ts";
import { withCall } from "../data/integrations/core/call.ts";

export interface Gateway {
  op<A, R>(name: string, schema: z.ZodType<A>, handler: (args: A, call: CliCall) => R | Promise<R>): void;
}

export interface GatewayHost {
  cli<A, R>(name: string, schema: z.ZodType<A>, handler: (args: A, call: CliCall) => R | Promise<R>): void;
}

export function gatewayOn(host: GatewayHost): Gateway {
  return {
    op: (name, schema, handler) => host.cli(name, schema, (args, call) =>
      withCall(call, () => handler(args, call))),
  };
}

export function confirmOrPreview(confirm: boolean | undefined, action: string, preview?: string): void {
  if (confirm === true) return;
  const lines = [`dry-run: ${action}`];
  if (preview) lines.push("", preview);
  lines.push("", "실제로 실행하려면 --confirm 을 붙이세요.");
  throw new DryRunAbort(lines.join("\n"));
}
