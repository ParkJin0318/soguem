import { useEffect, useState, type ReactNode } from "react";
import QRCode from "qrcode";
import { FormRow, ToggleRow } from "../../core/designsystem/form.tsx";
import { Button, Card, ConfirmDialog, CopyButton, StatusDot, TextField } from "../../core/designsystem/kit.tsx";
import { useIntent, useTopic } from "../../core/data/hooks.ts";
import { REMOTE_INTENTS, REMOTE_TOPIC, type RemoteDevice, type RemotePushTestReply, type RemoteStatus } from "../../../shared/protocol/remote.ts";
import { intlLocale, t } from "../../../shared/i18n.ts";
import "./remote.css";

export interface RemoteFormValue {
  remoteAllowedLogins: string[];
  remoteAllowLocalhost: boolean;
}

type CheckState = "ok" | "missing" | "blocked";

const CHECK_LOOK: Record<CheckState, { role: "green" | "yellow" | "red"; label: string }> = {
  ok: { role: "green", label: t("Ready") },
  missing: { role: "yellow", label: t("Missing") },
  blocked: { role: "red", label: t("Blocked") },
};

interface Check {
  label: string;
  state: CheckState;
  detail: string;
  action?: "serve";
}

function checks(status: RemoteStatus): Check[] {
  const { tailscale, serve } = status;
  return [
    {
      label: t("Listener"),
      state: status.listening ? "ok" : "blocked",
      detail: status.listening
        ? t("Listening on 127.0.0.1:{port}.", { port: status.port })
        : (status.error ?? t("Not open yet.")),
    },
    {
      label: "PWA",
      state: status.pwaAvailable ? "ok" : "missing",
      detail: status.pwaAvailable
        ? t("A built PWA is available.")
        : t("The PWA isn't built yet. It's included in the app build."),
    },
    {
      label: "Tailscale",
      state: tailscale.installed && tailscale.loggedIn && tailscale.httpsEnabled ? "ok" : "missing",
      detail: !tailscale.installed ? t("Not installed. Install Tailscale and sign in.")
        : !tailscale.loggedIn ? (tailscale.error ?? t("Not signed in."))
        : `${tailscale.loginName ?? t("Signed in")} · ${tailscale.dnsName ?? t("Unknown name")}${tailscale.httpsEnabled ? "" : t(" · HTTPS certificates are off")}`,
    },
    {
      label: "serve",
      state: serve.funnel ? "blocked" : serve.configured ? "ok" : "missing",
      detail: serve.funnel ? t("Funnel is on, which blocks phone access. Turn Funnel off.")
        : serve.configured ? (serve.url ?? t("Registered"))
        : t("Not registered yet. This opens this Mac's phone listener over https inside the tailnet."),
      ...(!serve.configured && !serve.funnel && tailscale.loggedIn ? { action: "serve" as const } : {}),
    },
    {
      label: t("Phone"),
      state: tailscale.phones.length > 0 ? "ok" : "missing",
      detail: tailscale.phones.length === 0 ? t("The tailnet has no phone owned by this Mac's owner.")
        : tailscale.phones.map((phone) => `${phone.name}${phone.online ? "" : t(" (offline)")}`).join(", "),
    },
  ];
}

function CheckRow(props: { check: Check; action?: ReactNode }) {
  const look = CHECK_LOOK[props.check.state];
  return (
    <FormRow label={props.check.label}>
      <div className="remote-check">
        <span className="remote-check-mark"><StatusDot role={look.role} label={look.label} /></span>
        <span className="remote-check-detail text-body text-ink-secondary select-text">{props.check.detail}</span>
        {props.action !== undefined && <span className="remote-actions">{props.action}</span>}
      </div>
    </FormRow>
  );
}

function PwaQr(props: { url: string }) {
  const [svg, setSvg] = useState<string>();
  useEffect(() => {
    let live = true;
    QRCode.toString(props.url, { type: "svg", margin: 1, errorCorrectionLevel: "M" }).then((text) => { if (live) setSvg(text); }, () => undefined);
    return () => { live = false; };
  }, [props.url]);
  return svg === undefined ? null : <div className="remote-qr" role="img" aria-label={t("PWA address QR: {url}", { url: props.url })} dangerouslySetInnerHTML={{ __html: svg }} />;
}

function pairUrl(base: string, code: string | undefined): string {
  if (code === undefined) return base;
  try {
    const url = new URL(base);
    url.searchParams.set("pair", code);
    return url.toString();
  } catch {
    return base;
  }
}

function clock(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleTimeString(intlLocale(), { hour: "2-digit", minute: "2-digit" });
}

function lastSeen(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString(intlLocale(), { month: "numeric", day: "numeric", hour: "2-digit", minute: "2-digit" });
}

function DeviceRow(props: { device: RemoteDevice }) {
  const { device } = props;
  const test = useIntent(REMOTE_INTENTS.pushTest, `remote.push.test:${device.id}`);
  const remove = useIntent(REMOTE_INTENTS.deviceRemove, `remote.device.remove:${device.id}`);
  const [result, setResult] = useState<string>();
  const state = !device.subscribed ? t("Not subscribed to notifications")
    : device.lastError !== undefined ? t("Last push failed: {lastError}", { lastError: device.lastError })
    : t("Receives notifications");
  return (
    <FormRow label={device.label} hint={`${lastSeen(device.lastSeen)} · ${result ?? state}`}>
      <div className="remote-actions">
        <Button
          size="sm" disabled={!device.subscribed} pending={test.pending}
          onClick={() => void test.run({ deviceId: device.id }).then(
            (reply) => setResult((reply as RemotePushTestReply).ok ? t("Test push sent") : ((reply as RemotePushTestReply).error ?? t("Couldn't send"))),
            () => setResult(t("Couldn't send")),
          )}
        >
          {t("Test push")}
        </Button>
        <Button size="sm" variant="ghost" pending={remove.pending} onClick={() => void remove.run({ deviceId: device.id })}>{t({ message: "Remove", context: "remote" })}</Button>
      </div>
    </FormRow>
  );
}

function PairingCard(props: { status: RemoteStatus }) {
  const { status } = props;
  const pairing = status.pairing;
  const pairStart = useIntent(REMOTE_INTENTS.pairStart, "remote.pair.start");
  const url = status.serve.funnel ? undefined : status.serve.url;
  return (
    <Card title={t("Phone connection")}>
      {url !== undefined && (
        <FormRow
          label={t("PWA address")}
          hint={(pairing === undefined ? t("Scan the QR code with your phone's camera, open it in Safari and add it to your Home Screen.") : t("Scan the QR code with your phone's camera, open it in Safari and add it to your Home Screen. The QR code also carries the pairing code."))}
        >
          <div className="remote-address">
            <PwaQr url={pairUrl(url, pairing?.code)} />
            <span className="remote-url">
              <span className="text-body text-ink select-text">{url}</span>
              <CopyButton text={url} />
            </span>
          </div>
        </FormRow>
      )}
      <FormRow
        label={t("Pairing code")}
        hint={pairing !== undefined
          ? t("Valid until {expiresAt}. When soguem on your Home Screen asks for a code, enter this number.", { expiresAt: clock(pairing.expiresAt) })
          : t("Create one when you connect a phone or browser for the first time. Only paired devices can see and control sessions.")}
        help={t("A code is valid for 10 minutes and is discarded after five wrong tries. A paired device keeps a cookie holding a secret key.")}
      >
        {pairing !== undefined ? (
          <span className="remote-pair-code select-text" aria-label={t("Pairing code {code}", { code: pairing.code.split("").join(" ") })}>{pairing.code}</span>
        ) : (
          <div className="remote-actions">
            <Button size="sm" pending={pairStart.pending} onClick={() => void pairStart.run({})}>{t("Create pairing code")}</Button>
          </div>
        )}
      </FormRow>
    </Card>
  );
}

export function RemoteSettingsForm(props: { value: RemoteFormValue; onChange: (patch: Partial<RemoteFormValue>) => void }) {
  const { value, onChange } = props;
  const status = useTopic<RemoteStatus>(REMOTE_TOPIC);
  const serve = useIntent(REMOTE_INTENTS.serve, "remote.serve");
  const refresh = useIntent(REMOTE_INTENTS.refresh, "remote.refresh");
  const pairReset = useIntent(REMOTE_INTENTS.pairReset, "remote.pair.reset");
  const [confirmReset, setConfirmReset] = useState(false);

  return (
    <>
      <Card
        title={t("Connection status")}
        trailing={<Button size="sm" variant="ghost" pending={refresh.pending} onClick={() => void refresh.run({})}>{t("Check again")}</Button>}
      >
        {status === undefined ? (
          <div className="form-note">{t("Getting status from the server.")}</div>
        ) : checks(status).map((check) => (
          <CheckRow
            key={check.label} check={check}
            action={check.action === "serve" ? <Button size="sm" pending={serve.pending} onClick={() => void serve.run({})}>{t("Register")}</Button> : undefined}
          />
        ))}
      </Card>
      {status !== undefined && <PairingCard status={status} />}
      {status !== undefined && status.devices.length > 0 && (
        <Card title={t("Devices that receive notifications")}>
          {status.devices.map((device) => <DeviceRow key={device.id} device={device} />)}
          <div className="form-note">
            {t("Session notifications that show as banners on the Mac are also sent to subscribed devices. They aren't sent while you're viewing that session on the phone.")}
          </div>
        </Card>
      )}
      <Card title={t("Allowed access")}>
        <FormRow
          label={t("tailnet logins")}
          hint={t("Separate with commas. Leave empty to allow only this Mac's owner.")}
          help={t("Checked against the login that tailscale serve attaches to each request (Tailscale-User-Login). Tagged devices without a login and requests through Funnel are always blocked.")}
        >
          <TextField
            placeholder={status?.allowedLogins.join(", ") || "you@example.com"}
            value={value.remoteAllowedLogins.join(", ")}
            onChange={(text) => onChange({ remoteAllowedLogins: text.split(",").map((login) => login.trim()) })}
          />
        </FormRow>
        <ToggleRow
          label={t("Browser access from this Mac")}
          hint={t("Allows connections opened at 127.0.0.1 without going through serve.")}
          help={t("Use this to check the PWA on this Mac. This path also admits only browsers paired with a pairing code, and the Origin check blocks requests sent by other sites.")}
          checked={value.remoteAllowLocalhost}
          onChange={(remoteAllowLocalhost) => onChange({ remoteAllowLocalhost })}
        />
        <FormRow
          label={t("Paired devices")}
          hint={t("Disconnects every phone and browser. To use one again, pair it with a new pairing code.")}
        >
          <div className="remote-actions">
            <Button size="sm" pending={pairReset.pending} onClick={() => setConfirmReset(true)}>{t("Disconnect all…")}</Button>
          </div>
        </FormRow>
      </Card>
      <ConfirmDialog
        open={confirmReset} title={t("Disconnect all paired devices")} danger confirmLabel={t("Disconnect all")}
        message={t("Every phone and browser will need a new pairing code to get back in.")}
        onConfirm={() => void pairReset.run({})} onClose={() => setConfirmReset(false)}
      />
    </>
  );
}
