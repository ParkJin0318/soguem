import { useCallback, useMemo, useRef, useState } from "react";
import type { IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import {
  ONBOARDING_DRAFT_TOPIC, ONBOARDING_INTENTS, type OnboardingChecklistRow, type OnboardingDraftValue,
} from "../../../shared/protocol/onboarding.ts";
import { useCore, useTopic } from "../../core/data/hooks.ts";
import { errorMessage } from "../../../shared/strings.ts";

export type DraftPatch = Partial<Omit<IntegrationSettings, "id">>;

export interface Draft {
  draft: IntegrationSettings | undefined;
  checklist: readonly OnboardingChecklistRow[];
  change(patch: DraftPatch): void;
  error: string | undefined;
}

const NO_ROWS: readonly OnboardingChecklistRow[] = [];

export function useDraft(): Draft {
  const client = useCore();
  const topic = useTopic<OnboardingDraftValue>(ONBOARDING_DRAFT_TOPIC);
  const server = topic?.draft;
  const [pending, setPending] = useState<readonly { id: number; patch: DraftPatch }[]>([]);
  const [error, setError] = useState<string>();
  const next = useRef(0);

  const change = useCallback((patch: DraftPatch) => {
    next.current += 1;
    const id = next.current;
    setPending((current) => [...current, { id, patch }]);
    setError(undefined);
    client.intent(ONBOARDING_INTENTS.patch, { patch }).then(
      () => setPending((current) => current.filter((entry) => entry.id !== id)),
      (reason: unknown) => {
        setPending((current) => current.filter((entry) => entry.id !== id));
        setError(errorMessage(reason));
      },
    );
  }, [client]);

  const draft = useMemo(
    () => (server === undefined ? undefined : pending.reduce<IntegrationSettings>((value, entry) => ({ ...value, ...entry.patch }), server)),
    [server, pending],
  );
  return { draft, checklist: topic?.checklist ?? NO_ROWS, change, error };
}
