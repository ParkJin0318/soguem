export function gitFixtureRequested(): boolean {
  return location.hash.startsWith("#/git/fixture");
}
