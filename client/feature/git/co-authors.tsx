import { useMemo } from "react";
import { Token, Tokenizer, TypeaheadItem, type SearchableItem, type SearchSource } from "../../core/designsystem/ui/index.ts";
import { GIT_INTENTS, type GitIdentity } from "../../../shared/protocol/git.ts";
import { useCore } from "../../core/data/hooks.ts";
import { PersonAvatar } from "./parts.tsx";
import { t } from "../../../shared/i18n.ts";

const QUERY_DELAY_MS = 120;

interface Person extends SearchableItem<GitIdentity> {
  auxiliaryData: GitIdentity;
}

const toPerson = (identity: GitIdentity): Person => ({ id: identity.email.toLowerCase(), label: identity.name, auxiliaryData: identity });

const avatar = (person: Person, size: 16 | 20) => (
  <PersonAvatar name={person.label} size={size} {...(person.auxiliaryData.avatar !== undefined ? { src: person.auxiliaryData.avatar } : {})} />
);

export function CoAuthorField(props: {
  authors: readonly GitIdentity[];
  onChange: (authors: GitIdentity[]) => void;
  onSubmit: () => void;
  disabled?: boolean;
  autoFocus?: boolean;
}) {
  const client = useCore();
  const source = useMemo<SearchSource<Person>>(() => {
    const ask = (query: string) => client.intent<GitIdentity[]>(GIT_INTENTS.coAuthors, { query }).then((found) => found.map(toPerson), () => []);
    return { search: ask, bootstrap: () => ask("") };
  }, [client]);
  const value = useMemo(() => props.authors.map(toPerson), [props.authors]);
  return (
    <Tokenizer
      label={t("Co-authors")} isLabelHidden size="sm" width="100%" presentation="popover"
      placeholder={t("Co-authors: name or name <email>")}
      searchSource={source} value={value} onChange={(people) => props.onChange(people.map((person) => person.auxiliaryData))}
      hasEntriesOnFocus debounceMs={QUERY_DELAY_MS} emptySearchText={t("No matching people.")} hasAutoFocus={props.autoFocus === true} isDisabled={props.disabled === true}
      renderItem={(person) => <TypeaheadItem item={person} icon={avatar(person, 20)} description={person.auxiliaryData.email} />}
      renderToken={(person, onRemove) => (
        <Token
          size="sm" label={person.label} icon={avatar(person, 16)} onRemove={onRemove} isDisabled={props.disabled === true}
          {...({ title: `${person.label} <${person.auxiliaryData.email}>` } as object)}
        />
      )}
      onKeyDown={(event) => {
        if (event.key !== "Enter" || !event.metaKey || event.nativeEvent.isComposing) return;
        event.preventDefault();
        props.onSubmit();
      }}
    />
  );
}
