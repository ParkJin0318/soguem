import { Bell, BellOff, BellRing, Smartphone } from "lucide-react";
import { t } from "../../../../shared/i18n.ts";
import { deviceId, isStandalone } from "../device.ts";
import { usePushSetup } from "../hooks.ts";
import { usePushError, type PushSupport } from "../push.ts";
import { Icon } from "./icons.tsx";
import { PageHeader } from "./PageHeader.tsx";

const SUPPORT: Record<PushSupport, { title: string; detail: string; icon: typeof Bell; tone: string }> = {
  unsupported: {
    title: t("This browser can't receive web push"),
    detail: t("Open the soguem you added to the Home Screen from Safari on iPhone or iPad."),
    icon: BellOff, tone: "",
  },
  needsInstall: {
    title: t("Add it to the Home Screen to get notifications"),
    detail: t("Install it with “Add to Home Screen” in Safari's Share menu, then open it from that icon (iOS 16.4 or later)."),
    icon: Smartphone, tone: "warning",
  },
  default: { title: t("Notifications are off"), detail: t("Turn them on to get approval requests on the Lock Screen."), icon: Bell, tone: "" },
  granted: { title: t("Notifications are on"), detail: t("Approval requests, questions and finished turns come to this device."), icon: BellRing, tone: "success" },
  denied: { title: t("You denied notifications"), detail: t("Turn on soguem under Notifications in the Settings app to get them again."), icon: BellOff, tone: "danger" },
};

const UNSUBSCRIBED = {
  title: t("Notifications aren't arriving"),
  detail: t("Permission is granted, but this device's subscription isn't registered."),
  icon: BellOff, tone: "danger",
};

export function Settings() {
  const pushError = usePushError();
  const { support, busy, failure, ready, enable, test } = usePushSetup();
  const problem = failure ?? pushError;
  const unsubscribed = support === "granted" && problem !== undefined;
  const status = unsubscribed ? UNSUBSCRIBED : SUPPORT[support];
  const enableLabel = unsubscribed ? t("Register again") : t("Turn on notifications");

  return (
    <div className="page settings-page">
      <PageHeader bare />
      <div className="settings-scroll">
        <div className="settings-column">
          <div className="settings-head">
            <h1 className="settings-title">{t("Settings")}</h1>
            <p className="settings-lead">
              {t("These apply to this device only. Choose which tailnet logins to let in and remove devices in soguem settings on the Mac.")}
            </p>
          </div>

          <section className="settings-group" aria-labelledby="push-head">
            <h2 id="push-head" className="settings-group-title">{t("Notifications")}</h2>
            <div className="settings-rows">
              <div className="setting-row">
                <div className="setting-text">
                  <span className={`setting-name ${status.tone}`}><Icon icon={status.icon} className="small" />{status.title}</span>
                  <span className="setting-desc">{status.detail}</span>
                </div>
                {(support === "default" || unsubscribed) && ready ? (
                  <button type="button" className="btn btn-primary" aria-disabled={busy || undefined} onClick={enable}>
                    {busy ? <span className="spinner" aria-hidden="true" /> : null}{busy ? (unsubscribed ? t("Registering…") : t("Turning on…")) : enableLabel}
                  </button>
                ) : null}
                {support === "granted" && !unsubscribed ? (
                  <button type="button" className="btn" aria-disabled={busy || undefined} onClick={test}>
                    {busy ? <span className="spinner" aria-hidden="true" /> : null}{t("Test notification")}
                  </button>
                ) : null}
              </div>
            </div>
            {problem !== undefined ? (
              <p className="field-error" role="alert">
                {(unsubscribed ? t("Couldn't turn on notifications: {problem}. Tap “{enableLabel}”, and if that doesn't work, close the app and open it again.", { problem, enableLabel }) : t({ message: "Couldn't turn on notifications: {problem}. Tap “{enableLabel}”, and if that doesn't work, close the app and open it again.", context: "pwa" }, { problem, enableLabel }))}
              </p>
            ) : null}
            <p className="settings-note">{t("Notifications for the session you're viewing don't come to this device.")}</p>
          </section>

          <section className="settings-group" aria-labelledby="device-head">
            <h2 id="device-head" className="settings-group-title">{t("This device")}</h2>
            <dl className="settings-rows">
              <div className="setting-row"><dt className="setting-name">{t("Installed as")}</dt><dd className="setting-value">{isStandalone() ? t("Home Screen app") : t("Browser tab")}</dd></div>
              <div className="setting-row"><dt className="setting-name">{t("Device ID")}</dt><dd className="setting-value mono">{deviceId().slice(0, 12)}</dd></div>
              <div className="setting-row"><dt className="setting-name">Mac</dt><dd className="setting-value mono"><bdi>{location.host}</bdi></dd></div>
            </dl>
          </section>

          <section className="settings-group" aria-labelledby="keys-head">
            <h2 id="keys-head" className="settings-group-title">{t("Keyboard shortcuts")}</h2>
            <p className="settings-group-desc">{t("For iPad with a hardware keyboard.")}</p>
            <dl className="settings-rows">
              <div className="setting-row"><dt className="setting-name">{t("Send")}</dt><dd className="setting-value"><kbd>⌘</kbd><kbd>↩</kbd></dd></div>
              <div className="setting-row"><dt className="setting-name">{t("Stop the running turn")}</dt><dd className="setting-value"><kbd>Esc</kbd></dd></div>
              <div className="setting-row"><dt className="setting-name">{t("Previous or next session")}</dt><dd className="setting-value"><kbd>⌘</kbd><kbd>[</kbd> <kbd>⌘</kbd><kbd>]</kbd></dd></div>
              <div className="setting-row"><dt className="setting-name">{t("New session")}</dt><dd className="setting-value"><kbd>⌥</kbd><kbd>N</kbd></dd></div>
            </dl>
          </section>
        </div>
      </div>
    </div>
  );
}
