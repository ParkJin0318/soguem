import { useState } from "react";
import { Banner } from "../../core/designsystem/ui/index.ts";
import { Card } from "../../core/designsystem/ui/index.ts";
import { Heading } from "../../core/designsystem/ui/index.ts";
import { Token } from "../../core/designsystem/ui/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import type { AppUpdateStateValue } from "../../../shared/protocol/app.ts";
import { Button, InlineError, Spinner } from "../../core/designsystem/index.ts";
import { useIntent, useTopic } from "../../core/data/hooks.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

export function UpdateCard() {
  const update = useTopic<AppUpdateStateValue>("app.update");
  const check = useIntent("app.update.check", "app.update.check");
  const restart = useIntent("app.update.restart", "app.update.restart");
  const [error, setError] = useState<string | undefined>();
  if (update === undefined) return null;
  const failed = update.status === "failed";
  const working = update.status === "checking" || update.status === "downloading";
  const fail = (reason: unknown) => setError(errorMessage(reason));
  return (
    <Card className="settings-update" padding={4} aria-label={t("Updates")}>
      <div className="settings-update-row">
        <div className="settings-update-text">
          <span className="settings-update-title">
            <Heading level={4} accessibilityLevel={3}>{t("Updates")}</Heading>
            {update.canRestart && <Token size="sm" color="blue" label={t("Downloaded")} />}
          </span>
          <Text as="div" type="body" color="secondary" hasTabularNumbers className="selectable">{update.current}</Text>
          {!failed && update.detail !== "" && <Text as="div" type="body" className="selectable">{update.detail}</Text>}
        </div>
        <div className="settings-update-actions">
          {working && <Spinner size={14} />}
          {update.canCheck && (
            <Button variant={update.canRestart ? "ghost" : "default"} pending={check.pending} onClick={() => { setError(undefined); check.run({}).catch(fail); }}>{t("Check now")}</Button>
          )}
          {update.canRestart && (
            <Button
              variant="primary" pending={restart.pending}
              onClick={() => {
                setError(undefined);
                restart.run({}).then(() => window.soguemShell?.quitApp?.(), fail);
              }}
            >
              {t("Restart to update")}
            </Button>
          )}
        </div>
      </div>
      {failed && <Banner status="error" title={<span className="selectable">{update.detail}</span>} />}
      {error && <InlineError message={error} />}
    </Card>
  );
}
