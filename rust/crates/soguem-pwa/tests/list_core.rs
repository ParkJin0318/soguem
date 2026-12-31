use std::ops::Range;

use soguem_pwa::list_core::{Drawn, ListCore, Order, Place, Wait};

struct Phone {
    list: ListCore,
    rows: Vec<f64>,
    header: f64,
    footer: f64,
    viewport: f64,
    top: f64,
    held: f64,
    gliding_to: Option<f64>,
    drawn: Drawn,
    laid: Option<f64>,
    waits: Vec<(Wait, u32)>,
    ranges: Vec<Range<usize>>,
    moves: Vec<f64>,
    jump_button: bool,
}

impl Phone {
    fn with(rows: Vec<f64>, header: f64, footer: f64, viewport: f64, keeps_momentum: bool) -> Self {
        let mut phone = Phone {
            list: ListCore::new(keeps_momentum),
            rows,
            header,
            footer,
            viewport,
            top: 0.0,
            held: 0.0,
            gliding_to: None,
            drawn: Drawn::default(),
            laid: None,
            waits: Vec::new(),
            ranges: Vec::new(),
            moves: Vec::new(),
            jump_button: false,
        };
        phone.render(true);
        phone
    }

    fn open(rows: Vec<f64>) -> Self {
        Phone::with(rows, 0.0, 0.0, 500.0, false)
    }

    fn settled(rows: Vec<f64>, keeps_momentum: bool) -> Self {
        let mut phone = Phone::with(rows, 0.0, 0.0, 500.0, keeps_momentum);
        phone.rest();
        phone.moves.clear();
        phone
    }

    fn content(&self) -> f64 {
        self.rows[self.drawn.rows.clone()].iter().sum()
    }

    fn height(&self) -> f64 {
        let content = self.header + self.drawn.shift + self.drawn.before + self.content() + self.drawn.after + self.footer;
        content.round().max(self.viewport)
    }

    fn end(&self) -> f64 {
        self.height() - self.viewport
    }

    fn place(&self) -> Place {
        Place { top: self.top, viewport: self.viewport, height: self.height() }
    }

    fn render(&mut self, by_owner: bool) {
        self.list.set_count(self.rows.len(), by_owner);
        self.drawn = self.list.drawn();
        if self.ranges.last() != Some(&self.drawn.rows) {
            self.ranges.push(self.drawn.rows.clone());
            assert!(self.ranges.len() < 100, "never settles: {:?} and {:?}", self.ranges[98], self.ranges[99]);
        }
        self.clamp();
        self.measure();
    }

    fn clamp(&mut self) {
        if self.held - self.end() > 1.0 {
            self.held = self.end();
        }
        self.top = self.held.min(self.end());
    }

    fn measure(&mut self) {
        self.list.resized(self.header, self.footer, self.viewport);
        let content = Some(self.content());
        if self.laid.replace(self.content()) != content || self.list.is_opening() {
            let sizes: Vec<(usize, f64)> = self.drawn.rows.clone().map(|index| (index, self.rows[index])).collect();
            self.list.measured(self.place(), &sizes);
        }
        self.settle();
    }

    fn settle(&mut self) {
        while let Some(order) = self.list.next_order() {
            match order {
                Order::ScrollTo { top, smooth } => match self.list.aim(self.place(), top, smooth) {
                    Some(goal) if smooth => self.gliding_to = Some(goal),
                    Some(goal) => self.jump(goal),
                    None => {}
                },
                Order::ScrollBy(amount) => self.jump(self.top + amount),
                Order::Wait(wait, ms) => {
                    self.waits.retain(|(waiting, _)| *waiting != wait);
                    self.waits.push((wait, ms));
                }
                Order::AtBottom(at_bottom) => self.jump_button = !at_bottom,
            }
        }
        if self.list.drawn() != self.drawn {
            self.render(false);
        }
    }

    fn jump(&mut self, top: f64) {
        self.gliding_to = None;
        self.top = top.clamp(0.0, self.end());
        self.held = self.top;
        self.moves.push(self.top);
        self.list.scrolled(self.place());
    }

    fn drag_to(&mut self, top: f64) {
        self.gliding_to = None;
        self.top = top.clamp(0.0, self.end());
        self.held = self.top;
        self.list.scrolled(self.place());
        self.settle();
    }

    fn land(&mut self) {
        while let Some(goal) = self.gliding_to.take() {
            self.moves.push(goal);
            self.drag_to(goal);
        }
    }

    fn pass(&mut self, wait: Wait) {
        let before = self.waits.len();
        self.waits.retain(|(waiting, _)| *waiting != wait);
        assert!(self.waits.len() < before, "{wait:?} is not waited for");
        self.list.due(wait);
        self.settle();
    }

    fn rest(&mut self) {
        while let Some((wait, _)) = self.waits.iter().copied().min_by_key(|(_, ms)| *ms) {
            self.pass(wait);
        }
    }

    fn resize_row(&mut self, index: usize, size: f64) {
        self.rows[index] = size;
        self.clamp();
        self.measure();
    }

    fn push(&mut self, size: f64) {
        self.rows.push(size);
        self.render(true);
    }
}

fn tail(count: usize, guess: f64, tail: &[f64]) -> Vec<f64> {
    [vec![guess; count - tail.len()], tail.to_vec()].concat()
}

const SIGNALS: [f64; 16] = [32.0, 44.0, 522.0, 36.0, 32.0, 32.0, 44.0, 51.0, 63.0, 48.0, 147.0, 48.0, 50.0, 33.0, 51.0, 33.0];
const IMAGES: [f64; 15] = [522.0, 36.0, 32.0, 32.0, 44.0, 51.0, 63.0, 48.0, 147.0, 163.0, 36.0, 31.0, 40.0, 40.0, 40.0];

#[test]
fn 신호_화면은_원본이_그린_차례대로_열린다() {
    let phone = Phone::with(tail(50, 153.0, &SIGNALS), 16.0, 250.0, 789.0, true);
    assert_eq!(phone.ranges, [0..0, 0..1, 42..50, 37..49, 34..46, 36..50]);
    assert_eq!((phone.drawn.before, phone.top, phone.end()), (5_278.0, 5_945.0, 5_945.0));
    assert!(!phone.drawn.hidden);
}

#[test]
fn 그림_화면은_원본이_그린_차례대로_열린다() {
    let phone = Phone::with(tail(51, 153.0, &IMAGES), 16.0, 250.0, 789.0, true);
    assert_eq!(phone.ranges, [0..0, 0..1, 43..51, 39..51, 36..48, 37..51, 36..51]);
    assert_eq!((phone.drawn.before, phone.top, phone.end()), (5_508.0, 6_310.0, 6_310.0));
}

#[test]
fn 마지막_줄이_화면보다_길면_그_줄의_처음에서_연다() {
    let mut phone = Phone::open(tail(40, 100.0, &[900.0]));
    phone.rest();
    assert_eq!(phone.top, 3_900.0);
    assert!(phone.jump_button);
}

#[test]
fn 줄이_적으면_모두_그리고_움직이지_않는다() {
    let mut phone = Phone::open(vec![40.0, 60.4, 30.0]);
    phone.rest();
    assert_eq!((phone.drawn.rows.clone(), phone.drawn.before, phone.drawn.after), (0..3, 0.0, 0.0));
    assert_eq!(phone.top, 0.0);
    assert!(!phone.jump_button && !phone.drawn.hidden);
}

#[test]
fn 줄이_없으면_아무것도_그리지_않고_첫_줄은_숨기지_않고_그린다() {
    let mut phone = Phone::open(Vec::new());
    phone.rest();
    assert_eq!(phone.drawn, Drawn::default());
    phone.push(80.0);
    assert_eq!(phone.drawn.rows, 0..1);
    assert!(!phone.drawn.hidden);
    phone.rest();
    assert_eq!((phone.top, phone.jump_button), (0.0, false));
}

#[test]
fn 여는_사이_늦게_커진_줄은_잠깐_동안만_따라간다() {
    let mut phone = Phone::open(vec![100.0; 40]);
    assert_eq!(phone.top, 3_500.0);
    phone.resize_row(38, 160.0);
    assert_eq!(phone.top, 3_560.0);
    phone.rest();
    phone.resize_row(38, 200.0);
    assert_eq!(phone.top, 3_560.0);
}

#[test]
fn 위로_육백_아래로_삼백까지_미리_그린다() {
    let mut phone = Phone::settled(vec![100.0; 100], false);
    phone.drag_to(4_000.0);
    assert_eq!(phone.drawn.rows, 34..48);
    phone.drag_to(4_050.0);
    assert_eq!(phone.drawn.rows, 34..49);
    phone.drag_to(0.0);
    assert_eq!((phone.drawn.rows.clone(), phone.drawn.before), (0..8, 0.0));
}

#[test]
fn 위로_올리는_동안_위쪽_줄의_높이가_달라지면_자리를_지킨다() {
    let mut phone = Phone::settled(tail(100, 100.0, &[100.0; 20]), false);
    phone.rows[..80].fill(130.0);
    phone.drag_to(8_300.0);
    let added = phone.drawn.rows.clone().filter(|index| *index < 80).count() as f64;
    assert!(added > 0.0);
    assert_eq!(phone.top, 8_300.0 + added * 30.0);
}

#[test]
fn 아래로_내리는_동안과_건너뛴_뒤에는_자리를_고치지_않는다() {
    let mut phone = Phone::settled(vec![100.0; 200], false);
    phone.rows[1..120].fill(150.0);
    phone.drag_to(0.0);
    phone.rest();
    phone.moves.clear();
    phone.drag_to(1_500.0);
    phone.drag_to(2_600.0);
    phone.rest();
    assert_eq!(phone.moves, [0.0; 0]);
    assert_eq!(phone.top, 2_600.0);
}

#[test]
fn 멈춘_뒤에_위쪽_줄이_커져도_자리를_고치지_않는다() {
    let mut phone = Phone::settled(vec![100.0; 100], false);
    phone.drag_to(4_000.0);
    phone.rest();
    phone.resize_row(36, 180.0);
    assert_eq!((phone.top, phone.moves.len()), (4_000.0, 0));
}

#[test]
fn 애플_기기에서는_관성이_끝날_때까지_여백으로_미룬다() {
    let mut phone = Phone::settled(vec![100.0; 100], true);
    phone.drag_to(4_000.0);
    phone.rest();
    phone.rows[..34].fill(130.0);
    phone.drag_to(3_900.0);
    let grown = -phone.drawn.shift;
    assert!(grown > 0.0 && grown % 30.0 == 0.0);
    assert_eq!((phone.top, phone.moves.len()), (3_900.0, 0));
    phone.pass(Wait::Scrolling);
    assert_eq!((phone.top, phone.drawn.shift), (3_900.0 + grown, 0.0));
}

#[test]
fn 맨_아래에서_줄이_늘면_부드럽게_따라간다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    phone.push(80.0);
    assert_eq!((phone.top, phone.gliding_to), (3_500.0, Some(3_580.0)));
    phone.land();
    phone.rest();
    assert_eq!((phone.top, phone.jump_button), (3_580.0, false));
}

#[test]
fn 따라가는_사이_더_자라면_한_번_더_따라간다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    phone.push(80.0);
    phone.resize_row(40, 140.0);
    phone.land();
    assert_eq!(phone.moves, [3_580.0, 3_640.0]);
}

#[test]
fn 위에서_읽는_동안에는_줄이_늘어도_따라가지_않는다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    phone.drag_to(3_000.0);
    phone.rest();
    assert!(phone.jump_button);
    phone.push(80.0);
    phone.rest();
    assert_eq!((phone.top, phone.gliding_to), (3_000.0, None));
}

#[test]
fn 바닥에서_마흔여덟까지는_바닥으로_친다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    phone.drag_to(3_453.0);
    phone.rest();
    assert!(!phone.jump_button);
    phone.drag_to(3_452.0);
    phone.rest();
    assert!(phone.jump_button);
}

#[test]
fn 다시_그린_직후에_크게_자라면_바로_바닥으로_간다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    phone.rows[39] = 160.0;
    phone.render(true);
    assert_eq!((phone.top, phone.gliding_to), (3_560.0, None));
}

#[test]
fn 다시_그리지_않고_자라거나_조금_자라면_그대로_둔다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    phone.rows[39] = 130.0;
    phone.render(true);
    assert_eq!(phone.top, 3_500.0);
    phone.rest();
    phone.resize_row(39, 200.0);
    assert_eq!(phone.top, 3_500.0);
    phone.rest();
    assert!(phone.jump_button);
}

#[test]
fn 화면이_줄면_바닥을_지킨다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    phone.viewport = 200.0;
    phone.measure();
    assert_eq!(phone.top, 3_800.0);
}

#[test]
fn 바닥에_있을_때만_아래_칸의_높이를_따라간다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    assert!(phone.list.keeps_bottom());
    phone.footer = 30.0;
    phone.measure();
    phone.list.to_bottom(false);
    phone.settle();
    assert_eq!(phone.top, 3_530.0);
    phone.drag_to(1_000.0);
    phone.rest();
    assert!(!phone.list.keeps_bottom());
}

#[test]
fn 바닥_단추는_부드럽게_내려가고_이미_바닥이면_움직이지_않는다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    phone.drag_to(1_000.0);
    phone.rest();
    phone.list.to_bottom(true);
    phone.settle();
    assert_eq!((phone.top, phone.gliding_to), (1_000.0, Some(3_500.0)));
    phone.land();
    phone.rest();
    assert!(!phone.jump_button);
    phone.list.to_bottom(true);
    phone.settle();
    assert_eq!(phone.gliding_to, None);
}

#[test]
fn 줄이_줄면_남은_줄만_그린다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    phone.rows.truncate(3);
    phone.render(true);
    phone.rest();
    assert_eq!((phone.drawn.rows.clone(), phone.drawn.after), (0..3, 0.0));
    phone.rows.clear();
    phone.render(true);
    phone.rest();
    assert_eq!(phone.drawn.rows, 0..0);
}

#[test]
fn 높이를_새로_배웠을_때만_다시_그리라고_한다() {
    let mut phone = Phone::settled(vec![100.0; 40], false);
    let (place, last) = (phone.place(), phone.rows.len() - 1);
    assert!(!phone.list.measured(place, &[(last, 100.4)]));
    assert!(phone.list.measured(place, &[(last, 120.0)]));
    assert!(!phone.list.measured(place, &[(last, 120.0)]));
}

#[test]
fn 애플_기기에서_바닥의_줄이_빠져도_바닥에_남는다() {
    let mut phone = Phone::settled(tail(60, 100.0, &[100.0; 20]), true);
    phone.rows[..44].fill(103.0);
    phone.rows.truncate(50);
    phone.render(true);
    assert!(phone.drawn.shift < 0.0, "{:?}", phone.drawn);
    phone.rest();
    assert_eq!((phone.drawn.shift, phone.top, phone.jump_button), (0.0, phone.end(), false));
}

#[test]
fn 바닥이_반올림으로_한_픽셀_오가도_그리기를_멈춘다() {
    for viewport in 300..710 {
        let mut phone = Phone::with(vec![408.46875; 12], 16.0, 28.0, f64::from(viewport), false);
        phone.rest();
        phone.drag_to(f64::MAX);
        phone.rest();
        assert_eq!((phone.top, phone.drawn.rows.end, phone.jump_button), (phone.end(), 12, false), "{viewport}");
    }
}
