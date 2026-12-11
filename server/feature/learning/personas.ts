import type { LocalStore } from "../../core/data/local-store.ts";
import { promptAsset, renderPrompt } from "../../../drivers/index.ts";
import {
  PERSONA_NAME, learningSettingsSchema, tutorPersonaSchema, type LearningSettings, type TutorChoice, type TutorPersona,
} from "../../../shared/learning/models.ts";
import type { PersonaSaveArgs, TutorPersonaValue } from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";
import frameText from "./prompts/persona-frame.md" with { type: "text" };
import peerText from "./prompts/persona-peer.md" with { type: "text" };
import researchText from "./prompts/persona-research-assistant.md" with { type: "text" };
import teacherText from "./prompts/persona-teacher.md" with { type: "text" };

export const PERSONA_KIND = "learningPersona";
export const SETTINGS_KIND = "learningSettings";

const SETTINGS_ID = "tutor";
const PERSONAS_MAX = 40;
const BODY_MAX = 12_000;

const FRAME = promptAsset("persona-frame", frameText);

const BUILTIN: readonly { id: string; body: string; description: () => string }[] = [
  { id: "peer", body: promptAsset("persona-peer", peerText).body, description: () => t("A curious study partner who thinks alongside you, challenges ideas and explores together.") },
  { id: "teacher", body: promptAsset("persona-teacher", teacherText).body, description: () => t("A patient Socratic tutor who guides with questions instead of giving the answer.") },
  { id: "research-assistant", body: promptAsset("persona-research-assistant", researchText).body, description: () => t("A rigorous research assistant focused on sources, methodology and critical analysis.") },
];

export class PersonaLibrary {
  constructor(
    private readonly store: LocalStore,
    private readonly now: () => Date,
    private readonly changed: () => void,
  ) {}

  private custom(): TutorPersona[] {
    return this.store.fetchAll(PERSONA_KIND, tutorPersonaSchema).sort((a, b) => a.name.localeCompare(b.name));
  }

  all(): TutorPersonaValue[] {
    return [
      ...BUILTIN.map((persona): TutorPersonaValue => ({ id: persona.id, name: persona.id, description: persona.description(), body: persona.body, builtin: true })),
      ...this.custom().map((persona): TutorPersonaValue => ({ id: persona.id, name: persona.name, description: persona.description, body: persona.body, builtin: false })),
    ];
  }

  find(id: string | undefined): TutorPersonaValue | undefined {
    return id === undefined ? undefined : this.all().find((persona) => persona.id === id);
  }

  save(input: PersonaSaveArgs): string {
    const name = input.name.trim();
    if (!PERSONA_NAME.test(name)) throw new Error(t("Use lowercase letters, numbers and hyphens for the persona name, up to 64 characters."));
    const body = input.body.trim();
    if (body === "") throw new Error(t("Write what the persona should sound like."));
    if (BUILTIN.some((persona) => persona.id === name)) throw new Error(t("That name belongs to a built-in persona. Pick another name."));
    const known = this.custom();
    if (input.id !== undefined && BUILTIN.some((persona) => persona.id === input.id)) throw new Error(t("Built-in personas can't be changed. Duplicate it and edit the copy."));
    const current = input.id === undefined ? undefined : known.find((persona) => persona.id === input.id);
    if (known.some((persona) => persona.name === name && persona.id !== current?.id)) throw new Error(t("A persona with that name already exists."));
    if (current === undefined && known.length >= PERSONAS_MAX) throw new Error(t("There are too many personas. Delete one first."));
    const stamp = this.now().toISOString();
    const id = current?.id ?? name;
    if (current === undefined && known.some((persona) => persona.id === id)) throw new Error(t("A persona with that name already exists."));
    this.store.upsert<TutorPersona>(PERSONA_KIND, {
      id, name, description: input.description.trim().slice(0, 300), body: body.slice(0, BODY_MAX), createdAt: current?.createdAt ?? stamp, updatedAt: stamp,
    });
    this.changed();
    return id;
  }

  delete(id: string): void {
    if (BUILTIN.some((persona) => persona.id === id)) throw new Error(t("Built-in personas can't be deleted."));
    this.store.delete(PERSONA_KIND, id);
    this.changed();
  }

  defaults(): TutorChoice {
    return this.store.fetch(SETTINGS_KIND, SETTINGS_ID, learningSettingsSchema)?.tutor ?? {};
  }

  remember(tutor: TutorChoice): void {
    this.store.upsert<LearningSettings>(SETTINGS_KIND, { id: SETTINGS_ID, tutor, updatedAt: this.now().toISOString() });
  }

  prompt(id: string | undefined): string | undefined {
    const persona = this.find(id);
    return persona === undefined ? undefined : renderPrompt(FRAME, { name: persona.name, body: persona.body });
  }
}
