import { tool, toolText, type AppTool } from "../../../drivers/index.ts";
import { z } from "zod";
import { validateRender, type A2UICatalog, type RenderCheck } from "../../../shared/genui/a2ui/catalog.ts";
import type { A2UISurfaces } from "../../../shared/genui/a2ui/surface.ts";

export const A2UI_RENDER_TOOL = "render";

export interface A2UIRenderToolInit {
  catalog(): A2UICatalog;
  surfaces(): A2UISurfaces;
  guard?(raw: readonly unknown[]): string[];
  accept(result: RenderCheck): string | Promise<string>;
  settled?(): void;
}

const DESCRIPTION = [
  "화면을 대화 안에 띄운다. 인자는 A2UI v0.9 메시지 배열(createSurface·updateComponents·updateDataModel·deleteSurface)이다.",
  "부품은 카탈로그에 있는 것만 쓴다. 받지 않으면 고칠 것을 돌려준다 — 그대로 고쳐 다시 부른다.",
  "사람이 화면의 단추를 누르면 그 사건(action)이 다음 메시지로 온다.",
].join("\n");

const INPUT = {
  messages: z.array(z.unknown()).describe("A2UI v0.9 메시지 배열 — 화면을 열고(createSurface) 값을 채우고(updateDataModel) 부품을 둔다(updateComponents)"),
};

export function a2uiRenderTool(init: A2UIRenderToolInit): AppTool {
  return tool(A2UI_RENDER_TOOL, DESCRIPTION, INPUT, async (args) => {
    try {
      const raw = Array.isArray(args.messages) ? args.messages : [];
      const guarded = init.guard?.(raw) ?? [];
      const result = guarded.length > 0 ? undefined : validateRender(init.catalog(), init.surfaces(), raw);
      const errors = guarded.length > 0 ? guarded : result?.errors ?? [];
      if (result === undefined || errors.length > 0) {
        return toolText(`화면을 받지 않았습니다. 고칠 것:\n${errors.map((error) => `- ${error}`).join("\n")}`, true);
      }
      return toolText(await init.accept(result));
    } finally {
      init.settled?.();
    }
  }, { alwaysLoad: true });
}
