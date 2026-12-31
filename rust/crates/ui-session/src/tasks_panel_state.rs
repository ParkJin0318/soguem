use std::rc::Rc;

use ui_base::prelude::*;

use crate::panels::{PanelSnapshot, PanelState, PerSession, use_panel_state};

jskit::string_enum! {
    pub enum TasksPanelView { List = "list", Timeline = "timeline" }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TasksPanelSnapshot {
    pub open: bool,
    pub view: TasksPanelView,
    pub agent_stack: Vec<String>,
    pub output_task_id: Option<String>,
}

impl Default for TasksPanelSnapshot {
    fn default() -> Self {
        TasksPanelSnapshot { open: false, view: TasksPanelView::List, agent_stack: Vec::new(), output_task_id: None }
    }
}

impl PanelSnapshot for TasksPanelSnapshot {
    fn is_open(&self) -> bool {
        self.open
    }

    fn set_open(&mut self, open: bool) {
        self.open = open;
    }
}

pub type TasksPanelState = PanelState<TasksPanelSnapshot>;

impl PanelState<TasksPanelSnapshot> {
    pub fn set_view(&self, view: TasksPanelView) {
        self.set(|tasks| {
            tasks.view = view;
            tasks.agent_stack.clear();
        });
    }

    pub fn open_agent(&self, tool_use_id: &str) {
        self.set(|tasks| {
            tasks.open = true;
            match tasks.agent_stack.iter().position(|open| open == tool_use_id) {
                Some(at) => tasks.agent_stack.truncate(at + 1),
                None => tasks.agent_stack.push(tool_use_id.to_owned()),
            }
        });
    }

    pub fn pop_agent(&self) {
        self.set(|tasks| {
            tasks.agent_stack.pop();
        });
    }

    pub fn show_task(&self, task_id: &str) {
        self.set(|tasks| {
            tasks.open = true;
            tasks.view = TasksPanelView::List;
            tasks.agent_stack.clear();
            tasks.output_task_id = Some(task_id.to_owned());
        });
    }

    pub fn toggle_output(&self, task_id: &str) {
        self.set(|tasks| {
            let shown = tasks.output_task_id.as_deref() == Some(task_id);
            tasks.output_task_id = (!shown).then(|| task_id.to_owned());
        });
    }
}

thread_local! {
    static TASKS_PANELS: PerSession<Rc<TasksPanelState>> = PerSession::new(|session_id| PanelState::new(session_id, "tasks", TasksPanelSnapshot::default()));
}

pub fn tasks_panel(session_id: &str) -> Rc<TasksPanelState> {
    TASKS_PANELS.with(|states| states.get(session_id))
}

pub fn use_tasks_panel(session_id: &str) -> TasksPanelSnapshot {
    use_panel_state(&tasks_panel(session_id))
}

#[derive(Clone, Copy, PartialEq)]
pub struct SubagentOpener(Callback<String>);

impl SubagentOpener {
    pub fn open(&self, tool_use_id: impl Into<String>) {
        self.0.call(tool_use_id.into());
    }
}

pub fn use_subagent_opener_provider(open: impl FnMut(String) + 'static) {
    let open = use_callback(open);
    use_context_provider(|| SubagentOpener(open));
}

pub fn use_subagent_opener() -> Option<SubagentOpener> {
    use_hook(try_consume_context::<SubagentOpener>)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 하위_에이전트는_쌓이고_다시_열면_그_자리로_돌아간다() {
        let state = PanelState::new("tasks-stack", "tasks", TasksPanelSnapshot::default());
        for id in ["a", "b", "c", "b"] {
            state.open_agent(id);
        }
        assert_eq!((state.get().open, state.get().agent_stack), (true, vec!["a".to_owned(), "b".to_owned()]));
        state.pop_agent();
        assert_eq!(state.get().agent_stack, ["a"]);
        state.set_view(TasksPanelView::Timeline);
        assert!(state.get().agent_stack.is_empty());
        state.show_task("t1");
        assert_eq!((state.get().view, state.get().output_task_id.as_deref()), (TasksPanelView::List, Some("t1")));
        state.toggle_output("t2");
        assert_eq!(state.get().output_task_id.as_deref(), Some("t2"));
        state.toggle_output("t2");
        assert_eq!(state.get().output_task_id, None);
    }
}
