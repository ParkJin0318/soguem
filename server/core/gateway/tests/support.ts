import type { z } from "zod";
import { UnknownOperationError, setAppTransport } from "../../../../tools/src/app/client.ts";
import { cliError, cliFailure } from "../../../../shared/protocol/cli-errors.ts";
import { CLI_PROTOCOL, type CliCall } from "../../../../shared/protocol/daemon.ts";
import type { AppHost } from "../../host/host.ts";
import { gatewayOn, type Gateway } from "../gateway.ts";
import { GATEWAY_NAMESPACES } from "../module.ts";

export interface InProcessGateway {
  readonly calls: { operation: string; args: unknown; call: CliCall }[];
  restore(): void;
}

interface Registered {
  schema: z.ZodType<unknown>;
  handler: (args: unknown, call: CliCall) => unknown;
}

export function inProcessGateway(
  options: { namespaces?: readonly ((gateway: Gateway, host: AppHost) => void)[]; host?: Partial<AppHost> } = {},
): InProcessGateway {
  const table = new Map<string, Registered>();
  const gateway = gatewayOn({
    cli: (name, schema, handler) => {
      if (table.has(name)) throw new Error(`이미 등록된 연산입니다: ${name}`);
      table.set(name, { schema: schema as z.ZodType<unknown>, handler: handler as Registered["handler"] });
    },
  });
  for (const register of options.namespaces ?? GATEWAY_NAMESPACES) register(gateway, (options.host ?? {}) as AppHost);

  const calls: InProcessGateway["calls"] = [];
  setAppTransport(async (operation, args, call) => {
    calls.push({ operation, args, call });
    const found = table.get(operation);
    if (found === undefined) throw new UnknownOperationError(operation, CLI_PROTOCOL);
    const wire = JSON.parse(JSON.stringify(args)) as unknown;
    const parsed = found.schema.safeParse(wire);
    if (!parsed.success) {
      const paths = [...new Set(parsed.error.issues.map((issue) => issue.path.join(".")).filter((path) => path !== ""))];
      throw cliError(cliFailure(new Error(`잘못된 인자입니다 (cli:${operation})${paths.length === 0 ? "" : `: ${paths.join(", ")}`}`)));
    }
    try {
      const value = await found.handler(parsed.data, call);
      return JSON.parse(JSON.stringify(value ?? null)) as unknown;
    } catch (error) {
      throw cliError(cliFailure(error));
    }
  });
  return { calls, restore: () => setAppTransport(undefined) };
}
