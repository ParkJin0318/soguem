import type { ConversationItem } from "./conversation-model.ts";
import { conversationHandoff } from "./handoff.ts";

export const SIDE_QUESTION_CONTEXT_LIMIT = 60_000;

const INSTRUCTIONS = [
  "Answer the side question below briefly.",
  "It is asked on the side of the conversation above: use that conversation as context, but your answer is not added to it.",
  "You have no tools here, so answer from the context and what you already know, and say so when that is not enough.",
  "Answer in the language of the question.",
].join(" ");

export function sideQuestionPrompt(items: readonly ConversationItem[], question: string): string {
  const context = conversationHandoff(items, SIDE_QUESTION_CONTEXT_LIMIT);
  return `${context === undefined ? "" : `${context.prompt}\n\n`}<side-question>\n${INSTRUCTIONS}\n\n${question}\n</side-question>`;
}

export interface SideExchange {
  id: string;
  question: string;
  answer?: string;
  failed?: string;
  askedAt: number;
}

const SIDE_THREAD_LIMIT = 6;

export function sideThreadQuestion(previous: readonly SideExchange[], question: string): string {
  const answered = previous.filter((exchange) => exchange.answer !== undefined).slice(-SIDE_THREAD_LIMIT);
  if (answered.length === 0) return question;
  const thread = answered.map((exchange) => `Q: ${exchange.question}\nA: ${exchange.answer}`).join("\n\n");
  return `Earlier in this side thread:\n\n${thread}\n\nNow answer this follow-up: ${question}`;
}
