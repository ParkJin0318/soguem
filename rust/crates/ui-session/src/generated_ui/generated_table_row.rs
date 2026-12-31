use std::rc::Rc;

use shared_session::{ToolCall, ToolCallState, generated_table};
use ui_base::prelude::*;
use ui_kit::Spinner;

#[component]
pub fn GeneratedTableRow(call: Rc<ToolCall>) -> Element {
    if call.state == ToolCallState::Composing {
        return rsx! {
            div { class: "ss-genui-status", Spinner { size: 12 } span { {t!("Building the table…")} } }
        };
    }
    let table = match generated_table(&call.input) {
        Ok(table) => table,
        Err(error) => {
            let text = t!("Couldn't draw the table: {error}", error = error);
            return rsx! {
                div { class: "ss-genui-note", "data-tone": "danger", span { class: "selectable", "{text}" } }
            };
        }
    };
    let name = if table.title.is_empty() { t!("Table") } else { table.title.clone() };
    let source = t!("Source: {source}", source = table.source);
    rsx! {
        figure { class: "ss-table",
            if !table.title.is_empty() {
                figcaption { class: "ss-table-title", "{table.title}" }
            }
            div { class: "ss-table-scroll", tabindex: "0", role: "region", aria_label: name,
                table {
                    thead {
                        tr {
                            for (index , column) in table.columns.iter().enumerate() {
                                th { key: "{index}", scope: "col", "{column}" }
                            }
                        }
                    }
                    tbody {
                        for (index , row) in table.rows.iter().enumerate() {
                            tr { key: "{index}",
                                for (index , cell) in row.iter().enumerate() {
                                    td { key: "{index}", "{cell}" }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "ss-table-source selectable", "{source}" }
        }
    }
}
