use std::collections::HashMap;
use std::f64::consts::PI;

use super::graph::WikiGraphEdge;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WikiForces {
    pub center_strength: f64,
    pub repel_strength: f64,
    pub link_strength: f64,
    pub link_distance: f64,
}

impl Default for WikiForces {
    fn default() -> Self {
        WikiForces { center_strength: 0.1, repel_strength: 1000.0, link_strength: 1.0, link_distance: 250.0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WikiForceLayoutOptions {
    pub seed: Option<u64>,
    pub forces: Option<WikiForces>,
    pub positions: Option<Vec<Option<Vec2>>>,
    pub alpha: Option<f64>,
}

pub const REHEAT_ALPHA: f64 = 0.3;

const ALPHA_MIN: f64 = 0.001;
const VELOCITY_FACTOR: f64 = 0.6;
const THETA2: f64 = 0.81;
const CHARGE_DISTANCE_MIN2: f64 = 900.0;
const COLLIDE_RADIUS: f64 = 60.0;
const COLLIDE_STRENGTH: f64 = 0.5;
const SEED_AREA: f64 = 3600.0;

const DEFAULT_JIGGLE_SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const LCG_MULTIPLIER: u64 = 6_364_136_223_846_793_005;
const LCG_INCREMENT: u64 = 1_442_695_040_888_963_407;

#[derive(Clone, Debug)]
struct Dice(u64);

impl Dice {
    fn random(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(LCG_MULTIPLIER).wrapping_add(LCG_INCREMENT);
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn jiggle(&mut self) -> f64 {
        (self.random() - 0.5) * 1e-6
    }
}

#[derive(Clone, Debug)]
struct Link {
    source: usize,
    target: usize,
    strength: f64,
    bias: f64,
}

#[derive(Clone, Debug)]
struct Cell {
    children: [Option<usize>; 4],
    head: Option<usize>,
    is_leaf: bool,
    mass: f64,
    center_sum_x: f64,
    center_sum_y: f64,
}

impl Cell {
    fn new() -> Self {
        Cell { children: [None; 4], head: None, is_leaf: true, mass: 0.0, center_sum_x: 0.0, center_sum_y: 0.0 }
    }

    fn add(&mut self, x: f64, y: f64) {
        self.mass += 1.0;
        self.center_sum_x += x;
        self.center_sum_y += y;
    }
}

#[derive(Clone, Copy)]
struct Frame {
    x: f64,
    y: f64,
    side: f64,
}

impl Frame {
    fn quadrant(&self, x: f64, y: f64) -> usize {
        let half = self.side / 2.0;
        usize::from(x >= self.x + half) | usize::from(y >= self.y + half) << 1
    }

    fn child(&self, quadrant: usize) -> Frame {
        let half = self.side / 2.0;
        Frame { x: self.x + (quadrant & 1) as f64 * half, y: self.y + (quadrant >> 1) as f64 * half, side: half }
    }
}

#[derive(Clone, Debug)]
pub struct WikiForceLayout {
    px: Vec<f64>,
    py: Vec<f64>,
    vx: Vec<f64>,
    vy: Vec<f64>,
    fixed_at: Vec<Option<Vec2>>,
    links: Vec<Link>,
    forces: WikiForces,
    dice: Dice,
    current_alpha: f64,
    alpha_goal: f64,
    alpha_decay: f64,
}

impl WikiForceLayout {
    pub fn new(node_count: usize, edges: &[WikiGraphEdge], options: WikiForceLayoutOptions) -> Self {
        let mut pairs = Vec::new();
        let mut related: Vec<Vec<usize>> = vec![Vec::new(); node_count];
        for edge in edges {
            let known = |index: i64| usize::try_from(index).ok().filter(|index| *index < node_count);
            let (Some(source), Some(target)) = (known(edge.source), known(edge.target)) else { continue };
            if source == target {
                continue;
            }
            pairs.push((source, target));
            if edge.mutual == Some(true) {
                pairs.push((target, source));
            }
            related[source].push(target);
            related[target].push(source);
        }
        let mut counts = vec![0.0_f64; node_count];
        for (source, target) in &pairs {
            counts[*source] += 1.0;
            counts[*target] += 1.0;
        }
        let links = pairs
            .into_iter()
            .map(|(source, target)| Link {
                source,
                target,
                strength: 1.0 / counts[source].min(counts[target]),
                bias: counts[source] / (counts[source] + counts[target]),
            })
            .collect();
        let mut layout = WikiForceLayout {
            px: vec![0.0; node_count],
            py: vec![0.0; node_count],
            vx: vec![0.0; node_count],
            vy: vec![0.0; node_count],
            fixed_at: vec![None; node_count],
            links,
            forces: options.forces.unwrap_or_default(),
            dice: Dice(options.seed.unwrap_or(DEFAULT_JIGGLE_SEED)),
            current_alpha: options.alpha.unwrap_or(1.0),
            alpha_goal: 0.0,
            alpha_decay: 1.0 - 0.001_f64.powf(1.0 / 300.0),
        };
        layout.seed_positions(options.positions.as_deref().unwrap_or_default(), &related);
        layout
    }

    pub fn positions(&self) -> Vec<Vec2> {
        self.px.iter().zip(&self.py).map(|(x, y)| Vec2 { x: *x, y: *y }).collect()
    }

    pub fn xs(&self) -> &[f64] {
        &self.px
    }

    pub fn ys(&self) -> &[f64] {
        &self.py
    }

    pub fn alpha(&self) -> f64 {
        self.current_alpha
    }

    pub fn is_settled(&self) -> bool {
        self.current_alpha <= ALPHA_MIN
    }

    pub fn tick(&mut self) -> bool {
        if self.px.is_empty() || self.is_settled() {
            return false;
        }
        self.current_alpha += (self.alpha_goal - self.current_alpha) * self.alpha_decay;

        self.apply_center_pull();
        self.apply_links();
        self.apply_charge();
        self.apply_collide();

        for i in 0..self.px.len() {
            if let Some(fixed) = self.fixed_at[i] {
                self.px[i] = fixed.x;
                self.py[i] = fixed.y;
                self.vx[i] = 0.0;
                self.vy[i] = 0.0;
            } else {
                self.vx[i] *= VELOCITY_FACTOR;
                self.vy[i] *= VELOCITY_FACTOR;
                self.px[i] += self.vx[i];
                self.py[i] += self.vy[i];
            }
        }
        true
    }

    pub fn reheat(&mut self, target: f64) {
        self.current_alpha = self.current_alpha.max(target);
    }

    pub fn alpha_target(&self) -> f64 {
        self.alpha_goal
    }

    pub fn set_alpha_target(&mut self, value: f64) {
        self.alpha_goal = value;
    }

    pub fn set_forces(&mut self, forces: WikiForces) {
        self.forces = forces;
    }

    pub fn fix(&mut self, index: usize, point: Vec2) {
        if index < self.px.len() {
            self.fixed_at[index] = Some(point);
            self.px[index] = point.x;
            self.py[index] = point.y;
        }
    }

    pub fn unfix(&mut self, index: usize) {
        if index < self.px.len() {
            self.fixed_at[index] = None;
        }
    }

    fn seed_positions(&mut self, carried: &[Option<Vec2>], related: &[Vec<usize>]) {
        let n = self.px.len();
        let mut placed = vec![false; n];
        let mut reach2 = 0.0_f64;
        let mut fresh = 0;
        for i in 0..n {
            let Some(point) = carried.get(i).copied().flatten().filter(|point| point.x.is_finite() && point.y.is_finite()) else {
                fresh += 1;
                continue;
            };
            self.px[i] = point.x;
            self.py[i] = point.y;
            placed[i] = true;
            reach2 = reach2.max(point.x * point.x + point.y * point.y);
        }
        if fresh == 0 {
            return;
        }
        let area = SEED_AREA * f64::from(fresh);
        let reach = reach2.sqrt();
        let band = (area / PI + reach2).sqrt() - reach;
        let side = area.sqrt();
        for i in 0..n {
            if placed[i] {
                continue;
            }
            let (mut sum_x, mut sum_y, mut count) = (0.0, 0.0, 0.0);
            for &other in related[i].iter().filter(|other| placed[**other]) {
                sum_x += self.px[other];
                sum_y += self.py[other];
                count += 1.0;
            }
            if count > 0.0 {
                self.px[i] = sum_x / count + (self.dice.random() - 0.5) * side;
                self.py[i] = sum_y / count + (self.dice.random() - 0.5) * side;
            } else {
                let angle = 2.0 * self.dice.random() * PI;
                let radius = reach + self.dice.random().sqrt() * band;
                self.px[i] = radius * angle.cos();
                self.py[i] = radius * angle.sin();
            }
            placed[i] = true;
        }
    }

    fn apply_center_pull(&mut self) {
        let factor = self.forces.center_strength * self.current_alpha;
        for i in 0..self.px.len() {
            self.vx[i] -= self.px[i] * factor;
            self.vy[i] -= self.py[i] * factor;
        }
    }

    fn apply_links(&mut self) {
        let WikiForceLayout { px, py, vx, vy, links, dice, .. } = self;
        let pull = self.current_alpha * self.forces.link_strength;
        let rest = self.forces.link_distance;
        for &Link { source: s, target: t, strength, bias } in links.iter() {
            let mut dx = px[t] + vx[t] - (px[s] + vx[s]);
            let mut dy = py[t] + vy[t] - (py[s] + vy[s]);
            if dx == 0.0 {
                dx = dice.jiggle();
            }
            if dy == 0.0 {
                dy = dice.jiggle();
            }
            let length = (dx * dx + dy * dy).sqrt();
            let strength = ((length - rest) / length) * pull * strength;
            let push_x = dx * strength;
            let push_y = dy * strength;
            vx[t] -= push_x * bias;
            vy[t] -= push_y * bias;
            vx[s] += push_x * (1.0 - bias);
            vy[s] += push_y * (1.0 - bias);
        }
    }

    fn apply_collide(&mut self) {
        let WikiForceLayout { px, py, vx, vy, dice, .. } = self;
        let n = px.len();
        if n <= 1 {
            return;
        }
        let reach = COLLIDE_RADIUS * 2.0;
        let reach2 = reach * reach;
        let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        let places: Vec<(i64, i64)> = (0..n).map(|i| (((px[i] + vx[i]) / reach).floor() as i64, ((py[i] + vy[i]) / reach).floor() as i64)).collect();
        for (i, place) in places.iter().enumerate() {
            grid.entry(*place).or_default().push(i);
        }
        for (i, &(cell_x, cell_y)) in places.iter().enumerate() {
            let next_x = px[i] + vx[i];
            let next_y = py[i] + vy[i];
            for grid_x in cell_x.saturating_sub(1)..=cell_x.saturating_add(1) {
                for grid_y in cell_y.saturating_sub(1)..=cell_y.saturating_add(1) {
                    let Some(bucket) = grid.get(&(grid_x, grid_y)) else { continue };
                    for &j in bucket.iter().filter(|j| **j > i) {
                        let mut dx = next_x - px[j] - vx[j];
                        let mut dy = next_y - py[j] - vy[j];
                        let mut d2 = dx * dx + dy * dy;
                        if d2 >= reach2 {
                            continue;
                        }
                        if dx == 0.0 {
                            dx = dice.jiggle();
                            d2 += dx * dx;
                        }
                        if dy == 0.0 {
                            dy = dice.jiggle();
                            d2 += dy * dy;
                        }
                        let distance = d2.sqrt();
                        let push = ((reach - distance) / distance) * COLLIDE_STRENGTH * 0.5;
                        vx[i] += dx * push;
                        vy[i] += dy * push;
                        vx[j] -= dx * push;
                        vy[j] -= dy * push;
                    }
                }
            }
        }
    }

    fn apply_charge(&mut self) {
        let n = self.px.len();
        if n <= 1 {
            return;
        }
        let charge = -self.forces.repel_strength.max(1.0);

        let bounds = |values: &[f64]| values.iter().fold((values[0], values[0]), |(low, high), value| (value.min(low), value.max(high)));
        let (low_x, high_x) = bounds(&self.px);
        let (low_y, high_y) = bounds(&self.py);
        let root = Frame { x: low_x, y: low_y, side: (high_x - low_x).max(high_y - low_y).max(1.0) };

        let mut cells = vec![Cell::new()];
        let mut next_point = vec![None; n];
        for i in 0..n {
            self.insert(i, &mut cells, &mut next_point, root);
        }

        let mut stack = Vec::new();
        for i in 0..n {
            stack.push((0, root));
            while let Some((index, frame)) = stack.pop() {
                let cell: &Cell = &cells[index];
                if cell.mass == 0.0 {
                    continue;
                }
                if cell.is_leaf {
                    let mut point = cell.head;
                    while let Some(p) = point {
                        if p != i {
                            self.apply_point_charge(i, self.px[p], self.py[p], charge);
                        }
                        point = next_point[p];
                    }
                    continue;
                }
                let centroid_x = cell.center_sum_x / cell.mass;
                let centroid_y = cell.center_sum_y / cell.mass;
                let dx = centroid_x - self.px[i];
                let dy = centroid_y - self.py[i];
                let d2 = dx * dx + dy * dy;
                if frame.side * frame.side < THETA2 * d2 {
                    self.apply_point_charge(i, centroid_x, centroid_y, charge * cell.mass);
                } else {
                    stack.extend(cell.children.iter().enumerate().filter_map(|(quadrant, child)| Some(((*child)?, frame.child(quadrant)))));
                }
            }
        }
    }

    fn insert(&self, i: usize, cells: &mut Vec<Cell>, next_point: &mut [Option<usize>], root: Frame) {
        let (x, y) = (self.px[i], self.py[i]);
        let mut frame = root;
        let mut index = 0;
        cells[0].add(x, y);
        loop {
            if !cells[index].is_leaf {
                let quadrant = frame.quadrant(x, y);
                let child = match cells[index].children[quadrant] {
                    Some(child) => child,
                    None => {
                        cells.push(Cell::new());
                        let child = cells.len() - 1;
                        cells[index].children[quadrant] = Some(child);
                        child
                    }
                };
                frame = frame.child(quadrant);
                index = child;
                cells[index].add(x, y);
                continue;
            }
            let Some(j) = cells[index].head else {
                cells[index].head = Some(i);
                return;
            };
            if (self.px[j] == x && self.py[j] == y) || frame.side < 1e-9 {
                next_point[i] = Some(j);
                cells[index].head = Some(i);
                return;
            }
            let mut count = 0.0;
            let mut point = Some(j);
            while let Some(p) = point {
                count += 1.0;
                point = next_point[p];
            }
            cells.push(Cell { head: Some(j), mass: count, center_sum_x: self.px[j] * count, center_sum_y: self.py[j] * count, ..Cell::new() });
            let child = cells.len() - 1;
            let quadrant = frame.quadrant(self.px[j], self.py[j]);
            let cell = &mut cells[index];
            cell.head = None;
            cell.is_leaf = false;
            cell.children[quadrant] = Some(child);
        }
    }

    fn apply_point_charge(&mut self, i: usize, point_x: f64, point_y: f64, value: f64) {
        let mut dx = point_x - self.px[i];
        let mut dy = point_y - self.py[i];
        let mut d2 = dx * dx + dy * dy;
        if dx == 0.0 {
            dx = self.dice.jiggle();
            d2 += dx * dx;
        }
        if dy == 0.0 {
            dy = self.dice.jiggle();
            d2 += dy * dy;
        }
        if d2 < CHARGE_DISTANCE_MIN2 {
            d2 = (CHARGE_DISTANCE_MIN2 * d2).sqrt();
        }
        let scale = (value * self.current_alpha) / d2;
        self.vx[i] += dx * scale;
        self.vy[i] += dy * scale;
    }
}
