import { createContext, useContext, useMemo, useState, type ReactNode } from "react";
import { ONBOARDING_INTENTS } from "../../../shared/protocol/onboarding.ts";
import { useIntent } from "../../core/data/hooks.ts";

export interface OnboardingStarter {
  start(): Promise<void>;
  pending: boolean;
  starting: boolean;
}

const StartContext = createContext<OnboardingStarter | null>(null);

export function useStarterValue(): OnboardingStarter {
  const intent = useIntent(ONBOARDING_INTENTS.start, ONBOARDING_INTENTS.start);
  const [starting, setStarting] = useState(false);
  const { run, pending } = intent;
  return useMemo(() => ({
    start: async () => {
      await run({});
      setStarting(true);
    },
    pending,
    starting,
  }), [run, pending, starting]);
}

export function StarterProvider(props: { value: OnboardingStarter; children: ReactNode }) {
  return <StartContext.Provider value={props.value}>{props.children}</StartContext.Provider>;
}

export function useStarter(): OnboardingStarter {
  const value = useContext(StartContext);
  if (value === null) throw new Error("온보딩의 [시작]은 StarterProvider 안에서 쓴다");
  return value;
}
