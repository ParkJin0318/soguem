const INITIAL_HASH = location.hash;

export function onboardingFixtureRequested(): boolean {
  return INITIAL_HASH.startsWith("#/onboarding/fixture");
}

export function onboardingFixtureScene(): { scene: string; scheme: string | undefined } {
  const [, , , scene = "fresh", scheme] = INITIAL_HASH.split("/");
  return { scene, scheme };
}

export type OnboardingStage = "welcome" | "style" | "setup";

export function onboardingFixtureStage(): OnboardingStage | undefined {
  if (!onboardingFixtureRequested()) return undefined;
  const { scene } = onboardingFixtureScene();
  return scene === "welcome" || scene === "style" ? scene : "setup";
}
