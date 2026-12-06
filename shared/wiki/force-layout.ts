import type { WikiGraphEdge } from "./graph.ts";

export interface Vec2 {
  x: number;
  y: number;
}

export interface WikiForces {
  centerStrength: number;
  repelStrength: number;
  linkStrength: number;
  linkDistance: number;
}

const DEFAULT_WIKI_FORCES: WikiForces = { centerStrength: 0.1, repelStrength: 1000, linkStrength: 1, linkDistance: 250 };

export interface WikiForceLayoutOptions {
  seed?: bigint;
  forces?: WikiForces;
  positions?: readonly (Vec2 | undefined)[];
  alpha?: number;
}

const ALPHA_MIN = 0.001;
const ALPHA_DECAY = 1 - Math.pow(0.001, 1.0 / 300.0);
const VELOCITY_FACTOR = 0.6;
const THETA2 = 0.81;
const CHARGE_DISTANCE_MIN2 = 900.0;
const COLLIDE_RADIUS = 60.0;
const COLLIDE_STRENGTH = 0.5;
const SEED_AREA = 3600.0;

const DEFAULT_JIGGLE_SEED = 0x9e3779b97f4a7c15n;
const LCG_MULTIPLIER = 6_364_136_223_846_793_005n;
const LCG_INCREMENT = 1_442_695_040_888_963_407n;
const U64_MASK = 0xffffffffffffffffn;

interface Cell {
  children: [number, number, number, number];
  head: number;
  isLeaf: boolean;
  mass: number;
  centerSumX: number;
  centerSumY: number;
}

const newCell = (): Cell => ({ children: [-1, -1, -1, -1], head: -1, isLeaf: true, mass: 0, centerSumX: 0, centerSumY: 0 });

export class WikiForceLayout {
  private readonly px: Float64Array;
  private readonly py: Float64Array;
  private readonly vx: Float64Array;
  private readonly vy: Float64Array;
  private readonly fixedAt: (Vec2 | undefined)[];
  private readonly linkSource: Int32Array;
  private readonly linkTarget: Int32Array;
  private readonly linkBaseStrengths: Float64Array;
  private readonly linkBiases: Float64Array;
  private forces: WikiForces;
  private rngState: bigint;
  private currentAlpha: number;
  private alphaGoal = 0;

  constructor(nodeCount: number, edges: readonly WikiGraphEdge[], options: WikiForceLayoutOptions = {}) {
    this.rngState = (options.seed ?? DEFAULT_JIGGLE_SEED) & U64_MASK;
    this.forces = { ...(options.forces ?? DEFAULT_WIKI_FORCES) };
    this.currentAlpha = options.alpha ?? 1;
    this.px = new Float64Array(nodeCount);
    this.py = new Float64Array(nodeCount);
    this.vx = new Float64Array(nodeCount);
    this.vy = new Float64Array(nodeCount);
    this.fixedAt = new Array<Vec2 | undefined>(nodeCount).fill(undefined);

    const sources: number[] = [];
    const targets: number[] = [];
    const related: number[][] = Array.from({ length: nodeCount }, () => []);
    for (const edge of edges) {
      const { source, target } = edge;
      if (!this.contains(source) || !this.contains(target) || source === target) continue;
      sources.push(source);
      targets.push(target);
      if (edge.mutual) {
        sources.push(target);
        targets.push(source);
      }
      related[source]!.push(target);
      related[target]!.push(source);
    }
    this.linkSource = Int32Array.from(sources);
    this.linkTarget = Int32Array.from(targets);
    const counts = new Float64Array(nodeCount);
    for (let k = 0; k < sources.length; k++) {
      counts[sources[k]!]! += 1;
      counts[targets[k]!]! += 1;
    }
    this.linkBaseStrengths = Float64Array.from(sources, (source, k) => 1.0 / Math.min(counts[source]!, counts[targets[k]!]!));
    this.linkBiases = Float64Array.from(sources, (source, k) => counts[source]! / (counts[source]! + counts[targets[k]!]!));

    this.seedPositions(options.positions ?? [], related);
  }

  get positions(): Vec2[] {
    return Array.from(this.px, (x, i) => ({ x, y: this.py[i]! }));
  }

  get xs(): Float64Array {
    return this.px;
  }

  get ys(): Float64Array {
    return this.py;
  }

  get alpha(): number {
    return this.currentAlpha;
  }

  get isSettled(): boolean {
    return this.currentAlpha <= ALPHA_MIN;
  }

  tick(): boolean {
    const n = this.px.length;
    if (n === 0 || this.isSettled) return false;
    this.currentAlpha += (this.alphaGoal - this.currentAlpha) * ALPHA_DECAY;

    this.applyCenterPull();
    this.applyLinks();
    this.applyCharge();
    this.applyCollide();

    for (let i = 0; i < n; i++) {
      const fixed = this.fixedAt[i];
      if (fixed) {
        this.px[i] = fixed.x;
        this.py[i] = fixed.y;
        this.vx[i] = 0;
        this.vy[i] = 0;
      } else {
        this.vx[i]! *= VELOCITY_FACTOR;
        this.vy[i]! *= VELOCITY_FACTOR;
        this.px[i]! += this.vx[i]!;
        this.py[i]! += this.vy[i]!;
      }
    }
    return true;
  }

  reheat(target = 0.3): void {
    this.currentAlpha = Math.max(this.currentAlpha, target);
  }

  set alphaTarget(value: number) {
    this.alphaGoal = value;
  }

  get alphaTarget(): number {
    return this.alphaGoal;
  }

  setForces(forces: WikiForces): void {
    this.forces = { ...forces };
  }

  fix(index: number, point: Vec2): void {
    if (!this.contains(index)) return;
    this.fixedAt[index] = { x: point.x, y: point.y };
    this.px[index] = point.x;
    this.py[index] = point.y;
  }

  unfix(index: number): void {
    if (!this.contains(index)) return;
    this.fixedAt[index] = undefined;
  }

  private contains(index: number): boolean {
    return Number.isInteger(index) && index >= 0 && index < this.px.length;
  }

  private seedPositions(carried: readonly (Vec2 | undefined)[], related: readonly number[][]): void {
    const n = this.px.length;
    const placed = new Uint8Array(n);
    let reach2 = 0;
    let fresh = 0;
    for (let i = 0; i < n; i++) {
      const point = carried[i];
      if (point === undefined || !Number.isFinite(point.x) || !Number.isFinite(point.y)) {
        fresh += 1;
        continue;
      }
      this.px[i] = point.x;
      this.py[i] = point.y;
      placed[i] = 1;
      reach2 = Math.max(reach2, point.x * point.x + point.y * point.y);
    }
    if (fresh === 0) return;
    const area = SEED_AREA * fresh;
    const reach = Math.sqrt(reach2);
    const band = Math.sqrt(area / Math.PI + reach2) - reach;
    const box = Math.sqrt(area);
    for (let i = 0; i < n; i++) {
      if (placed[i]) continue;
      let sumX = 0;
      let sumY = 0;
      let count = 0;
      for (const other of related[i]!) {
        if (!placed[other]) continue;
        sumX += this.px[other]!;
        sumY += this.py[other]!;
        count += 1;
      }
      if (count > 0) {
        this.px[i] = sumX / count + (this.random() - 0.5) * box;
        this.py[i] = sumY / count + (this.random() - 0.5) * box;
      } else {
        const angle = 2 * this.random() * Math.PI;
        const radius = reach + Math.sqrt(this.random()) * band;
        this.px[i] = radius * Math.cos(angle);
        this.py[i] = radius * Math.sin(angle);
      }
      placed[i] = 1;
    }
  }

  private applyCenterPull(): void {
    const factor = this.forces.centerStrength * this.currentAlpha;
    for (let i = 0; i < this.px.length; i++) {
      this.vx[i]! -= this.px[i]! * factor;
      this.vy[i]! -= this.py[i]! * factor;
    }
  }

  private applyLinks(): void {
    const { px, py, vx, vy } = this;
    const pull = this.currentAlpha * this.forces.linkStrength;
    const rest = this.forces.linkDistance;
    for (let k = 0; k < this.linkSource.length; k++) {
      const s = this.linkSource[k]!;
      const t = this.linkTarget[k]!;
      let dx = px[t]! + vx[t]! - (px[s]! + vx[s]!);
      let dy = py[t]! + vy[t]! - (py[s]! + vy[s]!);
      if (dx === 0) dx = this.jiggle();
      if (dy === 0) dy = this.jiggle();
      const length = Math.sqrt(dx * dx + dy * dy);
      const strength = ((length - rest) / length) * pull * this.linkBaseStrengths[k]!;
      const pushX = dx * strength;
      const pushY = dy * strength;
      const bias = this.linkBiases[k]!;
      vx[t]! -= pushX * bias;
      vy[t]! -= pushY * bias;
      vx[s]! += pushX * (1 - bias);
      vy[s]! += pushY * (1 - bias);
    }
  }

  private applyCollide(): void {
    const { px, py, vx, vy } = this;
    const n = px.length;
    if (n <= 1) return;
    const reach = COLLIDE_RADIUS * 2;
    const reach2 = reach * reach;
    const OFFSET = 1 << 20;
    const SPAN = 1 << 21;
    const cellX = new Int32Array(n);
    const cellY = new Int32Array(n);
    const grid = new Map<number, number[]>();
    for (let i = 0; i < n; i++) {
      const cx = Math.floor((px[i]! + vx[i]!) / reach);
      const cy = Math.floor((py[i]! + vy[i]!) / reach);
      cellX[i] = cx;
      cellY[i] = cy;
      const key = (cx + OFFSET) * SPAN + (cy + OFFSET);
      const bucket = grid.get(key);
      if (bucket) bucket.push(i);
      else grid.set(key, [i]);
    }
    for (let i = 0; i < n; i++) {
      const nextX = px[i]! + vx[i]!;
      const nextY = py[i]! + vy[i]!;
      for (let gx = cellX[i]! - 1; gx <= cellX[i]! + 1; gx++) {
        for (let gy = cellY[i]! - 1; gy <= cellY[i]! + 1; gy++) {
          const bucket = grid.get((gx + OFFSET) * SPAN + (gy + OFFSET));
          if (!bucket) continue;
          for (const j of bucket) {
            if (j <= i) continue;
            let dx = nextX - px[j]! - vx[j]!;
            let dy = nextY - py[j]! - vy[j]!;
            let d2 = dx * dx + dy * dy;
            if (d2 >= reach2) continue;
            if (dx === 0) {
              dx = this.jiggle();
              d2 += dx * dx;
            }
            if (dy === 0) {
              dy = this.jiggle();
              d2 += dy * dy;
            }
            const distance = Math.sqrt(d2);
            const push = ((reach - distance) / distance) * COLLIDE_STRENGTH * 0.5;
            vx[i]! += dx * push;
            vy[i]! += dy * push;
            vx[j]! -= dx * push;
            vy[j]! -= dy * push;
          }
        }
      }
    }
  }

  private applyCharge(): void {
    const { px, py } = this;
    const n = px.length;
    if (n <= 1) return;
    const charge = -Math.max(1, this.forces.repelStrength);

    let loX = px[0]!;
    let loY = py[0]!;
    let hiX = px[0]!;
    let hiY = py[0]!;
    for (let i = 0; i < n; i++) {
      loX = Math.min(loX, px[i]!);
      loY = Math.min(loY, py[i]!);
      hiX = Math.max(hiX, px[i]!);
      hiY = Math.max(hiY, py[i]!);
    }
    const side = Math.max(hiX - loX, hiY - loY, 1);

    const cells: Cell[] = [newCell()];
    const nextPoint = new Int32Array(n).fill(-1);
    for (let i = 0; i < n; i++) this.insert(i, cells, nextPoint, loX, loY, side);

    const stackCell: number[] = [];
    const stackX: number[] = [];
    const stackY: number[] = [];
    const stackSide: number[] = [];
    for (let i = 0; i < n; i++) {
      stackCell.push(0);
      stackX.push(loX);
      stackY.push(loY);
      stackSide.push(side);
      while (stackCell.length > 0) {
        const cell = cells[stackCell.pop()!]!;
        const originX = stackX.pop()!;
        const originY = stackY.pop()!;
        const frameSide = stackSide.pop()!;
        if (cell.mass === 0) continue;
        if (!cell.isLeaf) {
          const centroidX = cell.centerSumX / cell.mass;
          const centroidY = cell.centerSumY / cell.mass;
          const dx = centroidX - px[i]!;
          const dy = centroidY - py[i]!;
          const d2 = dx * dx + dy * dy;
          if (frameSide * frameSide < THETA2 * d2) {
            this.applyPointCharge(i, centroidX, centroidY, charge * cell.mass);
          } else {
            const half = frameSide / 2;
            for (let q = 0; q < 4; q++) {
              const child = cell.children[q]!;
              if (child < 0) continue;
              stackCell.push(child);
              stackX.push(originX + (q & 1) * half);
              stackY.push(originY + (q >> 1) * half);
              stackSide.push(half);
            }
          }
        } else {
          let p = cell.head;
          while (p >= 0) {
            if (p !== i) this.applyPointCharge(i, px[p]!, py[p]!, charge);
            p = nextPoint[p]!;
          }
        }
      }
    }
  }

  private insert(i: number, cells: Cell[], nextPoint: Int32Array, rootX: number, rootY: number, rootSide: number): void {
    const { px, py } = this;
    let ci = 0;
    let originX = rootX;
    let originY = rootY;
    let side = rootSide;
    cells[0]!.mass += 1;
    cells[0]!.centerSumX += px[i]!;
    cells[0]!.centerSumY += py[i]!;
    for (;;) {
      const cell = cells[ci]!;
      if (!cell.isLeaf) {
        const half = side / 2;
        const midX = originX + half;
        const midY = originY + half;
        const q = (px[i]! >= midX ? 1 : 0) | (py[i]! >= midY ? 2 : 0);
        if (cell.children[q]! < 0) {
          cells.push(newCell());
          cell.children[q] = cells.length - 1;
        }
        originX += (q & 1) * half;
        originY += (q >> 1) * half;
        side = half;
        ci = cell.children[q]!;
        const child = cells[ci]!;
        child.mass += 1;
        child.centerSumX += px[i]!;
        child.centerSumY += py[i]!;
        continue;
      }
      if (cell.head < 0) {
        cell.head = i;
        return;
      }
      const j = cell.head;
      if ((px[j] === px[i] && py[j] === py[i]) || side < 1e-9) {
        nextPoint[i] = cell.head;
        cell.head = i;
        return;
      }
      const chainHead = cell.head;
      cell.head = -1;
      cell.isLeaf = false;
      const half = side / 2;
      const midX = originX + half;
      const midY = originY + half;
      const qj = (px[j]! >= midX ? 1 : 0) | (py[j]! >= midY ? 2 : 0);
      const child = newCell();
      cells.push(child);
      cell.children[qj] = cells.length - 1;
      let count = 0.0;
      let p = chainHead;
      while (p >= 0) {
        count += 1;
        p = nextPoint[p]!;
      }
      child.head = chainHead;
      child.mass = count;
      child.centerSumX = px[j]! * count;
      child.centerSumY = py[j]! * count;
    }
  }

  private applyPointCharge(i: number, pointX: number, pointY: number, value: number): void {
    let dx = pointX - this.px[i]!;
    let dy = pointY - this.py[i]!;
    let d2 = dx * dx + dy * dy;
    if (dx === 0) {
      dx = this.jiggle();
      d2 += dx * dx;
    }
    if (dy === 0) {
      dy = this.jiggle();
      d2 += dy * dy;
    }
    if (d2 < CHARGE_DISTANCE_MIN2) d2 = Math.sqrt(CHARGE_DISTANCE_MIN2 * d2);
    const scale = (value * this.currentAlpha) / d2;
    this.vx[i]! += dx * scale;
    this.vy[i]! += dy * scale;
  }

  private random(): number {
    this.rngState = (this.rngState * LCG_MULTIPLIER + LCG_INCREMENT) & U64_MASK;
    return Number(this.rngState >> 11n) / 2 ** 53;
  }

  private jiggle(): number {
    return (this.random() - 0.5) * 1e-6;
  }
}
