import { useState, type FormEvent } from "react";
import { pair, type PairAttempt } from "../pair.ts";
import { AppMark } from "./AppMark.tsx";
import { t } from "../../../../shared/i18n.ts";

const FAILURE: Record<Exclude<PairAttempt, "paired">, string> = {
  wrong: t("The code doesn't match. Check the digits shown on the Mac. After five wrong tries you need to make a new code."),
  expired: t("No code is available. Make a new pairing code on the Mac."),
  offline: t("Can't reach the Mac. Make sure the Mac is awake and Tailscale is on."),
};

export function Pair({ initialFailure, onPaired }: { initialFailure?: PairAttempt; onPaired: () => void }) {
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<PairAttempt | undefined>(initialFailure === "paired" ? undefined : initialFailure);
  const ready = /^\d{6}$/.test(code) && !busy;

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!ready) return;
    setBusy(true);
    void pair(code).then((result) => {
      setBusy(false);
      if (result === "paired") onPaired();
      else setFailure(result);
    });
  };

  return (
    <div className="pair-page">
      <form className="pair-column" onSubmit={submit}>
        <div className="settings-head">
          <AppMark />
          <h1 className="settings-title">{t("Connect to the Mac")}</h1>
          <p className="settings-lead">
            {t("Enter the six-digit number from soguem settings → Phone remote → “Create pairing code” on the Mac. Once connected, this device stays connected.")}
          </p>
        </div>
        <div>
          <label className="field-label" htmlFor="pair-code">{t("Pairing code")}</label>
          <input
            id="pair-code" className="field-input pair-code" inputMode="numeric" autoComplete="one-time-code" maxLength={6} autoFocus
            value={code} aria-invalid={failure === "wrong" || undefined}
            onChange={(event) => {
              setCode(event.target.value.replace(/\D/g, "").slice(0, 6));
              setFailure(undefined);
            }}
          />
          {failure !== undefined && failure !== "paired" ? <p className="field-error" role="alert">{FAILURE[failure]}</p> : null}
        </div>
        <button type="submit" className="btn btn-primary block large" aria-disabled={!ready || undefined}>
          {busy ? <span className="spinner" aria-hidden="true" /> : null}{busy ? t("Connecting…") : t({ message: "Connect", context: "pwa" })}
        </button>
      </form>
    </div>
  );
}
