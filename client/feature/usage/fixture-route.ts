export function usageFixtureRequested(): boolean {
  return location.hash.startsWith("#/usage/fixture");
}
