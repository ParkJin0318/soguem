import type { WikiGraphValue } from "../../../shared/protocol/wiki.ts";
import { WikiForceLayout, type Vec2 } from "../../../shared/wiki/force-layout.ts";
import { t } from "../../../shared/i18n.ts";
import {
  DIMMED_ALPHA, LABEL_GAP, LABEL_HOVER_SHIFT, LABEL_WRAP_WIDTH, ZOOM_KEEP, arrowAlphaAt, clampScale, ease, forcesOf, labelFontSize,
  nodeScaleAt, nodeSize, nodeWeights, textAlphaAt, wheelZoomFactor, type WikiGraphSettings,
} from "../../../shared/wiki/graph-view.ts";

const PALETTE_TOKENS = {
  fill: { token: "--color-ink-secondary", alpha: 1 },
  fillFocused: { token: "--color-accent-text", alpha: 1 },
  fillUnresolved: { token: "--color-ink-tertiary", alpha: 1 },
  fillHighlight: { token: "--color-accent", alpha: 1 },
  line: { token: "--color-hairline", alpha: 1 },
  lineHighlight: { token: "--color-accent", alpha: 1 },
  text: { token: "--color-ink", alpha: 1 },
  arrow: { token: "--color-ink", alpha: 0.5 },
  circle: { token: "--color-accent", alpha: 1 },
} as const;
type PaletteRole = keyof typeof PALETTE_TOKENS;
interface Tint { r: number; g: number; b: number; a: number }
type Palette = Record<PaletteRole, Tint>;

const FALLBACK_TINT: Tint = { r: 136, g: 136, b: 136, a: 1 };
const BASE_FONT = 16;
const LINE_HEIGHT = 1.2;
const FRAME_MS = 1000 / 60;
const IDLE_FRAMES = 60;
const MIN_HIT_RADIUS = 6;
const CLICK_SLOP2 = 25;
const FIT_MARGIN = 1.15;

interface NodeView {
  id: string;
  title: string;
  page: boolean;
  weight: number;
  size: number;
  fade: number;
  moveText: number;
  textShown: boolean;
  r: number;
  g: number;
  b: number;
  lines: string[] | null;
  wrapFont: number;
}

interface LinkView {
  source: number;
  target: number;
  mutual: boolean;
  alpha: number;
  arrow: number;
  r: number;
  g: number;
  b: number;
}

type Press =
  | { type: "node"; index: number; startX: number; startY: number; click: boolean }
  | { type: "pan"; baseX: number; baseY: number; startX: number; startY: number };

export type GraphKey = "up" | "down" | "left" | "right" | "zoomin" | "zoomout" | "shift";

export class GraphRenderer {
  private readonly context: CanvasRenderingContext2D;
  private palette: Palette | null = null;
  private fontFamily = "sans-serif";
  private fontWeight = "400";

  private data: WikiGraphValue | null = null;
  private layout: WikiForceLayout | null = null;
  private nodes: NodeView[] = [];
  private links: LinkView[] = [];
  private neighbors: number[][] = [];
  private related = new Uint8Array(0);
  private relatedOf: number | null = null;
  private focusID: string | undefined;
  private focusIndex: number | null = null;
  private settings: WikiGraphSettings;

  private dpr = 1;
  private width = 0;
  private height = 0;
  private scale = 1;
  private targetScale = 1;
  private panX = 0;
  private panY = 0;
  private panvX = 0;
  private panvY = 0;
  private zoomCenterX = 0;
  private zoomCenterY = 0;
  private adjusted = false;

  private hover: number | null = null;
  private press: Press | null = null;
  private mouseX: number | null = null;
  private mouseY: number | null = null;
  private moveInterval = 0;
  private lastMove = 0;
  private readonly keys: Record<GraphKey, boolean> = { up: false, down: false, left: false, right: false, zoomin: false, zoomout: false, shift: false };

  private shown = false;
  private destroyed = false;
  private raf = 0;
  private idleFrames = 0;
  private lastFrame = 0;
  private tickBudget = 0;
  private readonly reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
  private readonly detach: (() => void)[] = [];

  constructor(private readonly canvas: HTMLCanvasElement, settings: WikiGraphSettings, private readonly onOpen: (pageID: string) => void) {
    const context = canvas.getContext("2d");
    if (!context) throw new Error(t("Canvas 2D isn't available."));
    this.context = context;
    this.settings = settings;
    this.listen("pointerdown", this.onPointerDown);
    this.listen("pointermove", this.onPointerMove);
    this.listen("pointerup", this.onPointerUp);
    this.listen("pointercancel", this.onPointerCancel);
    this.listen("pointerleave", this.onPointerLeave);
    canvas.addEventListener("wheel", this.onWheel, { passive: false });
    this.detach.push(() => canvas.removeEventListener("wheel", this.onWheel));
  }

  destroy(): void {
    this.destroyed = true;
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    for (const off of this.detach) off();
    this.detach.length = 0;
  }

  setData(data: WikiGraphValue): void {
    const previous = this.data;
    this.data = data;
    if (previous && sameGraph(previous, data)) {
      data.nodes.forEach((node, index) => {
        const view = this.nodes[index]!;
        if (view.title === node.title) return;
        view.title = node.title;
        view.lines = null;
      });
      this.changed();
      return;
    }
    const before = new Map(this.nodes.map((node, index) => [node.id, index]));
    const oldLayout = this.layout;
    const colors = (this.palette ??= this.readPalette());
    const base = colors.fill;
    const weights = nodeWeights(data.nodes.length, data.edges);
    const carried: (Vec2 | undefined)[] = [];
    const draggedID = this.press?.type === "node" ? this.nodes[this.press.index]?.id : undefined;
    const hoveredID = this.hover === null ? undefined : this.nodes[this.hover]?.id;
    this.nodes = data.nodes.map((node, index): NodeView => {
      const from = before.get(node.id);
      const old = from === undefined ? undefined : this.nodes[from];
      carried.push(from === undefined || !oldLayout ? undefined : { x: oldLayout.xs[from]!, y: oldLayout.ys[from]! });
      return {
        id: node.id, title: node.title, page: node.kind === "page",
        weight: weights[index]!, size: nodeSize(weights[index]!, this.settings.nodeSizeMultiplier),
        fade: old?.fade ?? 0, moveText: old?.moveText ?? 0, textShown: old?.textShown ?? false,
        r: old?.r ?? base.r, g: old?.g ?? base.g, b: old?.b ?? base.b,
        lines: old && old.title === node.title ? old.lines : null, wrapFont: old?.wrapFont ?? 0,
      };
    });
    const line = colors.line;
    const oldLinks = new Map(this.links.map((link) => [`${previous?.nodes[link.source]?.id}\n${previous?.nodes[link.target]?.id}`, link]));
    this.links = data.edges.map((edge): LinkView => {
      const old = oldLinks.get(`${data.nodes[edge.source]?.id}\n${data.nodes[edge.target]?.id}`);
      return {
        source: edge.source, target: edge.target, mutual: edge.mutual === true,
        alpha: old?.alpha ?? DIMMED_ALPHA * line.a, arrow: old?.arrow ?? 0,
        r: old?.r ?? line.r, g: old?.g ?? line.g, b: old?.b ?? line.b,
      };
    });
    this.neighbors = data.nodes.map(() => []);
    for (const edge of data.edges) {
      this.neighbors[edge.source]?.push(edge.target);
      this.neighbors[edge.target]?.push(edge.source);
    }
    this.related = new Uint8Array(data.nodes.length);
    this.relatedOf = null;

    const fresh = oldLayout === null || before.size === 0;
    this.layout = new WikiForceLayout(data.nodes.length, data.edges, {
      forces: forcesOf(this.settings),
      ...(fresh ? {} : { positions: carried, alpha: Math.max(oldLayout.alpha, 0.3) }),
    });
    this.tickBudget = 0;
    const after = new Map(data.nodes.map((node, index) => [node.id, index]));
    this.hover = hoveredID === undefined ? null : after.get(hoveredID) ?? null;
    const dragged = draggedID === undefined ? undefined : after.get(draggedID);
    if (this.press?.type === "node") {
      if (dragged === undefined) this.press = null;
      else this.press.index = dragged;
    }
    this.focusIndex = this.focusID === undefined ? null : after.get(this.focusID) ?? null;
    if (fresh) this.adjusted = false;
    if (!this.adjusted) this.fitNow();
    this.changed();
  }

  setSettings(settings: WikiGraphSettings): void {
    const previous = this.settings;
    this.settings = settings;
    if (previous.nodeSizeMultiplier !== settings.nodeSizeMultiplier) {
      for (const node of this.nodes) node.size = nodeSize(node.weight, settings.nodeSizeMultiplier);
    }
    const forces = forcesOf(settings);
    const before = forcesOf(previous);
    if (this.layout && (Object.keys(forces) as (keyof typeof forces)[]).some((key) => forces[key] !== before[key])) {
      this.layout.setForces(forces);
      this.layout.reheat(0.3);
    }
    this.changed();
  }

  setFocus(pageID: string | undefined): void {
    this.focusID = pageID;
    const index = pageID === undefined ? -1 : this.nodes.findIndex((node) => node.id === pageID);
    this.focusIndex = index < 0 ? null : index;
    this.changed();
  }

  setShown(shown: boolean): void {
    if (this.shown === shown) return;
    this.shown = shown;
    if (shown) {
      this.changed();
      return;
    }
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    this.release();
    this.hover = null;
    this.mouseX = this.mouseY = null;
    this.panvX = this.panvY = 0;
    for (const key of Object.keys(this.keys) as GraphKey[]) this.keys[key] = false;
  }

  resize(cssWidth: number, cssHeight: number): void {
    const dpr = window.devicePixelRatio || 1;
    const width = Math.max(1, Math.round(cssWidth * dpr));
    const height = Math.max(1, Math.round(cssHeight * dpr));
    if (width === this.width && height === this.height && dpr === this.dpr) return;
    this.panX += (width - this.width) / 2;
    this.panY += (height - this.height) / 2;
    this.dpr = dpr;
    this.width = width;
    this.height = height;
    this.canvas.width = width;
    this.canvas.height = height;
    if (!this.adjusted) this.fitNow();
    this.changed();
    if (this.shown) this.draw();
  }

  refreshPalette(): void {
    this.palette = null;
    this.changed();
  }

  fit(): void {
    this.adjusted = false;
    this.panvX = this.panvY = 0;
    this.fitNow();
    this.changed();
  }

  setKey(key: GraphKey, down: boolean): void {
    if (this.keys[key] === down) return;
    this.keys[key] = down;
    this.changed();
  }

  private changed(): void {
    this.idleFrames = 0;
    this.queue();
  }

  private queue(): void {
    if (this.raf !== 0 || !this.shown || this.destroyed) return;
    this.raf = requestAnimationFrame(this.frame);
  }

  private readonly frame = (now: number): void => {
    this.raf = 0;
    if (!this.shown || this.idleFrames > IDLE_FRAMES) return;
    if ((window.devicePixelRatio || 1) !== this.dpr) {
      const rect = this.canvas.getBoundingClientRect();
      this.resize(rect.width, rect.height);
    }
    this.simulate(now);
    this.glide();
    this.updateZoom();
    this.draw();
    this.dropStaleHover();
    this.idleFrames += 1;
    this.queue();
  };

  private simulate(now: number): void {
    const layout = this.layout;
    const elapsed = this.lastFrame === 0 ? FRAME_MS : Math.min(now - this.lastFrame, FRAME_MS * 4);
    this.lastFrame = now;
    if (!layout || layout.isSettled) {
      this.tickBudget = 0;
      return;
    }
    this.idleFrames = 0;
    this.tickBudget += elapsed;
    const steps = this.reducedMotion.matches ? 40 : Math.min(4, Math.floor((this.tickBudget + 1) / FRAME_MS));
    this.tickBudget = Math.max(0, this.tickBudget - steps * FRAME_MS);
    let ticked = false;
    for (let step = 0; step < steps; step += 1) {
      if (!layout.tick()) break;
      ticked = true;
    }
    if (ticked && !this.adjusted) this.fitNow();
  }

  private glide(): void {
    const { keys } = this;
    if (this.press?.type !== "pan") {
      this.panX += (1000 * this.panvX) / 60;
      this.panY += (1000 * this.panvY) / 60;
      const dx = (keys.left ? 1 : 0) - (keys.right ? 1 : 0);
      const dy = (keys.up ? 1 : 0) - (keys.down ? 1 : 0);
      if (dx !== 0 || dy !== 0) {
        this.idleFrames = 0;
        this.adjusted = true;
      }
      const speed = keys.shift ? 3 : 1;
      this.panvX = ease(this.panvX, dx * speed);
      this.panvY = ease(this.panvY, dy * speed);
      if (dx === 0 && Math.abs(this.panvX) < 1e-4) this.panvX = 0;
      if (dy === 0 && Math.abs(this.panvY) < 1e-4) this.panvY = 0;
    }
    if (!keys.zoomin && !keys.zoomout) return;
    const step = 1 + (keys.shift ? 0.1 : 0.03);
    if (keys.zoomin) this.targetScale *= step;
    if (keys.zoomout) this.targetScale /= step;
    this.zoomCenterX = this.zoomCenterY = 0;
    this.adjusted = true;
    this.idleFrames = 0;
  }

  private updateZoom(): void {
    const target = this.targetScale = clampScale(this.targetScale);
    const current = this.scale;
    if ((current > target ? current / target : target / current) - 1 < 0.01) return;
    const centerX = this.zoomCenterX === 0 && this.zoomCenterY === 0 ? this.width / 2 : this.zoomCenterX;
    const centerY = this.zoomCenterX === 0 && this.zoomCenterY === 0 ? this.height / 2 : this.zoomCenterY;
    const worldX = (centerX - this.panX) / current;
    const worldY = (centerY - this.panY) / current;
    this.scale = this.reducedMotion.matches ? target : ease(current, target, ZOOM_KEEP);
    this.panX = centerX - worldX * this.scale;
    this.panY = centerY - worldY * this.scale;
    this.idleFrames = 0;
  }

  private fitNow(): void {
    const layout = this.layout;
    if (!layout || this.nodes.length === 0 || this.width <= 0 || this.height <= 0) return;
    const { xs, ys } = layout;
    let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
    for (let index = 0; index < xs.length; index += 1) {
      minX = Math.min(minX, xs[index]!);
      maxX = Math.max(maxX, xs[index]!);
      minY = Math.min(minY, ys[index]!);
      maxY = Math.max(maxY, ys[index]!);
    }
    const spanX = Math.max(maxX - minX, 1) * FIT_MARGIN;
    const spanY = Math.max(maxY - minY, 1) * FIT_MARGIN;
    const scale = clampScale(Math.min(this.width / spanX, this.height / spanY, 1));
    this.scale = this.targetScale = scale;
    this.panX = this.width / 2 - ((minX + maxX) / 2) * scale;
    this.panY = this.height / 2 - ((minY + maxY) / 2) * scale;
  }

  private highlighted(): number | null {
    return this.press?.type === "node" ? this.press.index : this.hover;
  }

  private draw(): void {
    const { context, width, height, scale, panX, panY, nodes, links, settings } = this;
    const layout = this.layout;
    context.setTransform(1, 0, 0, 1, 0, 0);
    context.globalAlpha = 1;
    context.clearRect(0, 0, width, height);
    if (!layout || nodes.length === 0) return;
    const colors = (this.palette ??= this.readPalette());
    const { xs, ys } = layout;
    const nodeScale = nodeScaleAt(scale);
    const grow = nodeScale * scale;
    const highlight = this.highlighted();
    this.markRelated(highlight);
    const related = this.related;

    const left = -panX / scale;
    const top = -panY / scale;
    const right = left + width / scale;
    const bottom = top + height / scale;

    const thickness = settings.lineSizeMultiplier;
    const reach = thickness / scale;
    const arrowGoal = arrowAlphaAt(scale) * colors.arrow.a;
    context.lineWidth = thickness;
    context.lineCap = "butt";
    let style = "";
    let open = false;
    for (const link of links) {
      const attached = highlight !== null && (link.source === highlight || link.target === highlight);
      const strength = highlight !== null && !attached ? DIMMED_ALPHA : 1;
      const goal = attached ? colors.lineHighlight : colors.line;
      link.alpha = ease(link.alpha, strength * goal.a);
      link.arrow = ease(link.arrow, strength * arrowGoal);
      link.r = ease(link.r, goal.r);
      link.g = ease(link.g, goal.g);
      link.b = ease(link.b, goal.b);
      const sx = xs[link.source]!, sy = ys[link.source]!, tx = xs[link.target]!, ty = ys[link.target]!;
      if (Math.max(sx, tx) + reach < left || Math.min(sx, tx) - reach > right || Math.max(sy, ty) + reach < top || Math.min(sy, ty) - reach > bottom) continue;
      const dx = tx - sx;
      const dy = ty - sy;
      const length = Math.sqrt(dx * dx + dy * dy);
      const from = nodes[link.source]!.size * nodeScale;
      const span = length - from - nodes[link.target]!.size * nodeScale;
      if (span <= 0 || length === 0) continue;
      const next = `rgb(${link.r | 0} ${link.g | 0} ${link.b | 0} / ${link.alpha.toFixed(3)})`;
      if (next !== style) {
        if (open) context.stroke();
        context.beginPath();
        context.strokeStyle = style = next;
        open = true;
      }
      const ux = dx / length;
      const uy = dy / length;
      context.moveTo(panX + (sx + ux * from) * scale, panY + (sy + uy * from) * scale);
      context.lineTo(panX + (sx + ux * (from + span)) * scale, panY + (sy + uy * (from + span)) * scale);
    }
    if (open) context.stroke();

    style = "";
    open = false;
    for (let index = 0; index < nodes.length; index += 1) {
      const node = nodes[index]!;
      const goal = this.fillOf(index, highlight, colors);
      node.fade = ease(node.fade, highlight === null || index === highlight || related[index] === 1 ? 1 : DIMMED_ALPHA);
      node.r = ease(node.r, goal.r);
      node.g = ease(node.g, goal.g);
      node.b = ease(node.b, goal.b);
      node.moveText = node.textShown ? ease(node.moveText, index === highlight ? LABEL_HOVER_SHIFT : 0) : index === highlight ? LABEL_HOVER_SHIFT : 0;
      const x = xs[index]!, y = ys[index]!;
      const radius = node.size * nodeScale;
      if (x + radius + 1 < left || x - radius - 1 > right || y + radius + 1 < top || y - radius - 1 > bottom) continue;
      const next = `rgb(${node.r | 0} ${node.g | 0} ${node.b | 0} / ${(node.fade * goal.a).toFixed(3)})`;
      if (next !== style) {
        if (open) context.fill();
        context.beginPath();
        context.fillStyle = style = next;
        open = true;
      }
      const cx = panX + x * scale;
      const cy = panY + y * scale;
      const drawn = node.size * grow;
      context.moveTo(cx + drawn, cy);
      context.arc(cx, cy, drawn, 0, Math.PI * 2);
    }
    if (open) context.fill();

    if (settings.showArrow) this.drawArrows(colors, nodeScale, reach, left, top, right, bottom);

    if (highlight !== null) {
      const node = nodes[highlight]!;
      const ring = Math.max(1, 1 / scale / nodeScale);
      context.beginPath();
      context.lineWidth = ring * grow;
      context.strokeStyle = cssColor(colors.circle, colors.circle.a);
      context.arc(panX + xs[highlight]! * scale, panY + ys[highlight]! * scale, (node.size + ring / 2) * grow, 0, Math.PI * 2);
      context.stroke();
    }

    this.drawLabels(colors, highlight, nodeScale, left, top, right, bottom);
    context.setTransform(1, 0, 0, 1, 0, 0);
    context.globalAlpha = 1;
  }

  private drawArrows(colors: Palette, nodeScale: number, reach: number, left: number, top: number, right: number, bottom: number): void {
    const { context, scale, panX, panY, nodes } = this;
    const { xs, ys } = this.layout!;
    const unit = 2 * Math.sqrt(this.settings.lineSizeMultiplier);
    for (const link of this.links) {
      if (link.arrow <= 0.001) continue;
      const sx = xs[link.source]!, sy = ys[link.source]!, tx = xs[link.target]!, ty = ys[link.target]!;
      if (Math.max(sx, tx) + reach < left || Math.min(sx, tx) - reach > right || Math.max(sy, ty) + reach < top || Math.min(sy, ty) - reach > bottom) continue;
      const dx = tx - sx;
      const dy = ty - sy;
      const length = Math.sqrt(dx * dx + dy * dy);
      if (length <= reach) continue;
      const ux = dx / length;
      const uy = dy / length;
      context.fillStyle = cssColor(colors.arrow, link.arrow);
      context.beginPath();
      const head = (x: number, y: number, radius: number, ax: number, ay: number) => {
        const tipX = panX + (x - ax * (radius + 1)) * scale;
        const tipY = panY + (y - ay * (radius + 1)) * scale;
        context.moveTo(tipX, tipY);
        context.lineTo(tipX + (-4 * ax + 2 * ay) * unit, tipY + (-4 * ay - 2 * ax) * unit);
        context.lineTo(tipX - 3 * ax * unit, tipY - 3 * ay * unit);
        context.lineTo(tipX + (-4 * ax - 2 * ay) * unit, tipY + (-4 * ay + 2 * ax) * unit);
        context.closePath();
      };
      head(tx, ty, nodes[link.target]!.size * nodeScale, ux, uy);
      if (link.mutual) head(sx, sy, nodes[link.source]!.size * nodeScale, -ux, -uy);
      context.fill();
    }
  }

  private drawLabels(colors: Palette, highlight: number | null, nodeScale: number, left: number, top: number, right: number, bottom: number): void {
    const { context, scale, panX, panY, nodes } = this;
    const { xs, ys } = this.layout!;
    const zoomAlpha = textAlphaAt(scale, this.settings.textFadeMultiplier);
    context.font = `${this.fontWeight} ${BASE_FONT}px ${this.fontFamily}`;
    context.textAlign = "center";
    context.textBaseline = "top";
    context.fillStyle = cssColor(colors.text, 1);
    for (let index = 0; index < nodes.length; index += 1) {
      const node = nodes[index]!;
      const pointed = index === highlight;
      const alpha = (pointed ? 1 : zoomAlpha * node.fade) * colors.text.a;
      const x = xs[index]!, y = ys[index]!;
      node.textShown = alpha > 0.001 && (pointed || !(x + 300 < left || x - 300 > right || y + 200 < top || y > bottom));
      if (!node.textShown) continue;
      const font = labelFontSize(node.size);
      if (node.lines === null || node.wrapFont !== font) {
        node.lines = wrapLabel(context, node.title, (LABEL_WRAP_WIDTH * BASE_FONT) / font);
        node.wrapFont = font;
      }
      const textScale = pointed && scale < 1 ? 1 / scale : nodeScale;
      const zoom = (font * textScale * scale) / BASE_FONT;
      context.setTransform(zoom, 0, 0, zoom, panX + x * scale, panY + (y + (node.size + LABEL_GAP) * nodeScale) * scale + node.moveText);
      context.globalAlpha = alpha;
      for (let line = 0; line < node.lines.length; line += 1) context.fillText(node.lines[line]!, 0, line * BASE_FONT * LINE_HEIGHT);
    }
  }

  private fillOf(index: number, highlight: number | null, colors: Palette): Tint {
    if (index === highlight) return colors.fillHighlight;
    if (index === this.focusIndex && colors.fillFocused.a > 0) return colors.fillFocused;
    return this.nodes[index]!.page ? colors.fill : colors.fillUnresolved;
  }

  private markRelated(highlight: number | null): void {
    if (highlight === this.relatedOf) return;
    this.relatedOf = highlight;
    this.related.fill(0);
    if (highlight === null) return;
    for (const other of this.neighbors[highlight] ?? []) this.related[other] = 1;
  }

  private readPalette(): Palette {
    const probe = document.createElement("span");
    probe.style.display = "none";
    (this.canvas.parentElement ?? document.body).appendChild(probe);
    const palette = {} as Palette;
    for (const role of Object.keys(PALETTE_TOKENS) as PaletteRole[]) {
      const { token, alpha } = PALETTE_TOKENS[role];
      probe.style.color = `var(${token})`;
      const parsed = parseColor(getComputedStyle(probe).color);
      palette[role] = parsed ? { ...parsed, a: parsed.a * alpha } : { ...FALLBACK_TINT, a: alpha };
    }
    probe.remove();
    const style = getComputedStyle(this.canvas);
    this.fontFamily = style.fontFamily || "sans-serif";
    this.fontWeight = style.fontWeight || "400";
    for (const node of this.nodes) node.lines = null;
    return palette;
  }

  private listen<K extends "pointerdown" | "pointermove" | "pointerup" | "pointercancel" | "pointerleave">(type: K, handler: (event: PointerEvent) => void): void {
    this.canvas.addEventListener(type, handler);
    this.detach.push(() => this.canvas.removeEventListener(type, handler));
  }

  private point(event: MouseEvent): [number, number] {
    const rect = this.canvas.getBoundingClientRect();
    return [(event.clientX - rect.left) * this.dpr, (event.clientY - rect.top) * this.dpr];
  }

  private hitTest(px: number, py: number): number | null {
    const layout = this.layout;
    if (!layout) return null;
    const { xs, ys } = layout;
    const grow = nodeScaleAt(this.scale) * this.scale;
    let best: number | null = null;
    let bestDistance = Infinity;
    for (let index = 0; index < this.nodes.length; index += 1) {
      const distance = Math.hypot(this.panX + xs[index]! * this.scale - px, this.panY + ys[index]! * this.scale - py);
      if (distance <= Math.max(this.nodes[index]!.size * grow, MIN_HIT_RADIUS) && distance < bestDistance) {
        best = index;
        bestDistance = distance;
      }
    }
    return best;
  }

  private dropStaleHover(): void {
    const { hover, mouseX, mouseY, layout } = this;
    if (hover === null || mouseX === null || mouseY === null || !layout) return;
    const reach = Math.max(this.nodes[hover]!.size * nodeScaleAt(this.scale) * this.scale, MIN_HIT_RADIUS) + 2;
    if (Math.hypot(this.panX + layout.xs[hover]! * this.scale - mouseX, this.panY + layout.ys[hover]! * this.scale - mouseY) <= reach) return;
    this.hover = null;
    this.syncCursor();
    this.idleFrames = 0;
  }

  private syncCursor(): void {
    const pointed = this.highlighted();
    this.canvas.style.cursor = this.press ? "grabbing" : pointed !== null && this.nodes[pointed]?.page ? "pointer" : "grab";
  }

  private release(): void {
    const press = this.press;
    this.press = null;
    if (press?.type !== "node" || !this.layout) return;
    this.layout.unfix(press.index);
    this.layout.alphaTarget = 0;
  }

  private readonly onPointerDown = (event: PointerEvent): void => {
    if (event.button !== 0) return;
    const [px, py] = this.point(event);
    this.canvas.setPointerCapture(event.pointerId);
    this.mouseX = px;
    this.mouseY = py;
    const index = this.hitTest(px, py);
    if (index !== null) {
      this.press = { type: "node", index, startX: px, startY: py, click: true };
      this.adjusted = true;
    } else {
      this.press = { type: "pan", baseX: this.panX, baseY: this.panY, startX: px, startY: py };
      this.lastMove = performance.now();
      this.moveInterval = 0;
      this.panvX = this.panvY = 0;
    }
    this.syncCursor();
    this.changed();
  };

  private readonly onPointerMove = (event: PointerEvent): void => {
    const [px, py] = this.point(event);
    this.mouseX = px;
    this.mouseY = py;
    const press = this.press;
    if (press?.type === "node") {
      const dx = px - press.startX;
      const dy = py - press.startY;
      if (dx * dx + dy * dy > CLICK_SLOP2) press.click = false;
      const layout = this.layout;
      if (!layout) return;
      layout.fix(press.index, { x: (px - this.panX) / this.scale, y: (py - this.panY) / this.scale });
      layout.reheat(0.3);
      layout.alphaTarget = 0.3;
      this.changed();
    } else if (press?.type === "pan") {
      const nextX = press.baseX + px - press.startX;
      const nextY = press.baseY + py - press.startY;
      const now = performance.now();
      this.moveInterval = ease(this.moveInterval, now - this.lastMove, 0.8);
      this.lastMove = now;
      this.panvX = ease(this.panvX, nextX - this.panX, 0.8);
      this.panvY = ease(this.panvY, nextY - this.panY, 0.8);
      this.panX = nextX;
      this.panY = nextY;
      this.adjusted = true;
      this.changed();
    } else {
      const next = this.hitTest(px, py);
      if (next === this.hover) return;
      this.hover = next;
      this.syncCursor();
      this.changed();
    }
  };

  private readonly onPointerUp = (event: PointerEvent): void => {
    const press = this.press;
    if (this.canvas.hasPointerCapture(event.pointerId)) this.canvas.releasePointerCapture(event.pointerId);
    if (press?.type === "node") {
      const node = this.nodes[press.index];
      this.release();
      if (press.click && node?.page) this.onOpen(node.id);
    } else if (press?.type === "pan") {
      this.press = null;
      const rest = performance.now() - this.lastMove;
      this.moveInterval = ease(this.moveInterval, rest, 0.8);
      if (rest > 100 || this.moveInterval <= 0 || this.reducedMotion.matches) this.panvX = this.panvY = 0;
      else {
        this.panvX /= this.moveInterval;
        this.panvY /= this.moveInterval;
      }
    }
    const [px, py] = this.point(event);
    this.hover = this.hitTest(px, py);
    this.syncCursor();
    this.changed();
  };

  private readonly onPointerCancel = (): void => {
    this.release();
    this.panvX = this.panvY = 0;
    this.syncCursor();
    this.changed();
  };

  private readonly onPointerLeave = (): void => {
    if (this.press) return;
    this.mouseX = this.mouseY = null;
    if (this.hover === null) return;
    this.hover = null;
    this.syncCursor();
    this.changed();
  };

  private readonly onWheel = (event: WheelEvent): void => {
    event.preventDefault();
    const [px, py] = this.point(event);
    this.targetScale = clampScale(this.targetScale * wheelZoomFactor(event.deltaY, event.deltaMode));
    if (this.targetScale < this.scale) this.zoomCenterX = this.zoomCenterY = 0;
    else {
      this.zoomCenterX = px;
      this.zoomCenterY = py;
    }
    this.adjusted = true;
    this.changed();
  };
}

function sameGraph(a: WikiGraphValue, b: WikiGraphValue): boolean {
  if (a.nodes.length !== b.nodes.length || a.edges.length !== b.edges.length) return false;
  for (let index = 0; index < a.nodes.length; index += 1) {
    if (a.nodes[index]!.id !== b.nodes[index]!.id || a.nodes[index]!.kind !== b.nodes[index]!.kind) return false;
  }
  for (let index = 0; index < a.edges.length; index += 1) {
    const x = a.edges[index]!;
    const y = b.edges[index]!;
    if (x.source !== y.source || x.target !== y.target || (x.mutual === true) !== (y.mutual === true)) return false;
  }
  return true;
}

function wrapLabel(context: CanvasRenderingContext2D, text: string, width: number): string[] {
  if (context.measureText(text).width <= width) return [text];
  const lines: string[] = [];
  let line = "";
  for (const word of text.split(/\s+/).filter((part) => part !== "")) {
    const next = line === "" ? word : `${line} ${word}`;
    if (line !== "" && context.measureText(next).width > width) {
      lines.push(line);
      line = word;
    } else {
      line = next;
    }
  }
  if (line !== "") lines.push(line);
  return lines.length === 0 ? [text] : lines;
}

const RGB = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)(?:\s*[,/]\s*([\d.]+%?))?\s*\)$/i;

function parseColor(value: string): Tint | null {
  const match = RGB.exec(value.trim());
  if (!match) return null;
  const alpha = match[4] === undefined ? 1 : match[4].endsWith("%") ? parseFloat(match[4]) / 100 : parseFloat(match[4]);
  return { r: Number(match[1]), g: Number(match[2]), b: Number(match[3]), a: Math.min(Math.max(alpha, 0), 1) };
}

function cssColor(tint: Tint, alpha: number): string {
  return `rgb(${tint.r | 0} ${tint.g | 0} ${tint.b | 0} / ${alpha.toFixed(3)})`;
}
