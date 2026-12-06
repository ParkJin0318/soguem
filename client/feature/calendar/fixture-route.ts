export function calendarFixtureRequested(): boolean {
  return location.hash.startsWith("#/calendar/fixture");
}
