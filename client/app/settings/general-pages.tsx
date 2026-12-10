import type { ReactNode } from "react";
import { Layers, PanelLeft, Settings2, type LucideIcon } from "lucide-react";
import { MODULE_IDS } from "../../../shared/catalog.ts";
import { DEFAULT_LOCAL_MODEL_URL } from "../../../shared/models/integration-settings.ts";
import { ComboField, ProblemRow, Select, TextField } from "../../core/designsystem/index.ts";
import { LOCALES, LOCALE_NAMES, t } from "../../../shared/i18n.ts";
import { SettingRow, SettingsGroup } from "./group.tsx";
import { enabled, usesAgents, type GeneralPage, type PageContext, type PageID } from "./page.ts";
import { SKILL_LIST_HELP, ThemePicker, pickPath } from "./pickers.tsx";
import { SidebarEditor } from "./sidebar-editor.tsx";
import { UpdateCard } from "./update.tsx";

export const GENERAL_PAGES: readonly { id: GeneralPage; title: string; icon: LucideIcon; lead: string }[] = [
  { id: "general", title: t("General"), icon: Settings2, lead: t("Updates, language and appearance for this install.") },
  {
    id: "sidebar", title: t("Sidebar"), icon: PanelLeft,
    lead: t("Drag groups and tabs to change their order and grouping. Tabs appear at the top of the sidebar in this order. Turn tabs on and off under Features in the settings list."),
  },
  { id: "common", title: t("Shared"), icon: Layers, lead: t("Values that several features use together.") },
];

const ABSOLUTE_PATH_HELP = t("A bare name may not be found on the GUI app's PATH. Enter an absolute path.");

export const isPage = (id: string): id is PageID => GENERAL_PAGES.some((page) => page.id === id) || (MODULE_IDS as readonly string[]).includes(id);

export function generalBodies(page: PageContext): Record<GeneralPage, () => ReactNode> {
  const { settings, change, form, app, suggest } = page;
  return {
    general: () => (
      <>
        <UpdateCard />
        <SettingsGroup title={t("Language")}>
          <SettingRow
            title={t("App language")} width="field"
            description={t("Applies to the Mac app and the phone app. The window reloads after you save.")}
            control={(
              <Select
                size="sm" label={t("App language")} value={settings.locale}
                options={LOCALES.map((locale) => ({ value: locale, label: LOCALE_NAMES[locale] }))}
                onChange={(locale) => change({ locale })}
              />
            )}
          />
        </SettingsGroup>
        <SettingsGroup title={t("Appearance")}>
          <ThemePicker value={settings.theme} form={form} onChange={(theme) => change({ theme })} />
        </SettingsGroup>
      </>
    ),
    sidebar: () => (
      <SettingsGroup
        title={t("Groups and tabs")}
        description={t("Sessions are a list in the sidebar, not a tab, and Settings stays in a fixed place. Tabs of features that are off are not listed here either.")}
      >
        <SidebarEditor value={settings.sidebar} modules={settings.modules} onChange={(sidebar) => change({ sidebar })} />
      </SettingsGroup>
    ),
    common: () => {
      const vaultField = enabled(settings, "wiki");
      const vaultNotice = app?.vaultNotice ? <ProblemRow label="vault">{app.vaultNotice}</ProblemRow> : undefined;
      return (
        <>
          <SettingsGroup title={t("Folders")}>
            <SettingRow
              title={t("soguem repo")}
              description={t("The new session menu offers the folders next to this repo. Skill packs come from the app bundle.")}
              help={t("Without a separate vault folder, this repo's llm-wiki is used.")}
              detail={(
                <>
                  <TextField value={settings.soguemRepoPath} onChange={(soguemRepoPath) => change({ soguemRepoPath })} />
                  {pickPath("directory", settings.soguemRepoPath, (soguemRepoPath) => change({ soguemRepoPath }))}
                </>
              )}
              {...(vaultField || vaultNotice === undefined ? {} : { notice: vaultNotice })}
            />
            {vaultField && (
              <SettingRow
                title={t("vault folder")}
                description={t("The folder the wiki reads. Leave empty to use llm-wiki in the soguem repo.")}
                help={t("On a machine without the soguem repo, enter it here.")}
                detail={(
                  <>
                    <TextField placeholder={t("llm-wiki in the soguem repo")} value={settings.vaultPath} onChange={(vaultPath) => change({ vaultPath })} />
                    {pickPath("directory", settings.vaultPath, (vaultPath) => change({ vaultPath }))}
                  </>
                )}
                {...(vaultNotice === undefined ? {} : { notice: vaultNotice })}
              />
            )}
          </SettingsGroup>
          {usesAgents(settings) && (
            <SettingsGroup title="Claude">
              <SettingRow
                title={t("claude path")}
                description={t("Sessions and meeting summaries that use a Claude model run this executable.")}
                help={ABSOLUTE_PATH_HELP}
                detail={(
                  <>
                    <ComboField placeholder="claude" value={settings.claudeExecutable} options={suggest.claudeExecutable} onChange={(claudeExecutable) => change({ claudeExecutable })} />
                    {pickPath("file", settings.claudeExecutable.startsWith("/") ? settings.claudeExecutable : "", (claudeExecutable) => change({ claudeExecutable }))}
                  </>
                )}
              />
              <SettingRow
                title={t("Voice skill")} description={t("Leave empty to skip the voice step.")} width="field"
                help={`${t("The skill that defines your writing voice. Writing wiki pages calls this skill.")} ${SKILL_LIST_HELP}`}
                control={<ComboField size="sm" placeholder={t("Skill name")} value={settings.voiceSkill} options={suggest.skills} onChange={(voiceSkill) => change({ voiceSkill })} />}
              />
            </SettingsGroup>
          )}
          {usesAgents(settings) && (
            <SettingsGroup title="Antigravity">
              <SettingRow
                title={t("agy path")}
                description={t("Sessions and meeting summaries that use an Antigravity model run this executable. Leave empty if you don't have it.")}
                help={ABSOLUTE_PATH_HELP}
                detail={(
                  <>
                    <ComboField placeholder="agy" value={settings.agyExecutable} options={suggest.agyExecutable} onChange={(agyExecutable) => change({ agyExecutable })} />
                    {pickPath("file", settings.agyExecutable.startsWith("/") ? settings.agyExecutable : "", (agyExecutable) => change({ agyExecutable }))}
                  </>
                )}
              />
            </SettingsGroup>
          )}
          {usesAgents(settings) && (
            <SettingsGroup title={t("Local model")}>
              <SettingRow
                title={t("Model server address")}
                description={t("The address of an OpenAI-compatible server such as llama-server, Ollama or LM Studio. Sessions that use a local model talk to it.")}
                detail={<TextField placeholder={DEFAULT_LOCAL_MODEL_URL} value={settings.localModelURL} onChange={(localModelURL) => change({ localModelURL })} />}
              />
              <SettingRow
                title={t("Launch command")}
                description={t("The executable that starts the model server. soguem runs it when the address doesn't answer, and stops a server it started after 10 idle minutes. Leave empty to turn local models off.")}
                help={ABSOLUTE_PATH_HELP}
                detail={(
                  <>
                    <TextField placeholder={t("Executable path")} value={settings.localExecutable} onChange={(localExecutable) => change({ localExecutable })} />
                    {pickPath("file", settings.localExecutable.startsWith("/") ? settings.localExecutable : "", (localExecutable) => change({ localExecutable }))}
                  </>
                )}
              />
            </SettingsGroup>
          )}
        </>
      );
    },
  };
}
