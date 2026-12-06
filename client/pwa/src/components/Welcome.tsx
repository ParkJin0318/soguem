import { BellRing, Menu, Send, Smartphone, SquarePlus, type LucideIcon } from "lucide-react";
import { useState } from "react";
import { isStandalone } from "../device.ts";
import { usePushSetup } from "../hooks.ts";
import { pushSupport } from "../push.ts";
import { storageKey } from "../storage.ts";
import { Icon } from "./icons.tsx";
import { Sheet, useSheetClose } from "./Sheet.tsx";
import { t } from "../../../../shared/i18n.ts";

const INSTALL_DISMISSED = storageKey("installGuideDismissed");
const PUSH_PROMPTED = storageKey("pushPrompted");

function flagged(storage: () => Storage, key: string): boolean {
  try {
    return storage().getItem(key) !== null;
  } catch {
    return false;
  }
}

function flag(storage: () => Storage, key: string): void {
  try {
    storage().setItem(key, "1");
  } catch {
  }
}

export function Welcome() {
  const [guide, setGuide] = useState<"install" | "push" | undefined>(() => {
    const support = pushSupport();
    if (support === "needsInstall" && !flagged(() => sessionStorage, INSTALL_DISMISSED)) return "install";
    if (isStandalone() && support === "default" && !flagged(() => localStorage, PUSH_PROMPTED)) return "push";
    return undefined;
  });
  if (guide === "install") {
    return <InstallSheet onClose={() => {
      flag(() => sessionStorage, INSTALL_DISMISSED);
      setGuide(undefined);
    }} />;
  }
  if (guide === "push") {
    return <PushSheet onClose={() => {
      flag(() => localStorage, PUSH_PROMPTED);
      setGuide(undefined);
    }} />;
  }
  return null;
}

const INSTALL_STEPS: { icon: LucideIcon; title: string; detail: string }[] = [
  { icon: Menu, title: t("≡ in the bottom bar → Share"), detail: t("On iPad and iOS 18 or earlier, tap the Share button directly.") },
  { icon: SquarePlus, title: t("Add to Home Screen → Add"), detail: t("If it isn't in the list, scroll down to find it.") },
  { icon: Smartphone, title: t("Open soguem from the Home Screen"), detail: t("The first time you open it, a guide to turning on notifications follows.") },
];

function InstallSheet({ onClose }: { onClose: () => void }) {
  return (
    <Sheet title={t("Add it to the Home Screen")} onClose={onClose} actions={<CloseAction label={t("Keep using Safari")} />}>
      <p className="sheet-note">
        {t("Approval notifications and full screen work only in the soguem you add to the Home Screen. Requires iOS or iPadOS 16.4 or later.")}
      </p>
      <ol className="group guide-steps">
        {INSTALL_STEPS.map((step, index) => (
          <li key={step.title} className="group-row static">
            <span className="row-tile"><Icon icon={step.icon} /></span>
            <span className="row-text">
              <span className="row-title"><span className="guide-index">{index + 1}.</span>{step.title}</span>
              <span className="row-sub wrap">{step.detail}</span>
            </span>
          </li>
        ))}
      </ol>
    </Sheet>
  );
}

function PushSheet({ onClose }: { onClose: () => void }) {
  const { support, busy, failure, ready, enable, test } = usePushSetup();
  const granted = support === "granted" && failure === undefined;
  const body = granted ? t("Approval requests, questions and finished turns now come to this device. Send a test notification to check that it arrives.") : support === "denied" ? t("You denied notifications. Turn them on in Settings → Notifications → soguem to get them.") : t("Approval requests and questions reach your Lock Screen, so sessions don't stall when you put your phone down. You won't get notifications for the session you're viewing.");
  const actions = granted ? (
    <>
      <CloseAction label={t("Close")} />
      <button type="button" className="btn btn-primary has-leading-icon" aria-disabled={busy || !ready || undefined} onClick={() => {
        if (ready) test();
      }}>
        {busy ? <span className="spinner" aria-hidden="true" /> : <Icon icon={Send} />}{t("Send test notification")}
      </button>
    </>
  ) : support === "default" || failure !== undefined ? (
    <>
      <CloseAction label={t("Later")} />
      <button type="button" className="btn btn-primary has-leading-icon" aria-disabled={busy || !ready || undefined} onClick={enable}>
        {busy ? <span className="spinner" aria-hidden="true" /> : <Icon icon={BellRing} />}{busy ? t("Turning on…") : failure !== undefined ? t({ message: "Try again", context: "pwa" }) : t("Turn on notifications")}
      </button>
    </>
  ) : <CloseAction label={t("Close")} />;
  return (
    <Sheet title={granted ? t({ message: "Notifications are on", context: "pwa" }) : t({ message: "Turn on notifications", context: "pwa" })} onClose={onClose} actions={actions}>
      <div className="sheet-prose"><p>{body}</p></div>
      {failure !== undefined ? (
        <p className="field-error" role="alert">
          {t("Couldn't turn on notifications: {failure}. Tap “Try again”, and if that doesn't work, close the app and open it again.", { failure })}
        </p>
      ) : null}
    </Sheet>
  );
}

function CloseAction({ label }: { label: string }) {
  const close = useSheetClose();
  return <button type="button" className="btn btn-secondary" onClick={close} data-autofocus="">{label}</button>;
}
