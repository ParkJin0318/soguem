import type { SettingsPacksValue, SettingsStateValue } from "../../../shared/protocol/app.ts";
import { ProblemRow, Spinner, ToggleRow } from "../../core/designsystem/index.ts";
import { useQuery } from "../../core/data/hooks.ts";
import { SettingsGroup } from "./group.tsx";
import { t } from "../../../shared/i18n.ts";

function onCount(on: number, total: number): string {
  return t("{on}/{total} on", { on, total });
}

export function PackList(props: { settings: SettingsStateValue; onChange: (packsOff: string[]) => void }) {
  const { settings } = props;
  const query = useQuery<SettingsPacksValue>("settings.packs", {});
  const value = query.data;
  if (value === undefined) {
    return <SettingsGroup title={t("Skill packs")}>{query.error ? <ProblemRow>{query.error}</ProblemRow> : <Spinner />}</SettingsGroup>;
  }
  return (
    <SettingsGroup
      title={t("Skill packs")} description={value.note}
      summary={value.packs.length === 0 ? undefined : onCount(value.packs.filter((pack) => !settings.packsOff.includes(pack.name)).length, value.packs.length)}
    >
      {value.problem !== undefined && <ProblemRow label="packs">{value.problem}</ProblemRow>}
      {value.packs.map((pack) => (
        <ToggleRow
          key={pack.name} label={pack.title} hint={pack.description} checked={!settings.packsOff.includes(pack.name)}
          onChange={(on) => props.onChange(on ? settings.packsOff.filter((name) => name !== pack.name) : [...settings.packsOff, pack.name])}
        />
      ))}
    </SettingsGroup>
  );
}
