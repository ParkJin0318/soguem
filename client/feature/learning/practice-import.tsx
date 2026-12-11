import { useState } from "react";
import { FileUp, X } from "lucide-react";
import { useCore } from "../../core/data/hooks.ts";
import { Button, Chip, Field, IconButton, InlineError, Select, TextArea, TextField } from "../../core/designsystem/index.ts";
import { Heading, Text } from "../../core/designsystem/ui/index.ts";
import { FILE_ERROR_ROW, IMPORT_LIMITS, type QuestionImportErrorCode } from "../../../shared/learning/question-import.ts";
import {
  LEARNING_INTENTS,
  type ImportFormat, type PracticeImportArgs, type PracticeImportPreviewValue, type PracticeImportRow, type QuestionInput, type SavedFileValue,
} from "../../../shared/protocol/learning.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { KindChip, RowsSkeleton, answerLines, dayText } from "./practice-parts.tsx";

type FormatChoice = ImportFormat | "auto";

const FORMATS: readonly ImportFormat[] = ["csv", "tsv", "json"];
const ERRORS_SHOWN = 20;
const CATEGORY_LENGTH = 80;

const formatName = (format: string): string => format.toUpperCase();

function baseName(path: string): string {
  return path.split("/").pop() ?? path;
}

function problemText(code: QuestionImportErrorCode): string {
  switch (code) {
    case "empty_file": return t("There is nothing to read in the file.");
    case "file_too_large": return t("The file is larger than {max} MB.", { max: Math.round(IMPORT_LIMITS.characters / (1024 * 1024)) });
    case "invalid_json": return t("The JSON couldn't be read. Check its brackets and commas.");
    case "not_question_array": return t("The JSON must be a list of questions.");
    case "too_many_rows": return t("There are more than {max} rows. Split the file and import each part.", { max: IMPORT_LIMITS.rows });
    case "too_many_columns": return t("There are more than {max} columns.", { max: IMPORT_LIMITS.columns });
    case "duplicate_columns": return t("The header row names the same column twice.");
    case "no_questions": return t("No questions were found. Compare the header row with a template.");
    case "cell_too_long": return t("A cell is longer than {max} characters.", { max: IMPORT_LIMITS.cell });
    case "missing_prompt_or_answer": return t("The question or its answer is missing.");
    case "invalid_choices": return t("The options couldn't be read.");
    case "unknown_kind": return t("The question kind isn't one this app knows.");
    case "invalid_truefalse_answer": return t("A true-or-false answer must be true or false.");
    case "too_few_choices": return t("A multiple-choice question needs at least two options.");
    case "answer_not_in_choices": return t("The answer isn't one of the options.");
    case "invalid_categories": return t("The categories couldn't be read.");
    default: return t("This row couldn't be read.");
  }
}

export function QuestionImport(props: { imports: readonly PracticeImportRow[] | undefined }) {
  const core = useCore();
  const shell = window.soguemShell;
  const [path, setPath] = useState<string | undefined>(undefined);
  const [text, setText] = useState("");
  const [format, setFormat] = useState<FormatChoice>("auto");
  const [category, setCategory] = useState("");
  const [preview, setPreview] = useState<{ key: string; value: PracticeImportPreviewValue } | undefined>(undefined);
  const [busy, setBusy] = useState<"preview" | "commit" | undefined>(undefined);
  const [error, setError] = useState<string | undefined>(undefined);
  const [result, setResult] = useState<{ added: number; skipped: number } | undefined>(undefined);
  const [template, setTemplate] = useState<{ path?: string; error?: string; busy?: ImportFormat }>({});

  const extra = category.trim();
  const args: PracticeImportArgs = {
    ...(path !== undefined ? { path } : { text }),
    ...(format !== "auto" ? { format } : {}),
    ...(extra !== "" ? { category: extra } : {}),
  };
  const key = JSON.stringify(args);
  const ready = (path !== undefined || text.trim() !== "") && extra.length <= CATEGORY_LENGTH;
  const fresh = preview !== undefined && preview.key === key ? preview.value : undefined;

  const fail = (failure: unknown) => {
    setBusy(undefined);
    setError(errorMessage(failure));
  };
  const runPreview = () => {
    if (!ready || busy !== undefined) return;
    setBusy("preview");
    setError(undefined);
    setResult(undefined);
    core.intent<PracticeImportPreviewValue>(LEARNING_INTENTS.practiceImportPreview, args).then(
      (value) => {
        setBusy(undefined);
        setPreview({ key, value });
      },
      fail,
    );
  };
  const commit = () => {
    if (fresh === undefined || busy !== undefined) return;
    setBusy("commit");
    setError(undefined);
    core.intent<{ added: number; skipped: number }>(LEARNING_INTENTS.practiceImportCommit, args).then(
      (value) => {
        setBusy(undefined);
        setResult(value);
        setPreview(undefined);
        setPath(undefined);
        setText("");
      },
      fail,
    );
  };
  const chooseFile = () => {
    void shell?.chooseFile().then((chosen) => {
      if (chosen === null) return;
      setPath(chosen);
      setResult(undefined);
      setError(undefined);
    });
  };
  const saveTemplate = (wanted: ImportFormat) => {
    setTemplate({ busy: wanted });
    core.intent<SavedFileValue>(LEARNING_INTENTS.practiceImportTemplate, { format: wanted }).then(
      (saved) => setTemplate({ path: saved.path }),
      (failure: unknown) => setTemplate({ error: errorMessage(failure) }),
    );
  };

  return (
    <div className="lp-import">
      <section className="lp-block" aria-label={t("Import questions")}>
        {path !== undefined ? (
          <div className="lp-file">
            <FileUp size={16} aria-hidden />
            <span className="lp-file-name" title={path}>{baseName(path)}</span>
            <IconButton label={t("Choose another source")} onClick={() => setPath(undefined)}><X size={14} /></IconButton>
          </div>
        ) : (
          <>
            {shell !== undefined && (
              <div className="lp-import-row">
                <Button onClick={chooseFile}><FileUp size={16} aria-hidden />{t("Choose a file…")}</Button>
                <Text type="supporting" color="secondary">{t("Or paste the questions below.")}</Text>
              </div>
            )}
            <TextArea
              aria-label={t("Questions to paste")} placeholder={t("Paste CSV, TSV, or JSON here.")} rows={6} value={text}
              onChange={(value) => { setText(value); setResult(undefined); }} spellCheck={false}
            />
          </>
        )}
        <div className="lp-import-fields">
          <Field label={t("Format")}>
            <Select<FormatChoice>
              label={t("Format")} value={format} onChange={setFormat}
              options={[{ value: "auto", label: t("Auto") }, ...FORMATS.map((item) => ({ value: item, label: formatName(item) }))]}
            />
          </Field>
          <Field label={t("Category to add")} hint={extra.length > CATEGORY_LENGTH ? t("A category name can be up to {max} characters.", { max: CATEGORY_LENGTH }) : undefined}>
            <TextField aria-label={t("Category to add")} placeholder={t("Optional")} value={category} onChange={setCategory} />
          </Field>
        </div>
        <div className="lp-import-actions">
          <Button variant={fresh !== undefined && fresh.count > 0 ? "default" : "primary"} pending={busy === "preview"} disabled={!ready || busy === "commit"} onClick={runPreview}>
            {t("Preview")}
          </Button>
          {fresh !== undefined && fresh.count > 0 && (
            <Button variant="primary" pending={busy === "commit"} disabled={busy === "preview"} onClick={commit}>
              {t("Import {n, plural, one {# question} other {# questions}}", { n: fresh.count })}
            </Button>
          )}
        </div>
        {error !== undefined && <InlineError message={error} onDismiss={() => setError(undefined)} />}
        {result !== undefined && (
          <Text as="p" type="body" className="lp-text" role="status">
            {result.skipped === 0
              ? t("Added {added, plural, one {# question} other {# questions}}.", { added: result.added })
              : t("Added {added, plural, one {# question} other {# questions}} and skipped {skipped} already in the bank.", { added: result.added, skipped: result.skipped })}
          </Text>
        )}
        {fresh !== undefined && <Preview preview={fresh} />}
      </section>

      <section className="lp-block" aria-label={t("Templates")}>
        <div className="lp-block-head">
          <Heading level={3}>{t("Templates")}</Heading>
          <Text type="supporting" color="secondary" className="lp-text">{t("Save a sample file to Downloads and fill it in.")}</Text>
        </div>
        <div className="lp-import-row">
          {FORMATS.map((item) => (
            <Button key={item} size="sm" pending={template.busy === item} disabled={template.busy !== undefined && template.busy !== item} onClick={() => saveTemplate(item)}>
              {formatName(item)}
            </Button>
          ))}
        </div>
        {template.error !== undefined && <InlineError message={template.error} onDismiss={() => setTemplate({})} />}
        {template.path !== undefined && (
          <div className="lp-import-row" role="status">
            <Text type="body" className="lp-saved" title={template.path}>{t("Saved {name}.", { name: baseName(template.path) })}</Text>
            {shell !== undefined && <Button variant="link" onClick={() => shell.revealPath(template.path ?? "")}>{t("Show in Finder")}</Button>}
          </div>
        )}
      </section>

      <section className="lp-block" aria-label={t("Past imports")}>
        <div className="lp-block-head"><Heading level={3}>{t("Past imports")}</Heading></div>
        {props.imports === undefined ? (
          <RowsSkeleton />
        ) : props.imports.length === 0 ? (
          <Text as="p" type="supporting" color="secondary" className="lp-text">{t("No imports yet.")}</Text>
        ) : (
          <ul className="lp-past">
            {props.imports.map((item) => (
              <li key={item.id} className="lp-past-row">
                <span className="lp-past-name" title={item.fileName}>{item.fileName}</span>
                <Chip>{formatName(item.format)}</Chip>
                <span className="lp-past-count lp-num">{t("{n, plural, one {# question} other {# questions}}", { n: item.count })}</span>
                <span className="lp-past-date lp-num">{dayText(item.createdAt)}</span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

function Preview(props: { preview: PracticeImportPreviewValue }) {
  const { preview } = props;
  const shown = preview.errors.slice(0, ERRORS_SHOWN);
  const more = preview.errors.length - shown.length;
  return (
    <div className="lp-preview ln-rise">
      <Text as="p" type="label" className="lp-text" role="status">
        {t("Read {n, plural, one {# question} other {# questions}} from {name} as {format}.", { n: preview.count, name: preview.fileName, format: formatName(preview.format) })}
      </Text>
      {preview.sample.length > 0 && (
        <ul className="lp-samples" aria-label={t("Sample questions")}>
          {preview.sample.map((sample, at) => <li key={at}><Sample sample={sample} /></li>)}
        </ul>
      )}
      {shown.length > 0 && (
        <div className="lp-problems">
          <Text type="supporting" color="secondary">
            {t("{n, plural, one {# row was} other {# rows were}} left out.", { n: preview.errors.length })}
          </Text>
          <ul className="lp-problem-list">
            {shown.map((problem, at) => (
              <li key={at} className="lp-problem">
                {problem.row !== FILE_ERROR_ROW && <span className="lp-problem-row lp-num">{t("Row {row}", { row: problem.row })}</span>}
                <span className="lp-problem-text">{problemText(problem.code)}</span>
              </li>
            ))}
          </ul>
          {more > 0 && <Text type="supporting" color="secondary">{t("And {more} more.", { more })}</Text>}
        </div>
      )}
    </div>
  );
}

function Sample(props: { sample: QuestionInput }) {
  const { sample } = props;
  const answer = answerLines(sample, sample.answer).join(", ");
  return (
    <div className="lp-sample">
      <span className="lp-sample-prompt" title={sample.prompt}>{sample.prompt}</span>
      <KindChip kind={sample.kind} />
      <span className="lp-sample-answer" title={answer}>{answer}</span>
    </div>
  );
}
