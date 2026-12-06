import { Check, X } from "lucide-react";
import { createContext, useCallback, useContext, useEffect, useId, useRef, useState, type ReactNode } from "react";
import { usedKeyboardLast } from "../hooks.ts";
import { Icon } from "./icons.tsx";
import { t } from "../../../../shared/i18n.ts";

const EXIT_MS = 200;
const SheetClose = createContext<() => void>(() => undefined);

export function useSheetClose(): () => void {
  return useContext(SheetClose);
}

export function Sheet({ title, onClose, children, actions }: {
  title: string; onClose: () => void; children: ReactNode; actions?: ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  const [trigger] = useState(() => document.activeElement);
  const [state, setState] = useState<"opening" | "open" | "closing">("opening");
  const titleId = useId();
  const closing = useRef(false);

  const close = useCallback(() => {
    if (closing.current) return;
    closing.current = true;
    setState("closing");
    setTimeout(onClose, EXIT_MS);
  }, [onClose]);

  useEffect(() => {
    const dialog = ref.current;
    if (dialog === null) return;
    if (!dialog.open) dialog.showModal();
    const marked = dialog.querySelector<HTMLElement>("[data-autofocus]");
    const first = marked?.tagName === "INPUT" || usedKeyboardLast()
      ? marked ?? dialog.querySelector<HTMLElement>(".sheet-body :is(button, input, textarea, select, a[href])")
      : dialog.querySelector<HTMLElement>(".sheet-panel");
    first?.focus({ preventScroll: true });
    let inner = 0;
    const outer = requestAnimationFrame(() => {
      inner = requestAnimationFrame(() => setState("open"));
    });
    return () => {
      cancelAnimationFrame(outer);
      cancelAnimationFrame(inner);
      if (dialog.open) dialog.close();
      if (trigger instanceof HTMLElement && trigger.isConnected) trigger.focus({ preventScroll: true });
    };
  }, [trigger]);

  return (
    <dialog
      ref={ref} className="sheet" data-state={state} aria-labelledby={titleId}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
      onClick={(event) => {
        if (event.target === event.currentTarget) close();
      }}
    >
      <SheetClose.Provider value={close}>
        <div className="sheet-panel" tabIndex={-1}>
          <div className="sheet-grabber" aria-hidden="true" />
          <header className="sheet-head">
            <h2 id={titleId} className="sheet-title">{title}</h2>
            <button type="button" className="icon-btn sheet-close" onClick={close} aria-label={t("Close")}><Icon icon={X} /></button>
          </header>
          <div className="sheet-body">{children}</div>
          {actions !== undefined ? <div className="sheet-actions">{actions}</div> : null}
        </div>
      </SheetClose.Provider>
    </dialog>
  );
}

export interface ChoiceOption {
  value: string;
  label: string;
  detail?: string;
  icon?: Parameters<typeof Icon>[0]["icon"];
}

export function ChoiceSheet({ title, options, value, onChoose, onClose, note }: {
  title: string; options: ChoiceOption[]; value: string | undefined; onChoose: (value: string) => void; onClose: () => void; note?: string | undefined;
}) {
  return (
    <Sheet title={title} onClose={onClose}>
      {note !== undefined ? <p className="sheet-note">{note}</p> : null}
      <ChoiceRows options={options} value={value} onChoose={onChoose} />
    </Sheet>
  );
}

export interface ChoiceGroup {
  key: string;
  title?: string | undefined;
  options: ChoiceOption[];
  value: string | undefined;
  onChoose: (value: string) => void;
}

export function GroupedChoiceSheet({ title, groups, onClose, note }: {
  title: string; groups: ChoiceGroup[]; onClose: () => void; note?: string | undefined;
}) {
  return (
    <Sheet title={title} onClose={onClose}>
      {note !== undefined ? <p className="sheet-note">{note}</p> : null}
      {groups.map((group) => (
        <section key={group.key} className="choice-group" aria-label={group.title}>
          {group.title !== undefined && groups.length > 1 ? <h3 className="choice-group-title">{group.title}</h3> : null}
          <ChoiceRows options={group.options} value={group.value} onChoose={group.onChoose} />
        </section>
      ))}
    </Sheet>
  );
}

function ChoiceRows({ options, value, onChoose }: { options: ChoiceOption[]; value: string | undefined; onChoose: (value: string) => void }) {
  const close = useSheetClose();
  return (
    <div className="group">
      {options.map((option) => {
        const selected = option.value === value;
        return (
          <button
            key={option.value} type="button" className={`group-row choice ${selected ? "selected" : ""}`} aria-current={selected ? "true" : undefined}
            data-autofocus={selected ? "" : undefined}
            onClick={() => {
              onChoose(option.value);
              close();
            }}
          >
            <span className="row-check">{selected ? <Icon icon={Check} className="bold" /> : null}</span>
            {option.icon !== undefined ? <span className="row-tile"><Icon icon={option.icon} /></span> : null}
            <span className="row-text">
              <span className="row-title">{option.label}</span>
              {option.detail !== undefined ? <span className="row-sub">{option.detail}</span> : null}
            </span>
          </button>
        );
      })}
    </div>
  );
}

export function ConfirmSheet({ title, body, confirmLabel, onConfirm, onClose, tone = "primary" }: {
  title: string; body: ReactNode; confirmLabel: string; onConfirm: () => void; onClose: () => void; tone?: "primary" | "danger";
}) {
  return (
    <Sheet title={title} onClose={onClose} actions={<ConfirmActions confirmLabel={confirmLabel} onConfirm={onConfirm} tone={tone} />}>
      <div className="sheet-prose">{body}</div>
    </Sheet>
  );
}

function ConfirmActions({ confirmLabel, onConfirm, tone }: { confirmLabel: string; onConfirm: () => void; tone: "primary" | "danger" }) {
  const close = useSheetClose();
  return (
    <>
      <button type="button" className="btn btn-secondary" onClick={close} data-autofocus="">{t("Cancel")}</button>
      <button type="button" className={`btn ${tone === "danger" ? "btn-danger" : "btn-primary"}`} onClick={() => {
        onConfirm();
        close();
      }}>{confirmLabel}</button>
    </>
  );
}
