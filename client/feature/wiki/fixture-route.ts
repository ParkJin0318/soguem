export function wikiFixtureRequested(): boolean {
  return location.hash.startsWith("#/wiki/fixture");
}
