import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, extname, join } from "node:path";
import type { LocalStore } from "../../core/data/local-store.ts";
import {
  readingMaterialSchema, type ReadingAnnotation, type ReadingMaterial, type ReadingVocabulary, type SourceRef, type TutorChoice,
} from "../../../shared/learning/models.ts";
import type {
  ReadingFileValue, ReadingMaterialSummary, ReadingMaterialValue, ReadingUnitValue,
} from "../../../shared/protocol/learning.ts";
import { newID } from "../../../shared/time.ts";
import { t } from "../../../shared/i18n.ts";
import { extractPDF, htmlToText, splitText, type IngestedDocument } from "./ingest.ts";
import { unitFileName, type LearningPlaces } from "./places.ts";

export const MATERIAL_KIND = "learningMaterial";
const PDF_FILE = "original.pdf";
const FILE_LIMIT = 80 * 1024 * 1024;
const FILE_CHUNK = 3 * 1024 * 1024;
const QUOTE_MAX = 2_000;

export interface SourceText {
  title: string;
  text: string;
}

export interface ReadingSeams {
  knowledgeText(id: string): SourceText | undefined;
  now(): Date;
}

export interface MaterialSearchHit {
  unit: number;
  count: number;
  snippet: string;
}

export class ReadingLibrary {
  constructor(
    private readonly store: LocalStore,
    private readonly places: LearningPlaces,
    private readonly seams: ReadingSeams,
    private readonly changed: () => void,
  ) {}

  all(): ReadingMaterial[] {
    return this.store.fetchAll(MATERIAL_KIND, readingMaterialSchema).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  }

  find(id: string): ReadingMaterial | undefined {
    return this.store.fetch(MATERIAL_KIND, id, readingMaterialSchema) ?? undefined;
  }

  need(id: string): ReadingMaterial {
    const material = this.find(id);
    if (material === undefined) throw new Error(t("Couldn't find the reading material. It may have been deleted."));
    return material;
  }

  summaries(): ReadingMaterialSummary[] {
    return this.all().map(summary);
  }

  value(id: string, liveSessionID: string | undefined): ReadingMaterialValue {
    const material = this.need(id);
    return {
      ...summary(material),
      outline: material.outline,
      bookmarks: material.bookmarks,
      annotationList: material.annotations,
      vocabulary: material.vocabulary,
      tutor: material.tutor ?? {},
      ...(liveSessionID === undefined ? {} : { liveSessionID }),
    };
  }

  setTutor(id: string, tutor: TutorChoice): void {
    this.store.mutate(MATERIAL_KIND, id, readingMaterialSchema, (value) => {
      value.tutor = tutor;
      return true;
    });
    this.changed();
  }

  async import(source: SourceRef, title?: string, tutor?: TutorChoice): Promise<ReadingMaterial> {
    const loaded = await this.load(source);
    const id = createHash("sha256").update(loaded.kind).update("\u0000").update(loaded.bytes ?? loaded.document.units.join("\u0001")).digest("hex").slice(0, 20);
    const existing = this.find(id);
    if (existing !== undefined) return existing;
    if (loaded.document.units.every((unit) => unit.trim() === "")) {
      throw new Error(loaded.kind === "pdf"
        ? t("This PDF has no text layer, so there is nothing to read. Extract it first with the wiki tools and add the text.")
        : t("The document is empty."));
    }
    const directory = this.places.unitsDirectory(id);
    mkdirSync(directory, { recursive: true });
    loaded.document.units.forEach((unit, index) => writeFileSync(join(directory, unitFileName(index)), unit));
    if (loaded.bytes !== undefined) writeFileSync(join(this.places.materialDirectory(id), PDF_FILE), loaded.bytes);
    const now = this.seams.now().toISOString();
    const material: ReadingMaterial = {
      id,
      title: (title ?? "").trim() || loaded.title,
      kind: loaded.kind,
      origin: loaded.origin,
      units: loaded.document.units.length,
      outline: loaded.document.outline,
      position: 0, bookmarks: [], annotations: [], vocabulary: [],
      ...(tutor !== undefined ? { tutor } : {}),
      createdAt: now, updatedAt: now,
    };
    this.store.upsert(MATERIAL_KIND, material);
    this.changed();
    return material;
  }

  private async load(source: SourceRef): Promise<{ kind: "pdf" | "text"; title: string; origin: string; document: IngestedDocument; bytes?: Uint8Array }> {
    if (source.kind === "file") {
      const path = source.ref;
      if (!existsSync(path)) throw new Error(t("Couldn't find the file: {path}", { path }));
      const bytes = readFileSync(path);
      if (bytes.byteLength > FILE_LIMIT) throw new Error(t("The file is larger than 80 MB."));
      const extension = extname(path).toLowerCase();
      const title = source.title.trim() || basename(path, extension);
      if (extension === ".pdf") {
        const data = new Uint8Array(bytes);
        const document = await extractPDF(data);
        return { kind: "pdf", title: document.title || title, origin: path, document, bytes: data };
      }
      const text = bytes.toString("utf8");
      if (text.includes("\u0000")) throw new Error(t("This file type can't be read. Add a PDF, Markdown, text or HTML file."));
      return { kind: "text", title, origin: path, document: splitText(extension === ".html" || extension === ".htm" ? htmlToText(text) : text) };
    }
    if (source.kind === "wiki" || source.kind === "meeting") {
      const found = this.seams.knowledgeText(source.ref);
      if (found === undefined) throw new Error(t("Couldn't read that document from the knowledge index."));
      return { kind: "text", title: source.title.trim() || found.title, origin: source.ref, document: splitText(found.text) };
    }
    if (source.kind === "text") {
      const document = splitText(source.ref);
      return { kind: "text", title: source.title.replace(/^[#\s]+/, "").trim() || document.title || t("Pasted text"), origin: "", document };
    }
    throw new Error(t("This source can't be added to reading."));
  }

  async sourceText(source: SourceRef): Promise<SourceText> {
    if (source.kind === "material") {
      const material = this.need(source.ref);
      return { title: material.title, text: this.fullText(material.id) };
    }
    const loaded = await this.load(source);
    return { title: loaded.title, text: loaded.document.units.join("\n\n") };
  }

  unitText(id: string, unit: number): string {
    const material = this.need(id);
    if (!Number.isInteger(unit) || unit < 0 || unit >= material.units) throw new Error(t("That page is out of range."));
    try {
      return readFileSync(join(this.places.unitsDirectory(id), unitFileName(unit)), "utf8");
    } catch {
      return "";
    }
  }

  unit(id: string, unit: number): ReadingUnitValue {
    return { unit, text: this.unitText(id, unit) };
  }

  fullText(id: string): string {
    const material = this.need(id);
    return Array.from({ length: material.units }, (_value, index) => this.unitText(id, index)).join("\n\n");
  }

  file(id: string, offset = 0): ReadingFileValue {
    const material = this.need(id);
    if (material.kind !== "pdf") throw new Error(t("This material has no original file."));
    const bytes = readFileSync(join(this.places.materialDirectory(id), PDF_FILE));
    const start = Math.max(0, Math.min(bytes.byteLength, Math.trunc(offset)));
    const end = Math.min(bytes.byteLength, start + FILE_CHUNK);
    return { mime: "application/pdf", base64: bytes.subarray(start, end).toString("base64"), offset: start, total: bytes.byteLength };
  }

  search(id: string, query: string, limit = 12): MaterialSearchHit[] {
    const material = this.need(id);
    const words = query.toLowerCase().split(/\s+/).filter((word) => word !== "");
    if (words.length === 0) return [];
    const hits: MaterialSearchHit[] = [];
    for (let unit = 0; unit < material.units; unit += 1) {
      const text = this.unitText(id, unit);
      const lower = text.toLowerCase();
      let count = 0;
      let first = -1;
      for (const word of words) {
        let at = lower.indexOf(word);
        if (at >= 0 && (first < 0 || at < first)) first = at;
        while (at >= 0) {
          count += 1;
          at = lower.indexOf(word, at + word.length);
        }
      }
      if (count > 0) hits.push({ unit, count, snippet: text.slice(Math.max(0, first - 80), first + 220).replace(/\s+/g, " ").trim() });
    }
    return hits.sort((a, b) => b.count - a.count || a.unit - b.unit).slice(0, limit);
  }

  private mutate(id: string, apply: (material: ReadingMaterial) => boolean): ReadingMaterial {
    const stamp = this.seams.now().toISOString();
    const next = this.store.mutate(MATERIAL_KIND, id, readingMaterialSchema, (material) => {
      if (!apply(material)) return false;
      material.updatedAt = stamp;
      return true;
    });
    if (next === null) return this.need(id);
    this.changed();
    return next;
  }

  setPosition(id: string, unit: number): void {
    const material = this.need(id);
    const clamped = Math.max(0, Math.min(material.units - 1, Math.trunc(unit)));
    if (material.position === clamped) return;
    this.store.mutate(MATERIAL_KIND, id, readingMaterialSchema, (value) => {
      value.position = clamped;
      value.furthest = Math.max(value.furthest ?? 0, clamped);
      return true;
    });
  }

  annotate(id: string, input: { unit: number; quote: string; note: string; by: ReadingAnnotation["by"] }): ReadingAnnotation {
    const annotation: ReadingAnnotation = {
      id: newID(), unit: Math.max(0, Math.trunc(input.unit)), quote: input.quote.trim().slice(0, QUOTE_MAX), note: input.note.trim(), by: input.by,
      createdAt: this.seams.now().toISOString(),
    };
    if (annotation.quote === "" && annotation.note === "") throw new Error(t("There is nothing to save."));
    this.mutate(id, (material) => {
      material.annotations.push(annotation);
      return true;
    });
    return annotation;
  }

  removeAnnotation(id: string, annotationID: string): void {
    this.mutate(id, (material) => {
      const before = material.annotations.length;
      material.annotations = material.annotations.filter((annotation) => annotation.id !== annotationID);
      return material.annotations.length !== before;
    });
  }

  bookmark(id: string, unit: number, on: boolean): void {
    this.mutate(id, (material) => {
      const has = material.bookmarks.includes(unit);
      if (has === on) return false;
      material.bookmarks = on ? [...material.bookmarks, unit].sort((a, b) => a - b) : material.bookmarks.filter((value) => value !== unit);
      return true;
    });
  }

  addVocabulary(id: string, input: Omit<ReadingVocabulary, "id">): ReadingVocabulary {
    const term = input.term.trim();
    if (term === "") throw new Error(t("There is nothing to save."));
    const entry: ReadingVocabulary = { ...input, term, meaning: input.meaning.trim(), id: newID() };
    this.mutate(id, (material) => {
      material.vocabulary = [...material.vocabulary.filter((existing) => existing.term.toLowerCase() !== term.toLowerCase()), entry];
      return true;
    });
    return entry;
  }

  removeVocabulary(id: string, entryID: string): void {
    this.mutate(id, (material) => {
      const before = material.vocabulary.length;
      material.vocabulary = material.vocabulary.filter((entry) => entry.id !== entryID);
      return material.vocabulary.length !== before;
    });
  }

  delete(id: string): void {
    this.store.delete(MATERIAL_KIND, id);
    rmSync(this.places.materialDirectory(id), { recursive: true, force: true });
    this.changed();
  }

  exportMarkdown(id: string): string {
    const material = this.need(id);
    const lines = [`# ${material.title}`, ""];
    if (material.annotations.length > 0) {
      lines.push(`## ${t("Highlights and notes")}`, "");
      for (const annotation of [...material.annotations].sort((a, b) => a.unit - b.unit)) {
        lines.push(`- ${t("p. {page}", { page: annotation.unit + 1 })}`);
        if (annotation.quote !== "") lines.push(`  > ${annotation.quote.replace(/\s+/g, " ")}`, "");
        if (annotation.note !== "") lines.push(`  ${annotation.note.replace(/\n/g, "\n  ")}`);
      }
      lines.push("");
    }
    if (material.vocabulary.length > 0) {
      lines.push(`## ${t("Vocabulary")}`, "");
      for (const entry of material.vocabulary) {
        lines.push(`- **${entry.term}**: ${entry.meaning}`);
        if (entry.example !== undefined && entry.example !== "") lines.push(`  ${entry.example}`);
      }
      lines.push("");
    }
    return lines.join("\n");
  }
}

function summary(material: ReadingMaterial): ReadingMaterialSummary {
  return {
    id: material.id, title: material.title, kind: material.kind, origin: material.origin, units: material.units,
    position: material.position, furthest: Math.max(material.furthest ?? 0, material.position),
    annotations: material.annotations.length, updatedAt: material.updatedAt,
  };
}
