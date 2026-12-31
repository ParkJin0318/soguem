use std::rc::Rc;

use agent_drivers::{AppTool, ToolExtras, tool_error, tool_text, tool_with};
use jskit::rt::LocalFuture;
use jskit::{Result, Value};
use serde::Deserialize;
use shared_content::{A2UICatalog, A2UISurfaces, RenderCheck, validate_render};
use zodlite::{array, shape, unknown};

pub const A2UI_RENDER_TOOL: &str = "render";

#[derive(Clone)]
pub struct A2UIRenderToolInit {
    pub catalog: Rc<dyn Fn() -> A2UICatalog>,
    pub surfaces: Rc<dyn Fn() -> A2UISurfaces>,
    pub guard: Option<Rc<dyn Fn(&[Value]) -> Vec<String>>>,
    pub accept: Rc<dyn Fn(RenderCheck) -> LocalFuture<Result<String>>>,
    pub settled: Option<Rc<dyn Fn()>>,
}

const DESCRIPTION: &str = "화면을 대화 안에 띄운다. 인자는 A2UI v0.9 메시지 배열(createSurface·updateComponents·updateDataModel·deleteSurface)이다.
부품은 카탈로그에 있는 것만 쓴다. 받지 않으면 고칠 것을 돌려준다 — 그대로 고쳐 다시 부른다.
사람이 화면의 단추를 누르면 그 사건(action)이 다음 메시지로 온다.";

const MESSAGES: &str = "A2UI v0.9 메시지 배열 — 화면을 열고(createSurface) 값을 채우고(updateDataModel) 부품을 둔다(updateComponents)";

#[derive(Deserialize)]
struct RenderArgs {
    messages: Vec<Value>,
}

struct Settle(Option<Rc<dyn Fn()>>);

impl Drop for Settle {
    fn drop(&mut self) {
        if let Some(settled) = &self.0 {
            settled();
        }
    }
}

pub fn a2ui_render_tool(init: A2UIRenderToolInit) -> AppTool {
    let input = shape! { "messages": array(unknown()).describe(MESSAGES) };
    let extras = ToolExtras { always_load: true, ..ToolExtras::default() };
    tool_with(A2UI_RENDER_TOOL, DESCRIPTION, input, extras, move |RenderArgs { messages }: RenderArgs| {
        let init = init.clone();
        async move {
            let _settle = Settle(init.settled.clone());
            let guarded = init.guard.as_ref().map(|guard| guard(&messages)).unwrap_or_default();
            if !guarded.is_empty() {
                return Ok(refused(&guarded));
            }
            let result = validate_render(&(init.catalog)(), &(init.surfaces)(), &messages);
            if !result.errors.is_empty() {
                return Ok(refused(&result.errors));
            }
            Ok(tool_text((init.accept)(result).await?))
        }
    })
}

fn refused(errors: &[String]) -> agent_drivers::ToolResult {
    let listed = errors.iter().map(|error| format!("- {error}")).collect::<Vec<_>>().join("\n");
    tool_error(format!("화면을 받지 않았습니다. 고칠 것:\n{listed}"))
}
