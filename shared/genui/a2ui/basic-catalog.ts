import { z } from "zod";
import { actionProp, bindingProp, childrenProp, dynamicStringProp, type A2UIComponentSpec } from "./catalog.ts";

export const A2UI_ICONS = [
  "info", "check", "warning", "sparkles", "folder", "user", "key", "link",
  "code", "review", "ticket", "board", "meeting", "notes", "calendar", "design", "crash", "chat", "terminal", "device",
] as const;

const gap = z.enum(["small", "medium", "large"]).optional();

export const BASIC_COMPONENTS: Readonly<Record<string, A2UIComponentSpec>> = {
  Column: {
    signature: "{children:[id], gap?: small|medium|large}", description: "자식을 위에서 아래로 쌓는다. 화면의 뿌리로 흔히 쓴다",
    props: z.object({ children: childrenProp, gap }), container: true,
  },
  Row: {
    signature: "{children:[id], gap?: small|medium|large}", description: "자식을 옆으로 늘어놓는다. 단추 줄에 쓴다",
    props: z.object({ children: childrenProp, gap }), container: true,
  },
  Card: {
    signature: "{children:[id], title?}", description: "자식을 테두리 안에 묶는다",
    props: z.object({ children: childrenProp, title: dynamicStringProp.optional() }), container: true,
  },
  Divider: { signature: "{}", description: "가는 가로 선", props: z.object({}) },
  Text: {
    signature: "{text, variant?: heading|body|caption}", description: "글. 마크다운의 굵게·목록·링크를 쓸 수 있다",
    props: z.object({ text: dynamicStringProp, variant: z.enum(["heading", "body", "caption"]).optional() }),
  },
  Icon: {
    signature: `{name: ${A2UI_ICONS.join("|")}}`, description: "작은 아이콘",
    props: z.object({ name: z.enum(A2UI_ICONS) }),
  },
  Button: {
    signature: "{label, variant?: primary|secondary, action:{event:{name, context?:{키:{path}}}}}",
    description: "누르면 사건을 보낸다. 맥락의 경로는 보낼 때 그 값으로 풀린다. 화면마다 primary 는 하나",
    props: z.object({ label: dynamicStringProp, variant: z.enum(["primary", "secondary"]).optional(), action: actionProp }),
    emitsAction: true,
  },
  ChoicePicker: {
    signature: `{label?, selection: single|multiple, options:[{value, label, description?, icon?: ${A2UI_ICONS.join("|")}}], value:{path}}`,
    description: "선택지 고르기. 값은 single 이면 글자, multiple 이면 글자 배열이다. 선택지에 icon 을 달면 큰 타일로 그린다",
    props: z.object({
      label: dynamicStringProp.optional(),
      selection: z.enum(["single", "multiple"]),
      options: z.array(z.object({
        value: z.string().min(1), label: z.string().min(1), description: z.string().optional(),
        icon: z.string().max(40).optional(),
      })).min(1).max(12),
      value: bindingProp,
    }),
  },
  TextField: {
    signature: "{label, value:{path}, placeholder?, multiline?: boolean}", description: "글 입력",
    props: z.object({ label: dynamicStringProp, value: bindingProp, placeholder: z.string().optional(), multiline: z.boolean().optional() }),
  },
  CheckBox: {
    signature: "{label, value:{path}}", description: "켜고 끄기. 값은 true·false",
    props: z.object({ label: dynamicStringProp, value: bindingProp }),
  },
};
