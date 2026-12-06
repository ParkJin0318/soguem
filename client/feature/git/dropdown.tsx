import { useEffect, useRef, useState, type ReactNode } from "react";
import { MoreHorizontal } from "lucide-react";
import { Item, Popover, Text, type PopoverTriggerRenderProps } from "../../core/designsystem/ui/index.ts";
import { useContainerReveal } from "../../core/designsystem/ui/index.ts";
import { IconButton, Menu, type MenuItem } from "../../core/designsystem/index.ts";
import { withClass } from "./parts.tsx";
import { t } from "../../../shared/i18n.ts";

export type PickerTrigger = PopoverTriggerRenderProps;

export const HOVER_INTENT_MS = 90;

export function Picker(props: {
  open: boolean; onOpenChange: (open: boolean) => void; label: string; width?: number;
  trigger: (trigger: PickerTrigger) => ReactNode;
  children: ReactNode;
}) {
  return (
    <Popover
      isOpen={props.open} onOpenChange={props.onOpenChange} label={props.label} closeButtonLabel={t("Close")} padding={0} width={props.width ?? 380}
      placement="below" alignment="start" className="git-picker-layer" content={<div className="git-picker">{props.children}</div>}
    >
      {props.trigger}
    </Popover>
  );
}

export function PickerHead(props: { children: ReactNode }) {
  return <div className="git-picker-head">{props.children}</div>;
}

export function PickerBody(props: { label: string; children: ReactNode }) {
  return <div className="git-picker-body" role="listbox" aria-label={props.label}>{props.children}</div>;
}

export function PickerFoot(props: { children: ReactNode }) {
  return <div className="git-picker-foot">{props.children}</div>;
}

export function PickerGroup(props: { children: ReactNode }) {
  return <Text as="div" type="supporting" color="secondary" className="git-picker-group">{props.children}</Text>;
}

export function PickerNote(props: { children: ReactNode }) {
  return <Text as="div" type="supporting" color="secondary" className="git-picker-note">{props.children}</Text>;
}

export function PickerRow(props: {
  selected: boolean; disabled?: boolean; icon: ReactNode; label: string; description?: string | undefined; title?: string | undefined;
  mark?: ReactNode;
  menu?: { label: string; items: readonly MenuItem[] };
  onPick: () => void; onDoubleClick?: () => void;
}) {
  const toggle = useRef<(() => void) | null>(null);
  const [menuOpen, setMenuOpen] = useState(false);
  const reveal = useContainerReveal({ isEnabled: props.menu !== undefined });
  const container = reveal.getContainerProps({ hoverDelay: HOVER_INTENT_MS, ...(menuOpen ? { forceState: "active" as const } : {}) });
  const { menu } = props;
  return (
    <Item
      as="div" role="option" aria-selected={props.selected} density="compact" {...withClass(container, "git-picker-row")}
      isSelected={props.selected} isDisabled={props.disabled === true} {...(props.title === undefined ? {} : ({ title: props.title } as object))}
      startContent={<span className="git-picker-icon">{props.icon}</span>} label={props.label} description={props.description}
      onClick={props.onPick} {...(props.onDoubleClick ? { onDoubleClick: props.onDoubleClick } : {})}
      {...(menu === undefined ? {} : { onContextMenu: (event: React.MouseEvent) => { event.preventDefault(); toggle.current?.(); } })}
      {...(props.mark == null && menu === undefined ? {} : {
        endContent: (
          <span className="git-picker-end" onClick={(event) => event.stopPropagation()}>
            {props.mark}
            {menu !== undefined && (
              <span {...withClass(reveal.getContentRevealProps({ isLayoutPreserved: true }), "git-reveal")}>
                <Menu
                  align="right" items={menu.items}
                  trigger={(open, isOpen) => {
                    toggle.current = open;
                    return (
                      <>
                        <OpenSignal open={isOpen} onChange={setMenuOpen} />
                        <IconButton label={menu.label} size="xs" onClick={open}><MoreHorizontal size={14} /></IconButton>
                      </>
                    );
                  }}
                />
              </span>
            )}
          </span>
        ),
      })}
    />
  );
}

export function OpenSignal(props: { open: boolean; onChange: (open: boolean) => void }) {
  const { open, onChange } = props;
  useEffect(() => onChange(open), [open, onChange]);
  return null;
}
