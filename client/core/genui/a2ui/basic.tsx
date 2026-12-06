import {
  BookOpen, Bug, CalendarDays, Check, CircleAlert, Code, Folder, GitPullRequest, Info, KeyRound, Link, MessageSquare, Mic, Palette, Smartphone,
  Sparkles, SquareKanban, SquareTerminal, Ticket, User, type LucideIcon,
} from "lucide-react";
import {
  Card, CheckboxInput, CheckboxList, CheckboxListItem, Divider, Grid, Heading, HStack, RadioList, RadioListItem, SelectableCard, Text,
  TextArea, TextInput, VStack,
} from "../../designsystem/ui/index.ts";
import type { JSONValue } from "../../../../shared/session/json-value.ts";
import type { A2UIComponent } from "../../../../shared/genui/a2ui/messages.ts";
import { Button, Markdown } from "../../designsystem/index.ts";
import { t } from "../../../../shared/i18n.ts";
import type { A2UIRegistry, A2UIRenderContext } from "./surface-view.tsx";

const ICONS: Record<string, LucideIcon> = {
  info: Info, check: Check, warning: CircleAlert, sparkles: Sparkles, folder: Folder, user: User, key: KeyRound, link: Link,
  code: Code, review: GitPullRequest, ticket: Ticket, board: SquareKanban, meeting: Mic, notes: BookOpen, calendar: CalendarDays,
  design: Palette, crash: Bug, chat: MessageSquare, terminal: SquareTerminal, device: Smartphone,
};

export function textOf(ctx: A2UIRenderContext, value: JSONValue | undefined): string {
  const resolved = ctx.read(value);
  return typeof resolved === "string" ? resolved : typeof resolved === "number" ? String(resolved) : "";
}

const GAPS = { small: 1.5, medium: 3, large: 5 } as const;

function gapOf(component: A2UIComponent): (typeof GAPS)[keyof typeof GAPS] {
  return typeof component.gap === "string" && component.gap in GAPS ? GAPS[component.gap as keyof typeof GAPS] : GAPS.medium;
}

export function ActionButton(props: { component: A2UIComponent; ctx: A2UIRenderContext; label: string }) {
  const { component, ctx } = props;
  return (
    <Button
      variant={component.variant === "primary" ? "primary" : "default"}
      disabled={ctx.locked || ctx.busy}
      pending={ctx.pressing === component.id}
      onClick={() => ctx.press(component.id)}
    >
      {props.label}
    </Button>
  );
}

interface Option {
  value: string;
  label: string;
  description?: string;
  icon?: LucideIcon;
}

function optionsOf(component: A2UIComponent): Option[] {
  const options = Array.isArray(component.options) ? component.options : [];
  return options.flatMap((option) => {
    if (option === null || typeof option !== "object" || Array.isArray(option)) return [];
    const { value, label, description, icon } = option;
    if (typeof value !== "string" || typeof label !== "string") return [];
    const Icon = typeof icon === "string" ? ICONS[icon] : undefined;
    return [{ value, label, ...(typeof description === "string" ? { description } : {}), ...(Icon === undefined ? {} : { icon: Icon }) }];
  });
}

function ChoicePicker(props: { component: A2UIComponent; ctx: A2UIRenderContext }) {
  const { component, ctx } = props;
  const multiple = component.selection !== "single";
  const current = ctx.bound(component);
  const chosen = new Set(multiple ? (Array.isArray(current) ? current.filter((entry): entry is string => typeof entry === "string") : []) : typeof current === "string" ? [current] : []);
  const label = textOf(ctx, component.label);
  const options = optionsOf(component);
  const order = (values: ReadonlySet<string>) => options.map((option) => option.value).filter((value) => values.has(value));
  const pick = (value: string) => {
    if (!multiple) {
      ctx.bind(component, value);
      return;
    }
    const next = new Set(chosen);
    if (next.has(value)) next.delete(value);
    else next.add(value);
    ctx.bind(component, order(next));
  };

  if (options.some((option) => option.icon !== undefined)) {
    return (
      <VStack gap={2} role="group" aria-label={label || undefined}>
        {label !== "" && <Text type="label" color="secondary">{label}</Text>}
        <Grid columns={{ minWidth: 168 }} gap={2}>
          {options.map((option) => {
            const Icon = option.icon;
            const on = chosen.has(option.value);
            return (
              <SelectableCard key={option.value} label={option.label} isSelected={on} isDisabled={ctx.locked} padding={3} onChange={() => pick(option.value)}>
                <VStack gap={2}>
                  <span className="a2ui-tile-icon" data-on={on || undefined}>{Icon !== undefined && <Icon size={16} />}</span>
                  <VStack gap={0.5}>
                    <Text type="label" className="a2ui-keep">{option.label}</Text>
                    {option.description !== undefined && <Text type="supporting" color="secondary" className="a2ui-keep">{option.description}</Text>}
                  </VStack>
                </VStack>
              </SelectableCard>
            );
          })}
        </Grid>
      </VStack>
    );
  }
  if (multiple) {
    return (
      <CheckboxList
        label={label || t("Choose")} isLabelHidden={label === ""} density="compact" isDisabled={ctx.locked}
        value={order(chosen)} onChange={(values) => ctx.bind(component, order(new Set(values)))}
      >
        {options.map((option) => <CheckboxListItem key={option.value} value={option.value} label={option.label} description={option.description} />)}
      </CheckboxList>
    );
  }
  return (
    <RadioList
      label={label || t("Choose")} isLabelHidden={label === ""} isDisabled={ctx.locked}
      value={typeof current === "string" ? current : ""} onChange={(value) => ctx.bind(component, value)}
    >
      {options.map((option) => <RadioListItem key={option.value} value={option.value} label={option.label} description={option.description} />)}
    </RadioList>
  );
}

function Field(props: { component: A2UIComponent; ctx: A2UIRenderContext }) {
  const { component, ctx } = props;
  const value = ctx.bound(component);
  const text = typeof value === "string" ? value : "";
  const label = textOf(ctx, component.label);
  const shared = {
    label: label || t("Input"), isLabelHidden: label === "", value: text, isDisabled: ctx.locked, width: "100%",
    ...(typeof component.placeholder === "string" ? { placeholder: component.placeholder } : {}),
    onChange: (next: string) => ctx.bind(component, next),
  } as const;
  return component.multiline === true ? <TextArea {...shared} rows={3} /> : <TextInput {...shared} />;
}

export const BASIC_RENDERERS: A2UIRegistry = {
  Column: ({ component, ctx }) => <VStack className="a2ui-column" gap={gapOf(component)}>{ctx.children(component)}</VStack>,
  Row: ({ component, ctx }) => <HStack className="a2ui-row" gap={gapOf(component)} vAlign="center" wrap="wrap">{ctx.children(component)}</HStack>,
  Card: ({ component, ctx }) => {
    const title = textOf(ctx, component.title);
    return (
      <Card className="a2ui-card" variant="muted" padding={4}>
        <VStack gap={3}>
          {title !== "" && <Heading level={4}>{title}</Heading>}
          {ctx.children(component)}
        </VStack>
      </Card>
    );
  },
  Divider: () => <Divider />,
  Text: ({ component, ctx }) => {
    const text = textOf(ctx, component.text);
    const variant = typeof component.variant === "string" ? component.variant : "body";
    if (variant === "heading") return <Heading level={3} className="a2ui-keep">{text}</Heading>;
    if (variant === "caption") return <Text type="supporting" color="secondary" as="div">{text}</Text>;
    return <div className="a2ui-text"><Markdown source={text} /></div>;
  },
  Icon: ({ component }) => {
    const Icon = ICONS[typeof component.name === "string" ? component.name : ""] ?? Info;
    return <Icon className="a2ui-icon" size={16} />;
  },
  Button: ({ component, ctx }) => <ActionButton component={component} ctx={ctx} label={textOf(ctx, component.label) || t("Next")} />,
  ChoicePicker: (props) => <ChoicePicker {...props} />,
  TextField: (props) => <Field {...props} />,
  CheckBox: ({ component, ctx }) => (
    <CheckboxInput
      label={textOf(ctx, component.label) || t("Choose")} value={ctx.bound(component) === true} isDisabled={ctx.locked}
      onChange={(next) => ctx.bind(component, next)}
    />
  ),
};
