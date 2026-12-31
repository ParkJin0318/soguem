use std::rc::Rc;

use futures::future::LocalBoxFuture;
use indexmap::IndexMap;
use serde_json::Value;
use shared_content::{A2UIComponent, A2UISurface, ROOT_COMPONENT_ID, bound_path, child_ids, read_dynamic, write_pointer};
use ui_base::prelude::*;

use crate::ui::{Badge, BadgeVariant, Skeleton, Text, TextType, VStack, layout::use_provided};

pub type A2UIRenderer = fn(&A2UIComponent, &A2UIRenderContext) -> Element;
pub type A2UIRegistry = IndexMap<&'static str, A2UIRenderer>;
pub type A2UIActionReply = LocalBoxFuture<'static, jskit::Result<()>>;

#[derive(Clone, Debug, PartialEq)]
pub struct A2UIPress {
    pub component_id: String,
    pub data_model: Value,
}

#[derive(Clone, PartialEq)]
pub struct A2UIRenderContext {
    pub surface: Rc<A2UISurface>,
    pub data_model: Rc<Value>,
    pub locked: bool,
    pub busy: bool,
    pub pressing: Option<String>,
    registry: &'static A2UIRegistry,
    streaming: bool,
    ancestors: Vec<String>,
    write: Callback<(String, Option<Value>)>,
    press: Callback<String>,
}

impl A2UIRenderContext {
    pub fn read<'a>(&'a self, value: Option<&'a Value>) -> Option<&'a Value> {
        read_dynamic(value, &*self.data_model)
    }

    pub fn bound(&self, component: &A2UIComponent) -> Option<&Value> {
        bound_path(component).and_then(|path| shared_content::read_pointer(&*self.data_model, path))
    }

    pub fn bind(&self, component: &A2UIComponent, value: impl Into<Option<Value>>) {
        if let (false, Some(path)) = (self.locked, bound_path(component)) {
            self.write.call((path.to_owned(), value.into()));
        }
    }

    pub fn press(&self, component_id: &str) {
        self.press.call(component_id.to_owned());
    }

    pub fn child(&self, id: &str) -> Element {
        rsx! { A2UIChild { id, ctx: self.clone() } }
    }

    pub fn children(&self, component: &A2UIComponent) -> Element {
        rsx! {
            for (key, id) in with_keys(child_ids(component), |id| id.to_string()) {
                A2UIChild { key: "{key}", id: id.clone(), ctx: self.clone() }
            }
        }
    }
}

#[component]
fn A2UIChild(#[props(into)] id: String, ctx: A2UIRenderContext) -> Element {
    if ctx.ancestors.contains(&id) {
        return rsx! {};
    }
    let Some(component) = ctx.surface.components.get(&id).cloned() else {
        return if ctx.streaming {
            rsx! { Skeleton { class: "a2ui-pending", width: "60%", height: 14 } }
        } else {
            rsx! {}
        };
    };
    let mut ctx = ctx;
    ctx.ancestors.push(id);
    rsx! {
        for component in [component] {
            A2UIPart { key: "{component.component}", component: component.clone(), ctx: ctx.clone() }
        }
    }
}

#[component]
fn A2UIPart(component: A2UIComponent, ctx: A2UIRenderContext) -> Element {
    match ctx.registry.get(component.component.as_str()) {
        Some(renderer) => renderer(&component, &ctx),
        None => rsx! { Badge { class: "a2ui-unknown", variant: BadgeVariant::Neutral, label: component.component } },
    }
}

#[derive(Clone, Copy)]
struct SurfaceContext(Signal<A2UIRenderContext>);

pub fn use_a2ui_context() -> A2UIRenderContext {
    let context = try_use_context::<SurfaceContext>().expect("A2UI 부품은 A2UISurfaceView 안에서만 그린다");
    (context.0)()
}

#[component]
pub fn A2UISurfaceView(
    surface: A2UISurface,
    registry: &'static A2UIRegistry,
    #[props(default)] locked: bool,
    #[props(default)] streaming: bool,
    on_action: Option<Callback<A2UIPress, A2UIActionReply>>,
) -> Element {
    let mut data_model = use_signal(|| Rc::new(surface.data_model.clone()));
    let mut pressing = use_signal(|| None::<String>);
    let mut failure = use_signal(|| None::<String>);
    let server_model = surface.data_model.clone();
    let mut last_server_model = use_hook(|| CopyValue::new(server_model.clone()));
    use_effect(use_reactive!(|server_model| {
        if *last_server_model.peek() != server_model {
            data_model.set(Rc::new(server_model.clone()));
            last_server_model.set(server_model);
        }
    }));

    let write = use_callback(move |(path, value): (String, Option<Value>)| {
        let next = write_pointer(&**data_model.peek(), &path, value);
        data_model.set(Rc::new(next));
    });
    let press = use_callback(move |component_id: String| {
        let Some(on_action) = on_action.filter(|_| !locked) else { return };
        failure.set(None);
        pressing.set(Some(component_id.clone()));
        let reply = on_action.call(A2UIPress { component_id, data_model: (**data_model.peek()).clone() });
        spawn(async move {
            if let Err(error) = reply.await {
                failure.set(Some(error.to_string()));
            }
            pressing.set(None);
        });
    });

    let ctx = A2UIRenderContext {
        surface: Rc::new(surface),
        data_model: data_model(),
        locked,
        busy: streaming || pressing.read().is_some(),
        pressing: pressing(),
        registry,
        streaming,
        ancestors: Vec::new(),
        write,
        press,
    };
    use_provided(ctx.clone(), SurfaceContext);
    let root = ctx.child(ROOT_COMPONENT_ID);

    rsx! {
        VStack { class: "a2ui-surface", gap: 3, "data-locked": locked.then_some("true"), "data-streaming": streaming.then_some("true"),
            {root}
            if let Some(failure) = failure() {
                Text { r#type: TextType::Supporting, r#as: "div", class: "a2ui-failure selectable", "{failure}" }
            }
        }
    }
}
