export function pluginsFixtureRequested(): boolean {
  return location.hash.startsWith("#/plugins/fixture");
}
