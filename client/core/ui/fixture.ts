import type { ServerMessage } from "../../../shared/protocol/daemon.ts";
import type { CoreClient } from "../data/client.ts";
import { forceScheme } from "../designsystem/theme/theme.ts";

export function fixtureScene(fallback: string): string {
  const [, , , scene = fallback, scheme] = location.hash.split("/");
  forceScheme(scheme);
  return scene;
}

export interface ClaimedTopics {
  state(topic: string, value: unknown): void;
  receive(message: ServerMessage): void;
}

const FIXTURE_REVISION_FLOOR = 2_000_000;

export function claimTopics(client: CoreClient, owns: (topic: string) => boolean, floor = FIXTURE_REVISION_FLOOR): ClaimedTopics {
  const receive = client.receive.bind(client);
  let rev = floor;
  client.receive = (message: ServerMessage) => {
    if (message.type === "state" && owns(message.topic) && message.rev < floor) return;
    receive(message);
  };
  client.resetRevisions = () => undefined;
  return {
    state: (topic, value) => receive({ type: "state", topic, rev: (rev += 1), value }),
    receive,
  };
}

export function later<T>(value: T, ms = 120): Promise<T> {
  return new Promise((resolve) => setTimeout(() => resolve(value), ms));
}
