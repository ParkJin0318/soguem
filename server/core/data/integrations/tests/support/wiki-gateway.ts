import { afterAll, beforeAll } from "bun:test";
import type { AppHost } from "../../../../host/host.ts";
import { inProcessGateway, type InProcessGateway } from "../../../../gateway/tests/support.ts";
import { register } from "../../../../gateway/wiki.ts";

export function wikiGateway(host?: Partial<AppHost>): { readonly calls: InProcessGateway["calls"] } {
  let gateway: InProcessGateway | undefined;
  const calls: InProcessGateway["calls"] = [];
  beforeAll(() => {
    gateway = inProcessGateway({ namespaces: [register], ...(host === undefined ? {} : { host }) });
  });
  afterAll(() => gateway?.restore());
  return {
    get calls() {
      return gateway?.calls ?? calls;
    },
  };
}
