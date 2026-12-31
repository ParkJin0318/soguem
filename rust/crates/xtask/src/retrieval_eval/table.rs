use indexmap::{IndexMap, IndexSet};
use jskit::Value;
use jskit::json::display;
use soguem_tools::display_width;

const VALUES: &str = "Values";

fn cells(value: &Value) -> IndexMap<&str, String> {
    match value {
        Value::Object(row) => row.iter().map(|(column, value)| (column.as_str(), display(value))).collect(),
        value => IndexMap::from([(VALUES, display(value))]),
    }
}

/// What `console.table` prints for an object of rows.
pub fn table(rows: &Value) -> String {
    let rows: Vec<(&str, IndexMap<&str, String>)> =
        rows.as_object().map(|rows| rows.iter().map(|(name, row)| (name.as_str(), cells(row))).collect()).unwrap_or_default();
    let columns: IndexSet<&str> = rows.iter().flat_map(|(_, row)| row.keys().copied()).collect();
    let names = rows.iter().map(|(name, _)| display_width(name)).max().unwrap_or(0);
    let width_of = |column: &&str| rows.iter().filter_map(|(_, row)| row.get(*column)).map(|cell| display_width(cell)).fold(display_width(column), usize::max);
    let widths: Vec<usize> = std::iter::once(names).chain(columns.iter().map(width_of)).collect();
    let rule = |[left, cross, right]: [&str; 3]| {
        let bars: Vec<String> = widths.iter().map(|width| "─".repeat(width + 2)).collect();
        format!("{left}{}{right}\n", bars.join(cross))
    };
    let pad = |text: &str, width: usize| " ".repeat(width - display_width(text));
    let line = |name: &str, row: Vec<&str>| {
        let cells: Vec<String> = row.iter().zip(&widths[1..]).map(|(cell, width)| format!(" {cell}{} ", pad(cell, *width))).collect();
        format!("│ {}{name} │{}│\n", pad(name, names), cells.join("│"))
    };
    let head = line("", columns.iter().copied().collect());
    let body: String = rows.iter().map(|(name, row)| line(name, columns.iter().map(|column| row.get(column).map_or("", String::as_str)).collect())).collect();
    [rule(["┌", "┬", "┐"]), head, rule(["├", "┼", "┤"]), body, rule(["└", "┴", "┘"])].concat()
}
