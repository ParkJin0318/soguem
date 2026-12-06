export const FIXTURE_MEETING_ID = "fixture-meeting";

export function fixtureRequested(): boolean {
  return location.hash.startsWith(`#/meetings/${FIXTURE_MEETING_ID}`);
}
