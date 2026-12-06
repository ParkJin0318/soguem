import { memo, useMemo } from "react";
import type { ToolCall } from "../../../../shared/session/conversation-model.ts";
import { generatedTable } from "../../../../shared/session/generated-ui.ts";
import { t } from "../../../../shared/i18n.ts";
import { Spinner } from "../../designsystem/index.ts";

export const GeneratedTableRow = memo(function GeneratedTableRow(props: { call: ToolCall }) {
  const { call } = props;
  const result = useMemo(() => generatedTable(call.input), [call.input]);
  if (call.state === "composing") {
    return <div className="ss-genui-status"><Spinner size={12} /><span>{t("Building the table…")}</span></div>;
  }
  if ("error" in result) {
    return <div className="ss-genui-note" data-tone="danger"><span className="selectable">{t("Couldn't draw the table: {error}", { error: result.error })}</span></div>;
  }
  const { table } = result;
  return (
    <figure className="ss-table">
      {table.title !== "" && <figcaption className="ss-table-title">{table.title}</figcaption>}
      <div className="ss-table-scroll" tabIndex={0} role="region" aria-label={table.title === "" ? t("Table") : table.title}>
        <table>
          <thead>
            <tr>{table.columns.map((column, index) => <th key={index} scope="col">{column}</th>)}</tr>
          </thead>
          <tbody>
            {table.rows.map((row, rowIndex) => (
              <tr key={rowIndex}>{row.map((cell, cellIndex) => <td key={cellIndex}>{cell}</td>)}</tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="ss-table-source selectable">{t("Source: {source}", { source: table.source })}</div>
    </figure>
  );
});
