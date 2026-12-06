import { z } from "zod";
import type { WikiGraphEdge } from "./graph.ts";
import type { WikiForces } from "./force-layout.ts";

export const WIKI_GRAPH_LIMITS = {
  textFadeMultiplier: { min: -3, max: 3, step: 0.1 },
  nodeSizeMultiplier: { min: 0.1, max: 5 },
  lineSizeMultiplier: { min: 0.1, max: 5 },
  centerStrength: { min: 0, max: 1 },
  repelStrength: { min: 0, max: 20 },
  linkStrength: { min: 0, max: 1 },
  linkDistance: { min: 30, max: 500, step: 1 },
} as const satisfies Record<string, { min: number; max: number; step?: number }>;

const CURVE_BASE = 0.01;
const curve = (value: number): number => (Math.pow(CURVE_BASE, 1 - value) - CURVE_BASE) / (1 - CURVE_BASE);
const inverseCurve = (value: number): number => 1 - Math.log(value * (1 - CURVE_BASE) + CURVE_BASE) / Math.log(CURVE_BASE);

const ranged = (key: keyof typeof WIKI_GRAPH_LIMITS, fallback: number) =>
  z.number().finite().catch(fallback).transform((value) => clamp(value, WIKI_GRAPH_LIMITS[key].min, WIKI_GRAPH_LIMITS[key].max));

export const wikiGraphSettingsSchema = z.object({
  search: z.string().catch("").default(""),
  hideUnresolved: z.boolean().catch(false).default(false),
  showOrphans: z.boolean().catch(true).default(true),
  showArrow: z.boolean().catch(false).default(false),
  textFadeMultiplier: ranged("textFadeMultiplier", 0).default(0),
  nodeSizeMultiplier: ranged("nodeSizeMultiplier", 1).default(1),
  lineSizeMultiplier: ranged("lineSizeMultiplier", 1).default(1),
  centerStrength: ranged("centerStrength", inverseCurve(0.1)).default(inverseCurve(0.1)),
  repelStrength: ranged("repelStrength", 10).default(10),
  linkStrength: ranged("linkStrength", inverseCurve(1)).default(inverseCurve(1)),
  linkDistance: ranged("linkDistance", 250).default(250),
});
export type WikiGraphSettings = z.infer<typeof wikiGraphSettingsSchema>;

export const DEFAULT_WIKI_GRAPH_SETTINGS: WikiGraphSettings = wikiGraphSettingsSchema.parse({});

export function parseWikiGraphSettings(raw: unknown): WikiGraphSettings {
  const parsed = wikiGraphSettingsSchema.safeParse(raw);
  return parsed.success ? parsed.data : DEFAULT_WIKI_GRAPH_SETTINGS;
}

export function forcesOf(settings: Pick<WikiGraphSettings, "centerStrength" | "repelStrength" | "linkStrength" | "linkDistance">): WikiForces {
  return {
    centerStrength: curve(settings.centerStrength),
    repelStrength: settings.repelStrength ** 3,
    linkStrength: curve(settings.linkStrength),
    linkDistance: settings.linkDistance,
  };
}

export function nodeWeights(nodeCount: number, edges: readonly WikiGraphEdge[]): number[] {
  const weights = new Array<number>(nodeCount).fill(0);
  for (const edge of edges) {
    if (weights[edge.source] === undefined || weights[edge.target] === undefined) continue;
    const count = edge.mutual ? 2 : 1;
    weights[edge.source]! += count;
    weights[edge.target]! += count;
  }
  return weights;
}

export function nodeSize(weight: number, multiplier: number): number {
  return multiplier * Math.max(8, Math.min(3 * Math.sqrt(weight + 1), 30));
}

export function nodeScaleAt(scale: number): number {
  return Math.sqrt(1 / scale);
}

export function textAlphaAt(scale: number, fadeMultiplier: number): number {
  return clamp(Math.log2(scale) + 1 - fadeMultiplier, 0, 1);
}

export function arrowAlphaAt(scale: number): number {
  return clamp(2 * (scale - 0.3), 0, 1);
}

export function labelFontSize(size: number): number {
  return 14 + size / 4;
}

export const LABEL_WRAP_WIDTH = 300;
export const LABEL_GAP = 5;
export const LABEL_HOVER_SHIFT = 15;
export const DIMMED_ALPHA = 0.2;

export function ease(current: number, target: number, keep = 0.9): number {
  return current * keep + target * (1 - keep);
}

export const MIN_SCALE = 1 / 128;
export const MAX_SCALE = 8;
export const ZOOM_KEEP = 0.85;

export function clampScale(scale: number): number {
  return clamp(scale, MIN_SCALE, MAX_SCALE);
}

export function wheelZoomFactor(deltaY: number, deltaMode: number): number {
  const pixels = deltaMode === 1 ? deltaY * 40 : deltaMode === 2 ? deltaY * 800 : deltaY;
  return Math.pow(1.5, -pixels / 120);
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}
