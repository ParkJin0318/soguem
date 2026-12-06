import { type HTMLAttributes, type ReactNode } from "react";
import { cn } from "../cn.ts";

export type TableColumnWidth = { type: "proportional"; value: number; minWidth?: number } | { type: "pixel"; value: number };

export interface TableColumn<T extends Record<string, unknown>> {
  key: string;
  header?: ReactNode;
  width?: TableColumnWidth;
  renderCell?: (item: T) => ReactNode;
}

export interface TableBodyRow {
  htmlProps: HTMLAttributes<HTMLTableRowElement>;
  children: ReactNode;
}

export interface TablePlugin<T extends Record<string, unknown> = Record<string, unknown>> {
  transformBodyRow?: (row: TableBodyRow, item: T, index: number) => TableBodyRow;
}

export type TableDensity = "compact" | "balanced" | "spacious";

const CELL_DENSITY: Record<TableDensity, string> = { compact: "py-1.5", balanced: "py-2", spacious: "py-3" };
const VERTICAL: Record<"middle" | "top" | "bottom", string> = { middle: "align-middle", top: "align-top", bottom: "align-bottom" };

function floorOf(width: TableColumnWidth | undefined): number {
  if (width === undefined) return 60;
  return width.type === "pixel" ? width.value : width.minWidth ?? 120;
}

export function Table<T extends Record<string, unknown>>(props: {
  data: T[];
  columns: TableColumn<T>[];
  idKey: (keyof T & string) | ((item: T) => string | number);
  density?: TableDensity;
  dividers?: "rows" | "columns" | "grid" | "none";
  hasHover?: boolean;
  verticalAlign?: "middle" | "top" | "bottom";
  plugins?: Record<string, TablePlugin<T>>;
  className?: string;
  "aria-label"?: string;
}) {
  const { data, columns, idKey, density = "balanced", dividers = "rows", hasHover = false, verticalAlign = "middle", plugins, className } = props;
  const rowLines = dividers === "rows" || dividers === "grid";
  const columnLines = dividers === "columns" || dividers === "grid";

  const fixed = columns.reduce((sum, column) => sum + (column.width?.type === "pixel" ? column.width.value : 0), 0);
  const shares = columns.reduce((sum, column) => sum + (column.width === undefined ? 1 : column.width.type === "proportional" ? column.width.value : 0), 0);
  const widthOf = (column: TableColumn<T>): string => {
    if (column.width?.type === "pixel") return `${column.width.value}px`;
    const share = column.width === undefined ? 1 : column.width.value;
    return `calc((100% - ${fixed}px) * ${shares === 0 ? 0 : share / shares})`;
  };
  const minWidth = columns.reduce((sum, column) => sum + floorOf(column.width), 0);
  const transforms = Object.values(plugins ?? {}).flatMap((plugin) => (plugin.transformBodyRow === undefined ? [] : [plugin.transformBodyRow]));
  const keyOf = (item: T, index: number): string => {
    const key = typeof idKey === "function" ? idKey(item) : item[idKey];
    return typeof key === "string" || typeof key === "number" ? String(key) : String(index);
  };
  const cell = cn("min-w-0 overflow-hidden px-3 text-ellipsis", columnLines && "border-s border-line first:border-s-0");

  return (
    <div className={cn("min-w-0 overflow-x-auto", className)}>
      <table aria-label={props["aria-label"]} className="w-full table-fixed border-collapse" style={{ minWidth }}>
        <colgroup>{columns.map((column) => <col key={column.key} style={{ width: widthOf(column) }} />)}</colgroup>
        <thead>
          <tr>
            {columns.map((column) => (
              <th key={column.key} scope="col" className={cn(cell, "h-8 py-1.5 text-start align-middle text-meta font-medium whitespace-nowrap text-ink-tertiary")}>
                {column.header ?? column.key}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {data.map((item, index) => {
            const cells = columns.map((column) => (
              <td key={column.key} className={cn(cell, CELL_DENSITY[density], VERTICAL[verticalAlign], "text-body text-ink")}>
                {column.renderCell !== undefined ? column.renderCell(item) : String(item[column.key] ?? "")}
              </td>
            ));
            const row = transforms.reduce((current, transform) => transform(current, item, index), { htmlProps: {}, children: cells } as TableBodyRow);
            return (
              <tr
                key={keyOf(item, index)} {...row.htmlProps}
                className={cn(rowLines && "border-t border-line", hasHover && "hover:bg-hover", row.htmlProps.className)}
              >
                {row.children}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
