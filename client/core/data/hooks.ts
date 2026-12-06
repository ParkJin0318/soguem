import { useCore as useSharedCore } from "./host.tsx";
import type { CoreClient } from "./client.ts";

export {
  useConnectionStatus, useCoreEvent, useIntent, useLiveSearch, useQuery, useTopic, type LiveSearchState, type QueryState,
} from "./host.tsx";

export function useCore(): CoreClient {
  return useSharedCore() as CoreClient;
}
