use indexmap::IndexMap;
use jskit::num;
use serde_json::Value;
use ui_base::prelude::*;

use super::layout::px;

#[derive(Clone, Debug, PartialEq)]
pub enum TableColumnWidth {
    Proportional { value: f64, min_width: Option<f64> },
    Pixel { value: f64 },
}

pub trait TableItem: Clone + PartialEq + 'static {
    fn field(&self, key: &str) -> Option<Value>;
}

impl TableItem for serde_json::Map<String, Value> {
    fn field(&self, key: &str) -> Option<Value> {
        self.get(key).cloned()
    }
}

#[derive(Clone, PartialEq)]
pub struct TableColumn<T: 'static> {
    pub key: String,
    pub header: Option<Element>,
    pub width: Option<TableColumnWidth>,
    pub render_cell: Option<Callback<T, Element>>,
}

#[derive(Clone, PartialEq)]
pub enum TableIdKey<T: 'static> {
    Field(String),
    Of(Callback<T, String>),
}

#[derive(Clone)]
pub struct TableBodyRow {
    pub html_props: Vec<Attribute>,
    pub class: Option<String>,
    pub children: Element,
}

#[derive(Clone, PartialEq)]
pub struct TablePlugin<T: 'static> {
    pub transform_body_row: Option<Callback<(TableBodyRow, T, i64), TableBodyRow>>,
}

jskit::string_enum! {
    pub enum TableDensity { Compact = "compact", Balanced = "balanced", Spacious = "spacious" }
    pub enum TableDividers { Rows = "rows", Columns = "columns", Grid = "grid", None = "none" }
    pub enum TableVerticalAlign { Middle = "middle", Top = "top", Bottom = "bottom" }
}

fn cell_density(density: TableDensity) -> &'static str {
    match density {
        TableDensity::Compact => "py-1.5",
        TableDensity::Balanced => "py-2",
        TableDensity::Spacious => "py-3",
    }
}

fn vertical(align: TableVerticalAlign) -> &'static str {
    match align {
        TableVerticalAlign::Middle => "align-middle",
        TableVerticalAlign::Top => "align-top",
        TableVerticalAlign::Bottom => "align-bottom",
    }
}

fn floor_of(width: Option<&TableColumnWidth>) -> f64 {
    match width {
        None => 60.0,
        Some(TableColumnWidth::Pixel { value }) => *value,
        Some(TableColumnWidth::Proportional { min_width, .. }) => min_width.unwrap_or(120.0),
    }
}

fn share_of(width: Option<&TableColumnWidth>) -> f64 {
    match width {
        None => 1.0,
        Some(TableColumnWidth::Pixel { .. }) => 0.0,
        Some(TableColumnWidth::Proportional { value, .. }) => *value,
    }
}

pub fn table_min_width(widths: &[Option<TableColumnWidth>]) -> f64 {
    widths.iter().map(|width| floor_of(width.as_ref())).sum()
}

pub fn table_column_widths(widths: &[Option<TableColumnWidth>]) -> Vec<String> {
    let fixed: f64 = widths.iter().map(|width| if let Some(TableColumnWidth::Pixel { value }) = width { *value } else { 0.0 }).sum();
    let shares: f64 = widths.iter().map(|width| share_of(width.as_ref())).sum();
    widths
        .iter()
        .map(|width| match width {
            Some(TableColumnWidth::Pixel { value }) => px(*value),
            _ => {
                let part = if shares == 0.0 { 0.0 } else { share_of(width.as_ref()) / shares };
                format!("calc((100% - {}px) * {})", num::to_string(fixed), num::to_string(part))
            }
        })
        .collect()
}

pub fn table_cell_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(on)) => on.to_string(),
        Some(Value::Number(number)) => number.as_f64().map_or_else(String::new, num::to_string),
        Some(Value::Array(items)) => items.iter().map(|item| table_cell_text(Some(item))).collect::<Vec<_>>().join(","),
        Some(Value::Object(_)) => "[object Object]".to_owned(),
    }
}

fn key_of<T: TableItem>(id_key: &TableIdKey<T>, item: &T, index: usize) -> String {
    match id_key {
        TableIdKey::Of(of) => of.call(item.clone()),
        TableIdKey::Field(field) => match item.field(field) {
            Some(value @ (Value::String(_) | Value::Number(_))) => table_cell_text(Some(&value)),
            _ => index.to_string(),
        },
    }
}

#[component]
pub fn Table<T: TableItem>(
    data: Vec<T>,
    columns: Vec<TableColumn<T>>,
    id_key: TableIdKey<T>,
    #[props(default = TableDensity::Balanced)] density: TableDensity,
    #[props(default = TableDividers::Rows)] dividers: TableDividers,
    #[props(default = false)] has_hover: bool,
    #[props(default = TableVerticalAlign::Middle)] vertical_align: TableVerticalAlign,
    #[props(default)] plugins: IndexMap<String, TablePlugin<T>>,
    class: Option<String>,
    aria_label: Option<String>,
) -> Element {
    let row_lines = matches!(dividers, TableDividers::Rows | TableDividers::Grid);
    let column_lines = matches!(dividers, TableDividers::Columns | TableDividers::Grid);
    let widths: Vec<Option<TableColumnWidth>> = columns.iter().map(|column| column.width.clone()).collect();
    let cell = classes!("min-w-0 overflow-hidden px-3 text-ellipsis", column_lines.then_some("border-s border-line first:border-s-0"));
    let head_class = classes!(cell.as_str(), "h-8 py-1.5 text-start align-middle text-meta font-medium whitespace-nowrap text-ink-tertiary");
    let cell_class = classes!(cell.as_str(), cell_density(density), vertical(vertical_align), "text-body text-ink");

    let rows = data.iter().enumerate().map(|(index, item)| {
        let cells = columns.iter().map(|column| {
            let content = match column.render_cell {
                Some(render) => render.call(item.clone()),
                None => rsx! { {table_cell_text(item.field(&column.key).as_ref())} },
            };
            rsx! {
                td { key: "{column.key}", class: "{cell_class}", {content} }
            }
        });
        let plain = TableBodyRow { html_props: Vec::new(), class: None, children: rsx! { {cells} } };
        let row =
            plugins.values().filter_map(|plugin| plugin.transform_body_row).fold(plain, |row, transform| transform.call((row, item.clone(), index as i64)));
        rsx! {
            tr {
                key: "{key_of(&id_key, item, index)}",
                class: classes!(row_lines.then_some("border-t border-line"), has_hover.then_some("hover:bg-hover"), row.class),
                ..row.html_props,
                {row.children}
            }
        }
    });

    rsx! {
        div { class: classes!("min-w-0 overflow-x-auto", class),
            table { "aria-label": aria_label, class: "w-full table-fixed border-collapse", min_width: px(table_min_width(&widths)),
                colgroup {
                    for (column , width) in columns.iter().zip(table_column_widths(&widths)) {
                        col { key: "{column.key}", width: "{width}" }
                    }
                }
                thead {
                    tr {
                        for column in columns.iter() {
                            th { key: "{column.key}", scope: "col", class: "{head_class}",
                                match &column.header {
                                    Some(header) => rsx! { {header} },
                                    None => rsx! { "{column.key}" },
                                }
                            }
                        }
                    }
                }
                tbody { {rows} }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 고정_폭을_뺀_나머지를_몫대로_나눈다() {
        let widths = [
            Some(TableColumnWidth::Proportional { value: 3.0, min_width: Some(80.0) }),
            Some(TableColumnWidth::Pixel { value: 90.0 }),
            None,
            Some(TableColumnWidth::Proportional { value: 0.0, min_width: None }),
        ];
        assert_eq!(table_min_width(&widths), 350.0);
        assert_eq!(table_column_widths(&widths), ["calc((100% - 90px) * 0.75)", "90px", "calc((100% - 90px) * 0.25)", "calc((100% - 90px) * 0)"]);
    }

    #[test]
    fn 몫이_모두_없으면_영으로_나누지_않는다() {
        let widths = [Some(TableColumnWidth::Proportional { value: 0.0, min_width: None })];
        assert_eq!(table_column_widths(&widths), ["calc((100% - 0px) * 0)"]);
        assert_eq!(table_min_width(&[]), 0.0);
    }

    #[test]
    fn 칸의_값은_자바스크립트_글자로_쓴다() {
        let text = |value: Value| table_cell_text(Some(&value));
        assert_eq!(table_cell_text(None), "");
        assert_eq!(text(Value::Null), "");
        assert_eq!(text(serde_json::json!(2.5)), "2.5");
        assert_eq!(text(serde_json::json!(3.0)), "3");
        assert_eq!(text(serde_json::json!(false)), "false");
        assert_eq!(text(serde_json::json!(["a", null, 1])), "a,,1");
        assert_eq!(text(serde_json::json!({})), "[object Object]");
    }
}
