import { useEffect, useRef, useState, type DragEvent, type KeyboardEvent } from "react";
import { GripVertical, Plus, Trash2 } from "lucide-react";
import { Item } from "../../core/designsystem/ui/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import { MODULE_CATALOG, type ModuleID } from "../../../shared/catalog.ts";
import {
  SESSION_SECTION, SIDEBAR_TITLE_MAX, defaultSidebar, moveGroup, moveSection, removeGroup, type SidebarGroup,
} from "../../../shared/sidebar.ts";
import { Button, IconButton, TextField } from "../../core/designsystem/index.ts";
import { deepEqual } from "../../core/ui/draft.ts";
import { isSectionID, sectionInfo } from "../../core/ui/sections.ts";
import { t } from "../../../shared/i18n.ts";

type Dragging = { kind: "section" | "group"; id: string };
type DropTarget = { kind: "section"; groupID: string; before: string | null } | { kind: "group"; before: string | null };

const SECTION_MODULE = new Map<string, ModuleID>(MODULE_CATALOG.flatMap((spec) => spec.sections.map((section) => [section.id, spec.id] as const)));

function beforeAt(elements: Iterable<HTMLElement>, y: number, key: "section" | "group"): string | null {
  for (const element of elements) {
    const rect = element.getBoundingClientRect();
    if (y < rect.top + rect.height / 2) return element.dataset[key] ?? null;
  }
  return null;
}

export function SidebarEditor(props: { value: readonly SidebarGroup[]; modules: readonly ModuleID[]; onChange: (value: SidebarGroup[]) => void }) {
  const { value, modules, onChange } = props;
  const [dragging, setDragging] = useState<Dragging | null>(null);
  const [target, setTarget] = useState<DropTarget | null>(null);
  const [refocus, setRefocus] = useState<string | null>(null);
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (refocus === null) return;
    list.current?.querySelector<HTMLElement>(`[data-grip="${CSS.escape(refocus)}"]`)?.focus();
    setRefocus(null);
  }, [refocus]);

  const shown = (group: SidebarGroup) => group.sections.filter((id) => id !== SESSION_SECTION && isSectionID(id) && modules.includes(SECTION_MODULE.get(id)!));
  const endDrag = () => { setDragging(null); setTarget(null); };
  const aim = (next: DropTarget) => setTarget((previous) => (deepEqual(previous, next) ? previous : next));

  const startDrag = (event: DragEvent<HTMLElement>, next: Dragging, image?: Element | null) => {
    event.dataTransfer.effectAllowed = "move";
    event.dataTransfer.setData("text/plain", next.id);
    if (image) event.dataTransfer.setDragImage(image, 12, 12);
    setDragging(next);
  };
  const overGroup = (event: DragEvent<HTMLElement>, group: SidebarGroup) => {
    if (dragging?.kind !== "section") return;
    event.preventDefault();
    const rows = [...event.currentTarget.querySelectorAll<HTMLElement>("[data-section]")].filter((row) => row.dataset.section !== dragging.id);
    aim({ kind: "section", groupID: group.id, before: beforeAt(rows, event.clientY, "section") });
  };
  const overList = (event: DragEvent<HTMLElement>) => {
    if (dragging?.kind !== "group") return;
    event.preventDefault();
    const groups = [...event.currentTarget.querySelectorAll<HTMLElement>("[data-group]")].filter((element) => element.dataset.group !== dragging.id);
    aim({ kind: "group", before: beforeAt(groups, event.clientY, "group") });
  };
  const drop = (event: DragEvent<HTMLElement>) => {
    if (dragging === null || target === null || dragging.kind !== target.kind) return;
    event.preventDefault();
    onChange(target.kind === "section" ? moveSection(value, dragging.id, target.groupID, target.before) : moveGroup(value, dragging.id, target.before));
    endDrag();
  };

  const stepSection = (group: SidebarGroup, id: string, delta: -1 | 1) => {
    const visible = shown(group);
    const at = visible.indexOf(id);
    const groupAt = value.indexOf(group);
    if (delta < 0 && at > 0) onChange(moveSection(value, id, group.id, visible[at - 1]!));
    else if (delta > 0 && at < visible.length - 1) onChange(moveSection(value, id, group.id, visible[at + 2] ?? null));
    else {
      const neighbor = value[groupAt + delta];
      if (neighbor === undefined) return;
      onChange(moveSection(value, id, neighbor.id, delta < 0 ? null : neighbor.sections[0] ?? null));
    }
    setRefocus(id);
  };
  const stepGroup = (group: SidebarGroup, delta: -1 | 1) => {
    const at = value.indexOf(group);
    if (value[at + delta] === undefined) return;
    onChange(moveGroup(value, group.id, delta < 0 ? value[at - 1]!.id : value[at + 2]?.id ?? null));
    setRefocus(group.id);
  };
  const onArrows = (step: (delta: -1 | 1) => void) => (event: KeyboardEvent) => {
    if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
    event.preventDefault();
    step(event.key === "ArrowUp" ? -1 : 1);
  };

  const sectionDrop = target?.kind === "section" ? target : undefined;
  const groupDrop = target?.kind === "group" ? target : undefined;
  return (
    <div className="sidebar-edit">
      <div ref={list} className="sidebar-edit-list" data-drop={groupDrop?.before === null ? "end" : undefined} onDragOver={overList} onDrop={drop}>
        {value.map((group) => {
          const visible = shown(group);
          return (
            <div
              key={group.id} className="sidebar-edit-group" data-group={group.id}
              data-dragging={dragging?.id === group.id} data-drop={groupDrop?.before === group.id ? "before" : undefined}
              onDragOver={(event) => overGroup(event, group)}
            >
              <div className="sidebar-edit-head">
                <span
                  className="sidebar-edit-grip" role="button" tabIndex={0} draggable data-grip={group.id}
                  aria-label={group.title === ""
                    ? t("Move untitled group. Drag, or use the Up and Down arrow keys")
                    : t("Move {title} group. Drag, or use the Up and Down arrow keys", { title: group.title })}
                  onDragStart={(event) => startDrag(event, { kind: "group", id: group.id }, event.currentTarget.closest("[data-group]"))}
                  onDragEnd={endDrag} onKeyDown={onArrows((delta) => stepGroup(group, delta))}
                >
                  <GripVertical size={16} />
                </span>
                <TextField
                  size="sm" aria-label={t("Group name")} placeholder={t("Untitled")} maxLength={SIDEBAR_TITLE_MAX} value={group.title}
                  onChange={(title) => onChange(value.map((each) => (each.id === group.id ? { ...each, title } : each)))}
                />
                <IconButton
                  label={value.length < 2
                    ? t("There must be at least one group")
                    : t("Delete group. Its tabs move to a neighboring group")}
                  disabled={value.length < 2} onClick={() => onChange(removeGroup(value, group.id))}
                >
                  <Trash2 size={16} />
                </IconButton>
              </div>
              <div className="sidebar-edit-rows" data-drop={sectionDrop?.groupID === group.id && sectionDrop.before === null ? "end" : undefined}>
                {visible.length === 0 && <Text as="div" type="supporting" color="secondary" className="sidebar-edit-empty">{t("Groups without tabs don't appear in the sidebar. Drag tabs here.")}</Text>}
                {visible.map((id) => {
                  if (!isSectionID(id)) return null;
                  const { title, icon: Icon } = sectionInfo(id);
                  return (
                    <Item
                      key={id} as="div" density="compact" className="sidebar-edit-row" draggable data-section={id} data-dragging={dragging?.id === id}
                      data-drop={sectionDrop?.groupID === group.id && sectionDrop.before === id ? "before" : undefined}
                      onDragStart={(event: DragEvent<HTMLElement>) => startDrag(event, { kind: "section", id })} onDragEnd={endDrag}
                      startContent={(
                        <span className="sidebar-edit-lead">
                          <span
                            className="sidebar-edit-grip" role="button" tabIndex={0} data-grip={id}
                            aria-label={t("Move {title} tab. Drag, or use the Up and Down arrow keys", { title })} onKeyDown={onArrows((delta) => stepSection(group, id, delta))}
                          >
                            <GripVertical size={16} />
                          </span>
                          <Icon size={16} />
                        </span>
                      )}
                      label={title}
                    />
                  );
                })}
              </div>
            </div>
          );
        })}
      </div>
      <div className="sidebar-edit-actions">
        <Button onClick={() => onChange([...value, { id: `group-${crypto.randomUUID().slice(0, 8)}`, title: t("New group"), sections: [] }])}>
          <Plus size={16} />{t("Add group")}
        </Button>
        <Button disabled={deepEqual(value, defaultSidebar())} onClick={() => onChange(defaultSidebar())}>{t("Reset to default")}</Button>
      </div>
    </div>
  );
}
