import { t } from "../../../shared/i18n.ts";

export function GenuiSettingsForm() {
  return (
    <div className="form-note">
      {t("Generated UI runs in an isolated frame. Typing into a field or opening a link needs your confirmation.")}
    </div>
  );
}
