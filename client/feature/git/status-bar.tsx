import { CloudOff, FolderOpen, RefreshCw } from "lucide-react";
import { Button as PathButton, LayoutFooter, Text, Toolbar } from "../../core/designsystem/ui/index.ts";
import type { GitRepositoryValue, GitStateValue } from "../../../shared/protocol/git.ts";
import { Spinner } from "../../core/designsystem/index.ts";
import { t } from "../../../shared/i18n.ts";

export function StatusBar(props: { state: GitStateValue; repository: GitRepositoryValue | undefined }) {
  const { repository } = props;
  const shell = window.soguemShell;
  if (repository === undefined || repository.error !== undefined) return null;
  const worktree = repository.worktrees.find((item) => item.current);
  const location = worktree?.location ?? props.state.repositories.find((item) => item.id === props.state.selectedID)?.location ?? repository.id;
  const busy = repository.busy;
  return (
    <LayoutFooter padding={0} hasDivider={false} label={t("Repository status")}>
      <Toolbar
        className="git-status-bar" label={t("Repository status")} size="sm" gap={2} dividers={["top"]}
        startContent={(
          <span className="git-status-item" role="status" aria-live="polite">
            {busy !== undefined ? <Spinner size={12} /> : repository.remote.kind === "none" ? <CloudOff size={12} /> : <RefreshCw size={12} />}
            <Text type="supporting" color="secondary" maxLines={1}>{busy ?? repository.remote.detail}</Text>
          </span>
        )}
        endContent={shell !== undefined ? (
          <PathButton
            className="git-status-path" variant="ghost" size="xs" label={location} tooltip={t("Show in Finder")}
            icon={<FolderOpen size={12} />} onClick={() => shell.revealPath(repository.id)}
          />
        ) : (
          <span className="git-status-item" title={repository.id}>
            <FolderOpen size={12} />
            <Text type="supporting" color="secondary" maxLines={1}>{location}</Text>
          </span>
        )}
      />
    </LayoutFooter>
  );
}
