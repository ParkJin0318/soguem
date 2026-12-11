import { DetailColumn, ListColumn, ListDetail } from "../../core/designsystem/list-detail.tsx";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { TriangleAlert, type LucideIcon } from "lucide-react";
import { useEntryAnimation } from "../../core/designsystem/ui/index.ts";
import { List, ListItem } from "../../core/designsystem/ui/index.ts";
import { StatusDot } from "../../core/designsystem/ui/index.ts";
import { Switch } from "../../core/designsystem/ui/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import { Toolbar } from "../../core/designsystem/ui/index.ts";
import { cn } from "../../core/designsystem/cn.ts";
import type { AppStateValue, ModuleID, SettingsFormStateValue } from "../../../shared/protocol/app.ts";
import { featureTree, type FeatureNode } from "../../../shared/sidebar.ts";
import { Button, InlineError, PageHeader, RiseScope, Spinner } from "../../core/designsystem/index.ts";
import { useCore, useIntent, useTopic } from "../../core/data/hooks.ts";
import { useNavFocus } from "../../core/ui/nav.ts";
import { adoptSaved, deepEqual, edit, isDirty, type Draft } from "../../core/ui/draft.ts";
import { featureFields, lastingFields } from "./feature-fields.tsx";
import { FeaturePage } from "./feature-page.tsx";
import { GENERAL_PAGES, generalBodies, isPage } from "./general-pages.tsx";
import { SettingsPageHead } from "./group.tsx";
import type { PageContext, PageID, Settings } from "./page.ts";
import { featureLook, toggled, useReadiness, useSuggestions } from "./pickers.tsx";
import "./settings.css";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

const MISSING = t("Something is missing from the setup status.");

const FIXTURE = location.hash.startsWith("#/settings/fixture") ? location.hash : undefined;

function PageEntry(props: { children: ReactNode }) {
  const entry = useEntryAnimation("slideUp");
  return <div className={cn("settings-page", entry)}>{props.children}</div>;
}

function SaveNote(props: { children: ReactNode; className?: string; role?: "alert" }) {
  const entry = useEntryAnimation("fadeIn");
  return <span className={cn(props.className, entry)} role={props.role}>{props.children}</span>;
}

export function SettingsView(_props: { active: boolean }) {
  const client = useCore();
  useEffect(() => {
    if (FIXTURE !== undefined) void import("./dev-fixture.ts").then((fixture) => fixture.install(client, FIXTURE));
  }, [client]);
  const app = useTopic<AppStateValue>("app");
  const saved = useTopic<Settings>("settings");
  const form = useTopic<SettingsFormStateValue>("settings.form");
  const [state, setState] = useState<Draft<Settings> | undefined>();
  const [justSaved, setJustSaved] = useState(false);
  const [error, setError] = useState<string | undefined>();
  const [page, setPage] = useState<PageID | undefined>(() => {
    const asked = FIXTURE?.split("/")[3];
    return asked !== undefined && isPage(asked) ? asked : undefined;
  });
  const [reading, setReading] = useState(page !== undefined);
  const openPage = (id: PageID) => {
    setPage(id);
    setReading(true);
  };
  const save = useIntent("settings.save", "settings.save");
  const detail = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (saved !== undefined) setState((previous) => adoptSaved(previous, saved));
  }, [saved]);

  const { focus, consume } = useNavFocus("settings");
  useEffect(() => {
    if (focus === undefined) return;
    if (focus.pageID !== undefined && isPage(focus.pageID)) {
      setPage(focus.pageID);
      setReading(true);
    }
    consume();
  }, [focus, consume]);

  useEffect(() => {
    detail.current?.scrollTo({ top: 0 });
  }, [page]);

  const change = (patch: Partial<Settings>) => {
    setJustSaved(false);
    setState((previous) => (previous === undefined ? previous : edit(previous, (draft) => ({ ...draft, ...patch }))));
  };

  const readiness = useReadiness(state?.draft ?? null);
  const suggest = useSuggestions(state?.draft ?? null);

  if (state === undefined) return <div className="settings-loading"><Spinner size={18} /></div>;
  const settings = state.draft;
  const dirty = isDirty(state);
  const modulesChanged = !deepEqual([...settings.modules].sort(), [...state.base.modules].sort());
  const modules = app?.modules ?? [];
  const tree = featureTree(settings.sidebar);
  const features = tree.flatMap((group) => group.features);
  const items = readiness.data?.items ?? [];
  const itemsOf = (id: ModuleID) => items.filter((item) => item.modules.includes(id));
  const flip = (id: ModuleID, next: boolean) => change({ modules: toggled(modules, settings.modules, id, next) });
  const generals = GENERAL_PAGES;
  const shown: PageID | undefined = features.find((feature) => feature.children.includes(page as ModuleID))?.module ?? page;

  const context: PageContext = { settings, change, form, app, suggest, open: openPage };
  const fields = featureFields(context);
  const lasting = lastingFields(context);
  const bodies = generalBodies(context);

  const findFeature = (id: ModuleID): FeatureNode | undefined => features.find((feature) => feature.module === id);
  const renderPage = (id: PageID): ReactNode => {
    const general = GENERAL_PAGES.find((each) => each.id === id);
    if (general !== undefined) {
      return (
        <>
          <SettingsPageHead title={general.title} lead={general.lead} />
          {bodies[general.id]()}
        </>
      );
    }
    const feature = findFeature(id as ModuleID);
    if (feature === undefined) return null;
    return (
      <FeaturePage
        feature={feature} look={featureLook(feature, modules)} settings={settings} enabled={settings.modules}
        own={(module) => fields[module]?.()} lasting={(module) => lasting[module]?.()} items={itemsOf} childLook={(module) => featureLook({ module }, modules)} onFlip={flip}
      />
    );
  };

  const navRow = (id: PageID, title: string, Icon: LucideIcon, trailing?: ReactNode, off = false) => (
    <ListItem
      key={id} itemKey={id} isSelected={shown === id} onClick={() => openPage(id)} label={title}
      className="settings-nav-row" data-off={off ? "" : undefined}
      startContent={<span className="settings-nav-icon"><Icon size={16} /></span>}
      endContent={trailing === undefined ? undefined : <span className="settings-nav-end">{trailing}</span>}
    />
  );

  return (
    <div className="settings">
      <ListDetail open={reading && shown !== undefined} onBack={() => setReading(false)} backLabel={t("Settings")}>
        <ListColumn label={t("Settings list")}>
          <PageHeader title={t("Settings")} divider={false} />
          <nav className="scroll settings-nav" aria-label={t("Settings")}>
            <div className="settings-nav-group">
              <List density="balanced">{generals.map((each) => navRow(each.id, each.title, each.icon))}</List>
            </div>
            <div className="settings-nav-divider" role="presentation" />
            {tree.map((group, index) => (
              <div key={group.id} className="settings-nav-group">
                {(index === 0 || group.title !== "") && (
                  <Text as="div" type="supporting" weight="medium" color="tertiary" className="settings-nav-title">
                    {index === 0 && group.title === "" ? t("Features") : group.title}
                  </Text>
                )}
                <List density="balanced">
                  {group.features.map((feature) => {
                    const { title, icon } = featureLook(feature, modules);
                    const checked = settings.modules.includes(feature.module);
                    const missing = [feature.module, ...feature.children].some((each) => itemsOf(each).some((item) => !item.ok));
                    return navRow(feature.module, title, icon, (
                      <>
                        {missing && <span className="settings-nav-alert" role="img" aria-label={MISSING} title={MISSING}><TriangleAlert size={16} /></span>}
                        <Switch
                          size="sm" label={t("Turn on {title}", { title })} isLabelHidden value={checked}
                          onChange={(next) => flip(feature.module, next)}
                        />
                      </>
                    ), !checked);
                  })}
                </List>
              </div>
            ))}
          </nav>
        </ListColumn>
        <DetailColumn>
          <div ref={detail} className="scroll settings-scroll">
            <div className="settings-column">
              {app?.error && <InlineError message={app.error} />}
              {shown !== undefined && <RiseScope on={shown}><PageEntry key={shown}>{renderPage(shown)}</PageEntry></RiseScope>}
            </div>
          </div>
        </DetailColumn>
      </ListDetail>
      <Toolbar
        className="settings-save" label={t("Save settings")} dividers={["top"]} gap={2}
        startContent={(
          <span className="settings-save-notes">
            {dirty && (
              <SaveNote className="settings-save-dirty">
                <StatusDot variant="warning" label={t("Unsaved changes")} />
                <Text type="supporting">{t("You have unsaved changes.")}</Text>
              </SaveNote>
            )}
            {form?.recording && <SaveNote><Text type="supporting" color="secondary">{t("While recording, settings take effect on the next save.")}</Text></SaveNote>}
            {modulesChanged && <SaveNote><Text type="supporting" color="secondary">{t("Enabled features changed. Saving restarts the core and closes open sessions.")}</Text></SaveNote>}
            {error && <SaveNote className="selectable settings-save-error" role="alert">{error}</SaveNote>}
          </span>
        )}
        endContent={(
          <>
            <Button
              variant="ghost" disabled={!dirty || save.pending} title={t("Discard your edits and go back to the saved values.")}
              onClick={() => {
                setError(undefined);
                setState((previous) => (previous === undefined ? previous : { base: previous.base, draft: previous.base }));
              }}
            >
              {t("Revert")}
            </Button>
            <Button
              variant="primary" disabled={!dirty} pending={save.pending}
              onClick={() => {
                setError(undefined);
                save.run({ settings }).then(
                  () => setJustSaved(true),
                  (reason: unknown) => setError(errorMessage(reason)),
                );
              }}
            >
              {save.pending ? t("Saving…") : justSaved && !dirty ? t("Saved") : t("Save")}
            </Button>
          </>
        )}
      />
    </div>
  );
}
