import { Fragment, useEffect, useRef, type CSSProperties } from "react";
import { Avatar, AvatarGroup, AvatarGroupOverflow, CheckboxInput, Code, Link, Text, type AvatarSize } from "../../core/designsystem/ui/index.ts";
import { Button } from "../../core/designsystem/index.ts";
import type { GitCommitPerson, GitFileStatus, GitInclusion, GitTextToken } from "../../../shared/protocol/git.ts";
import { t } from "../../../shared/i18n.ts";

export function FileName(props: { path: string; oldPath?: string }) {
  const at = props.path.lastIndexOf("/");
  return (
    <span className="git-file-path truncate">
      {props.oldPath !== undefined && <span className="git-file-old">{props.oldPath} → </span>}
      {at >= 0 && <span className="git-file-folder">{props.path.slice(0, at + 1)}</span>}
      {props.path.slice(at + 1)}
    </span>
  );
}

export function IncludeBox(props: { state: GitInclusion; disabled?: boolean; label: string; onChange: (include: boolean) => void }) {
  return (
    <span className="git-check" onClick={(event) => event.stopPropagation()}>
      <CheckboxInput
        size="sm" label={props.label} isLabelHidden isDisabled={props.disabled === true}
        value={props.state === "all" ? true : props.state === "none" ? false : "indeterminate"} onChange={() => props.onChange(props.state !== "all")}
      />
    </span>
  );
}

const STATUS_LETTER: Record<GitFileStatus, string> = { added: "A", untracked: "U", modified: "M", deleted: "D", renamed: "R", copied: "C", conflicted: "!" };

export function StatusMark(props: { status: GitFileStatus; label: string }) {
  return <span className="git-status" data-status={props.status} title={props.label} aria-label={props.label} role="img">{STATUS_LETTER[props.status]}</span>;
}

const failing = new Map<string, number>();
const RETRY_MS = 5 * 60 * 1000;

export function PersonAvatar(props: { name: string; src?: string; size?: AvatarSize; title?: string }) {
  const failedAt = props.src === undefined ? undefined : failing.get(props.src);
  const src = props.src !== undefined && (failedAt === undefined || Date.now() - failedAt > RETRY_MS) ? props.src : undefined;
  return (
    <Avatar
      className="git-avatar" name={props.name} size={props.size ?? 24} tooltip={props.title ?? false}
      {...(src !== undefined ? { src, onError: () => { failing.set(src, Date.now()); } } : {})}
    />
  );
}

export const STACKED = 3;

function personTitle(person: GitCommitPerson): string {
  return `${person.name} <${person.email}> · ${person.role}`;
}

export function AvatarStack(props: { people: readonly GitCommitPerson[]; size?: AvatarSize }) {
  const size = props.size ?? 24;
  const overflow = props.people.length > STACKED;
  const shown = overflow ? props.people.slice(0, STACKED - 1) : props.people;
  const hidden = props.people.slice(shown.length);
  return (
    <AvatarGroup className="git-avatar-stack" size={size}>
      {shown.map((person) => (
        <PersonAvatar
          key={`${person.name}\0${person.email}`} name={person.name} size={size} title={personTitle(person)}
          {...(person.avatar !== undefined ? { src: person.avatar } : {})}
        />
      ))}
      {overflow && <AvatarGroupOverflow count={hidden.length} {...({ title: hidden.map(personTitle).join("\n") } as object)} />}
    </AvatarGroup>
  );
}

export function RichText(props: { tokens: readonly GitTextToken[] }) {
  return (
    <>
      {props.tokens.map((token, index) => (
        <Fragment key={index}>
          {token.href === undefined ? token.text : <Link href={token.href} target="_blank" rel="noreferrer" tooltip={token.href}>{token.text}</Link>}
        </Fragment>
      ))}
    </>
  );
}

export function listStep(event: { key: string; metaKey: boolean; ctrlKey: boolean; altKey: boolean }, current: number, count: number, page = 10): number | undefined {
  if (count === 0 || event.metaKey || event.ctrlKey || event.altKey) return undefined;
  const last = count - 1;
  const at = current < 0 ? undefined : Math.min(current, last);
  switch (event.key) {
    case "ArrowDown": return at === undefined ? 0 : Math.min(last, at + 1);
    case "ArrowUp": return at === undefined ? last : Math.max(0, at - 1);
    case "PageDown": return Math.min(last, (at ?? -1) + page);
    case "PageUp": return Math.max(0, (at ?? count) - page);
    case "Home": return 0;
    case "End": return last;
    default: return undefined;
  }
}

export function isMenuKey(event: { key: string; shiftKey: boolean }): boolean {
  return event.key === "ContextMenu" || (event.shiftKey && event.key === "F10");
}

export function useListKeys(count: number, current: number, onPick: (index: number) => void) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [current]);
  return {
    ref, tabIndex: 0,
    onKeyDown: (event: React.KeyboardEvent) => {
      const next = listStep(event, current, count);
      if (next === undefined) return;
      event.preventDefault();
      onPick(next);
    },
  };
}

export function PlannedPath(props: { location: string; blocked: boolean; onChange?: () => void }) {
  return (
    <div className="git-planned-path" data-blocked={props.blocked}>
      <Text type="supporting" color="secondary">{t("Will be created at")}</Text>
      <Code color="secondary" className="git-planned-path-value truncate" {...({ title: props.location } as object)}>{props.location}</Code>
      {props.onChange !== undefined && <Button size="sm" variant="ghost" onClick={props.onChange}>{t("Change…")}</Button>}
    </div>
  );
}

export function withClass(props: { className?: string; style?: CSSProperties }, className: string): { className: string; style?: CSSProperties } {
  return { className: [className, props.className].filter(Boolean).join(" "), ...(props.style !== undefined ? { style: props.style } : {}) };
}

export function absolute(root: string, path: string): string {
  return `${root.replace(/\/$/, "")}/${path}`;
}
