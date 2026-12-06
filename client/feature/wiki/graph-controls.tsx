import { useRef, type ReactNode } from "react";
import { RotateCcw, X } from "lucide-react";
import { WIKI_GRAPH_LIMITS, type WikiGraphSettings } from "../../../shared/wiki/graph-view.ts";
import { Card, Collapsible, CollapsibleGroup, Switch, Text } from "../../core/designsystem/ui/index.ts";
import { useAnimatedLayout, useEntryAnimation } from "../../core/designsystem/ui/index.ts";
import { IconButton, Slider, TextField } from "../../core/designsystem/index.ts";
import { cn } from "../../core/designsystem/cn.ts";
import { t } from "../../../shared/i18n.ts";

export type GraphSection = "filter" | "display" | "forces";

export interface GraphPanelState {
  open: boolean;
  sections: Record<GraphSection, boolean>;
}

export const DEFAULT_GRAPH_PANEL: GraphPanelState = { open: false, sections: { filter: false, display: false, forces: false } };

const SECTIONS: readonly GraphSection[] = ["filter", "display", "forces"];

type SliderKey = keyof typeof WIKI_GRAPH_LIMITS;

export function GraphControls(props: {
  settings: WikiGraphSettings;
  panel: GraphPanelState;
  onChange: (patch: Partial<WikiGraphSettings>) => void;
  onPanel: (panel: GraphPanelState) => void;
  onReset: () => void;
  searching?: boolean;
}) {
  if (!props.panel.open) return null;
  return <GraphPanel {...props} />;
}

function GraphPanel(props: Parameters<typeof GraphControls>[0]) {
  const { settings, panel } = props;
  const entry = useEntryAnimation("slideDown");
  const scroll = useRef<HTMLDivElement>(null);
  const animatedLayout = useAnimatedLayout({ containerRef: scroll });
  const slider = (key: SliderKey, label: string) => (
    <div className="graph-setting" data-slider="true">
      <Text type="supporting" color="secondary">{label}</Text>
      <Slider label={label} {...WIKI_GRAPH_LIMITS[key]} value={settings[key]} onChange={(value) => props.onChange({ [key]: value })} />
    </div>
  );
  const toggle = (label: string, checked: boolean, onChange: (checked: boolean) => void) => (
    <Switch size="sm" width="100%" labelPosition="start" labelSpacing="spread" label={label} value={checked} onChange={(next) => onChange(next)} />
  );
  const section = (id: GraphSection, title: string, children: ReactNode) => (
    <Collapsible value={id} animatedLayout={animatedLayout} trigger={<Text type="label" color="inherit">{title}</Text>}>
      <div className="graph-section-body">{children}</div>
    </Collapsible>
  );
  const open = SECTIONS.filter((id) => panel.sections[id]);
  const onSections = (value: string | string[]) => {
    const next = new Set(Array.isArray(value) ? value : [value]);
    props.onPanel({ ...panel, sections: { filter: next.has("filter"), display: next.has("display"), forces: next.has("forces") } });
  };
  return (
    <Card elevation="med" padding={0} className={cn("graph-controls", entry)} role="region" aria-label={t("Graph settings")}>
      <div className="graph-controls-head">
        <Text type="body" weight="semibold">{t("Graph settings")}</Text>
        <span className="graph-controls-actions">
          <IconButton label={t("Restore default settings.")} onClick={props.onReset}><RotateCcw size={16} /></IconButton>
          <IconButton label={t("Close graph settings.")} onClick={() => props.onPanel({ ...panel, open: false })}><X size={16} /></IconButton>
        </span>
      </div>
      <div className="graph-controls-scroll" ref={scroll}>
        <CollapsibleGroup type="multiple" value={open} onChange={onSections} hasDividers density="balanced" chevronPosition="end">
          {section("filter", t("Filters"), (
            <>
              <TextField size="sm" placeholder={t("Search by meaning (2+ characters)")} value={settings.search} onChange={(search) => props.onChange({ search })} pending={props.searching} />
              {toggle(t("Existing files only"), settings.hideUnresolved, (hideUnresolved) => props.onChange({ hideUnresolved }))}
              {toggle(t("Orphans"), settings.showOrphans, (showOrphans) => props.onChange({ showOrphans }))}
            </>
          ))}
          {section("display", t("Display"), (
            <>
              {toggle(t("Arrows"), settings.showArrow, (showArrow) => props.onChange({ showArrow }))}
              {slider("textFadeMultiplier", t("Text fade threshold"))}
              {slider("nodeSizeMultiplier", t("Node size"))}
              {slider("lineSizeMultiplier", t("Link thickness"))}
            </>
          ))}
          {section("forces", t("Forces"), (
            <>
              {slider("centerStrength", t("Center force"))}
              {slider("repelStrength", t("Repel force"))}
              {slider("linkStrength", t("Link force"))}
              {slider("linkDistance", t("Link distance"))}
            </>
          ))}
        </CollapsibleGroup>
      </div>
    </Card>
  );
}
