use std::collections::HashMap;
use std::fmt::Write;

use qrcodegen::{Mask, QrCode, QrCodeEcc, QrSegment, Version};

const MARGIN: i32 = 1;
const HEADER_BITS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Numeric,
    Alphanumeric,
    Byte,
}

#[derive(Clone)]
struct Part {
    mode: Mode,
    data: String,
}

struct Spot {
    part: Part,
    last_count: usize,
}

impl Mode {
    fn of(c: char) -> Self {
        match c {
            '0'..='9' => Mode::Numeric,
            'A'..='Z' | ' ' | '$' | '%' | '*' | '+' | '-' | '.' | '/' | ':' => Mode::Alphanumeric,
            _ => Mode::Byte,
        }
    }

    fn bits(self, count: usize) -> usize {
        match self {
            Mode::Numeric => 10 * (count / 3) + if count.is_multiple_of(3) { 0 } else { count % 3 * 3 + 1 },
            Mode::Alphanumeric => 11 * (count / 2) + 6 * (count % 2),
            Mode::Byte => 8 * count,
        }
    }

    fn count_bits(self, version: u8) -> usize {
        let size = match version {
            ..=9 => 0,
            10..=26 => 1,
            _ => 2,
        };
        match self {
            Mode::Numeric => [10, 12, 14][size],
            Mode::Alphanumeric => [9, 11, 13][size],
            Mode::Byte => [8, 16, 16][size],
        }
    }

    fn choices(self) -> &'static [Mode] {
        match self {
            Mode::Numeric => &[Mode::Numeric, Mode::Alphanumeric, Mode::Byte],
            Mode::Alphanumeric => &[Mode::Alphanumeric, Mode::Byte],
            Mode::Byte => &[Mode::Byte],
        }
    }
}

fn raw_split(text: &str) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for c in text.chars() {
        let mode = Mode::of(c);
        match parts.last_mut() {
            Some(last) if last.mode == mode => last.data.push(c),
            _ => parts.push(Part { mode, data: c.to_string() }),
        }
    }
    parts
}

fn segments(parts: &[Part]) -> Vec<QrSegment> {
    parts
        .iter()
        .map(|part| match part.mode {
            Mode::Numeric => QrSegment::make_numeric(&part.data),
            Mode::Alphanumeric => QrSegment::make_alphanumeric(&part.data),
            Mode::Byte => QrSegment::make_bytes(part.data.as_bytes()),
        })
        .collect()
}

fn encode(parts: &[Part], mask: u8) -> Option<QrCode> {
    QrCode::encode_segments_advanced(&segments(parts), QrCodeEcc::Medium, Version::MIN, Version::MAX, Some(Mask::new(mask)), false).ok()
}

fn cheapest_path(edges: &[Vec<(usize, usize)>], start: usize, end: usize) -> Vec<usize> {
    let mut costs = HashMap::from([(start, 0)]);
    let mut before = HashMap::new();
    let mut open = vec![(0, start)];
    while !open.is_empty() {
        let (cost, at) = open.remove(0);
        for (next, weight) in &edges[at] {
            let total = cost + weight;
            if costs.get(next).is_none_or(|known| *known > total) {
                costs.insert(*next, total);
                before.insert(*next, at);
                open.push((total, *next));
                open.sort_by_key(|(cost, _)| *cost);
            }
        }
    }
    let mut path = Vec::new();
    let mut at = end;
    while let Some(previous) = before.get(&at) {
        path.push(*previous);
        at = *previous;
    }
    path.reverse();
    path
}

fn optimized(raw: &[Part], version: u8) -> Vec<Part> {
    let mut spots = Vec::<Spot>::new();
    let mut edges = vec![Vec::new()];
    let mut previous = vec![0usize];
    for part in raw {
        let mut current = Vec::new();
        for mode in part.mode.choices() {
            let at = edges.len();
            let count = part.data.len();
            edges.push(Vec::new());
            for from in &previous {
                let switch = mode.bits(count) + HEADER_BITS + mode.count_bits(version);
                let cost = match from.checked_sub(1).map(|index| &mut spots[index]) {
                    Some(spot) if spot.part.mode == *mode => {
                        let cost = mode.bits(spot.last_count + count) - mode.bits(spot.last_count);
                        spot.last_count += count;
                        cost
                    }
                    Some(spot) => {
                        spot.last_count = count;
                        switch
                    }
                    None => switch,
                };
                edges[*from].push((at, cost));
            }
            spots.push(Spot { part: Part { mode: *mode, data: part.data.clone() }, last_count: 0 });
            current.push(at);
        }
        previous = current;
    }
    let end = edges.len();
    edges.push(Vec::new());
    for from in previous {
        edges[from].push((end, 0));
    }
    let mut merged: Vec<Part> = Vec::new();
    for at in cheapest_path(&edges, 0, end).into_iter().skip(1) {
        let part = &spots[at - 1].part;
        match merged.last_mut() {
            Some(last) if last.mode == part.mode => last.data.push_str(&part.data),
            _ => merged.push(part.clone()),
        }
    }
    merged
}

fn run_penalty(line: impl Iterator<Item = bool>) -> i32 {
    let mut points = 0;
    let mut last = None;
    let mut count = 0;
    let mut close = |count: i32| {
        if count >= 5 {
            points += 3 + count - 5
        }
    };
    for dark in line {
        if last == Some(dark) {
            count += 1;
        } else {
            close(count);
            last = Some(dark);
            count = 1;
        }
    }
    close(count);
    points
}

fn finder_penalty(line: impl Iterator<Item = bool>) -> i32 {
    let mut bits = 0;
    let mut points = 0;
    for (at, dark) in line.enumerate() {
        bits = (bits << 1) & 0x7ff | i32::from(dark);
        if at >= 10 && (bits == 0x5d0 || bits == 0x05d) {
            points += 40;
        }
    }
    points
}

fn penalty(code: &QrCode) -> i32 {
    let size = code.size();
    let row = |y: i32| (0..size).map(move |x| code.get_module(x, y));
    let column = |x: i32| (0..size).map(move |y| code.get_module(x, y));
    let lines: i32 = (0..size).map(|at| run_penalty(row(at)) + run_penalty(column(at)) + finder_penalty(row(at)) + finder_penalty(column(at))).sum();
    let block = |x: i32, y: i32| [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].into_iter().filter(|(x, y)| code.get_module(*x, *y)).count();
    let blocks = (0..size - 1).flat_map(|y| (0..size - 1).map(move |x| (x, y))).filter(|(x, y)| matches!(block(*x, *y), 0 | 4)).count() as i32;
    let dark = (0..size).flat_map(row).filter(|dark| *dark).count() as f64;
    let share = (dark * 100.0 / f64::from(size * size) / 5.0).ceil() as i32;
    lines + blocks * 3 + (share - 10).abs() * 10
}

pub fn qr_code(text: &str) -> Option<QrCode> {
    if text.is_empty() {
        return None;
    }
    let raw = raw_split(text);
    let estimated = encode(&raw, 0).map_or(Version::MAX, |code| code.version());
    let parts = optimized(&raw, estimated.value());
    (0..8).map(|mask| encode(&parts, mask)).collect::<Option<Vec<_>>>()?.into_iter().min_by_key(penalty)
}

pub fn qr_svg(text: &str) -> Option<String> {
    let code = qr_code(text)?;
    let size = code.size();
    let mut path = String::new();
    for y in 0..size {
        let mut gap = 0;
        let mut length = 0;
        let mut fresh = true;
        for x in 0..size {
            if !code.get_module(x, y) {
                gap += 1;
                continue;
            }
            if length == 0 {
                if fresh {
                    let _ = write!(path, "M{} {}.5", x + MARGIN, y + MARGIN);
                } else {
                    let _ = write!(path, "m{gap} 0");
                }
                gap = 0;
                fresh = false;
            }
            length += 1;
            if x + 1 == size || !code.get_module(x + 1, y) {
                let _ = write!(path, "h{length}");
                length = 0;
            }
        }
    }
    let side = size + MARGIN * 2;
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" shape-rendering=\"crispEdges\"><path fill=\"#ffffff\" d=\"M0 0h{side}v{side}H0z\"/><path stroke=\"#000000\" d=\"{path}\"/></svg>\n"
    ))
}
