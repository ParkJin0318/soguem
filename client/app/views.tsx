import { useCallback, type ReactNode } from "react";
import { MeetingsView } from "../feature/meetings/index.tsx";
import { useNavFocus } from "../core/ui/nav.ts";
import type { SectionID } from "../core/ui/sections.ts";
import { CalendarView } from "../feature/calendar/index.tsx";
import { addons } from "./addons.ts";
import { GitView } from "../feature/git/index.tsx";
import { LearningView } from "../feature/learning/index.tsx";
import { PluginsView } from "../feature/plugins/index.tsx";
import { SessionsView } from "../feature/sessions/index.tsx";
import { SettingsView } from "./settings/index.tsx";
import { UsageView } from "../feature/usage/index.tsx";
import { WikiView } from "../feature/wiki/index.tsx";

export function sectionView(id: SectionID, active: boolean): ReactNode {
  switch (id) {
    case "meetings": return <MeetingsSection active={active} />;
    case "calendar": return <CalendarView active={active} />;
    case "plugins": return <PluginsView active={active} />;
    case "session": return <SessionsView active={active} />;
    case "wiki": return <WikiView active={active} />;
    case "learning": return <LearningView active={active} />;
    case "git": return <GitView active={active} />;
    case "usage": return <UsageView active={active} />;
    case "settings": return <SettingsView active={active} />;
    default: return addonView(id, active);
  }
}

function addonView(id: string, active: boolean): ReactNode {
  const View = addons.sections[id]?.View;
  return View === undefined ? null : <View active={active} />;
}

function MeetingsSection(props: { active: boolean }) {
  const { focus, consume } = useNavFocus("meetings");
  const onFocusConsumed = useCallback(() => consume(), [consume]);
  return <MeetingsView active={props.active} {...(focus?.meetingID ? { focusMeetingID: focus.meetingID } : {})} onFocusConsumed={onFocusConsumed} />;
}
