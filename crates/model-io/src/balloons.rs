//! The numbers of a parts list in circles around a view, each with a line to its part.

use crate::font;
use crate::page::{Arrow, Text};
use crate::parts_table::Table;
use drawing_module::{Area, Finite, PartsTable, Sheet};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use uuid::Uuid;
use view_lines::{Curve2, LineKind, ViewLine};

/// Millimeters of paper. A circle and the text in it.
const RADIUS: f64 = 4.5;
const HEIGHT: f64 = 3.5;
/// From the lines of the view to the middles of the circles, and between two of them.
const AWAY: f64 = 14.0;
const APART: f64 = 11.0;
/// How long the head of an arrow is, and half of its width.
const HEAD: [f64; 2] = [3.0, 0.75];
/// The most places along one side of a view, more than the longest paper has room for. A view can
/// be larger than any paper, and one with fewer places than that has them [`APART`].
const MOST: f64 = 500.0;
/// Rows of circles tried around a view.
const ROWS: u32 = 4;
/// A line shorter than this is hard to point at.
const SHORT: f64 = 1.0;

/// A number in its circle. Places are millimeters of paper from the middle of the view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Balloon {
    pub number: u32,
    /// The middle of the circle.
    pub at: [f64; 2],
    /// Where its line ends on the part.
    pub tip: [f64; 2],
}

/// How the lines of a view lie on paper.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Laid {
    /// What of the model lies in the middle of the view.
    pub middle: [f64; 2],
    /// Millimeters of paper for one of the model.
    pub factor: f64,
    /// What the view takes.
    pub size: [f64; 2],
}

/// The view a parts list is of, as it lies on the sheet.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    pub lines: &'a [ViewLine],
    /// The number of the part each solid in them is of.
    pub numbers: &'a [Option<u32>],
    pub laid: Laid,
    /// Where the middle of the view lies.
    pub at: [f64; 2],
}

/// The balloons of the `lists` of `sheet`, each with its table and its view, `None` for one whose
/// view has no lines yet.
///
/// They keep clear of the tables, of the views, which take `areas`, and of what `marks` take, as
/// [`crate::sheet::marks`] gives them.
#[must_use]
pub fn on_sheet(
    sheet: &Sheet,
    lists: &[(&PartsTable, &Table, Option<Shown<'_>>)],
    areas: &[(Uuid, Area)],
    marks: &[Area],
) -> Vec<Vec<Balloon>> {
    let (border, block) = (sheet.border(), sheet.title_block());
    let views = areas.iter().map(|(_, area)| *area);
    let tables = lists.iter().flat_map(|(_, table, _)| table.areas.clone());
    let mut taken: Vec<Area> = views.chain(tables).chain(marks.iter().copied()).collect();
    taken.push(block);
    let mut all = Vec::new();
    for (list, _, shown) in lists {
        let Some(shown) = shown.filter(|_| list.balloons) else {
            all.push(Vec::new());
            continue;
        };
        let number_of = |solid: u32| {
            let solid = usize::try_from(solid).ok()?;
            shown.numbers.get(solid).copied().flatten()
        };
        let is_free = |circle: &Area| {
            let on = |place: [f64; 2]| [0, 1].map(|axis| place[axis] + shown.at[axis]);
            let circle = Area {
                low: on(circle.low),
                high: on(circle.high),
            };
            border.holds(&circle) && !taken.iter().any(|area| area.overlaps(&circle))
        };
        let found = balloons(shown.lines, shown.laid, number_of, &list.placed, is_free);
        taken.extend(found.iter().map(|balloon| balloon.area(shown.at)));
        all.push(found);
    }
    all
}

/// The balloons of the parts in `lines`, a view `laid` on its sheet, in the order of their numbers.
///
/// `number_of` gives the number of the part a solid is of. A part that shows no line has none. They
/// stand in a row around the view, in several where one has no room for all, each near its part and
/// where `is_free` for the area it takes, and no two of their lines cross. One in `placed` stands
/// where someone put it.
#[must_use]
pub fn balloons(
    lines: &[ViewLine],
    laid: Laid,
    number_of: impl Fn(u32) -> Option<u32>,
    placed: &BTreeMap<u32, [Finite; 2]>,
    is_free: impl Fn(&Area) -> bool,
) -> Vec<Balloon> {
    let tips = tips(lines, laid, number_of);
    let own = |number: u32| placed.get(&number).map(|at| at.map(Finite::get));
    let mut fixed = Vec::new();
    let mut free = Vec::new();
    for (number, tip) in tips {
        match own(number) {
            Some(at) => fixed.push(Balloon { number, at, tip }),
            None => free.push((number, tip)),
        }
    }
    let circle = |at: [f64; 2]| Area::around(at, [2.0 * RADIUS; 2]);
    let clear = |at: &[f64; 2]| {
        let near = |other: &Balloon| distance(other.at, *at) < APART;
        !fixed.iter().any(near)
    };
    let row = |row: u32| {
        let mut row = around(laid.size, f64::from(row).mul_add(APART, AWAY));
        row.retain(|at| clear(at) && is_free(&circle(*at)));
        row
    };
    // One row farther out, else an arrow of an outer row could run through a circle of an inner one.
    let whole = (0..ROWS).map(row).find(|row| row.len() >= free.len());
    let mut spots = whole.unwrap_or_else(|| (0..ROWS).flat_map(row).collect());
    if spots.len() < free.len() {
        // Without room for all, a circle lies on something rather than a part going without one.
        spots = (0..)
            .flat_map(|row| around(laid.size, f64::from(row).mul_add(APART, AWAY)))
            .filter(clear)
            .take(free.len())
            .collect();
    }
    let mut found = assigned(&free, spots);
    found.append(&mut fixed);
    found.sort_by_key(|balloon| balloon.number);
    found
}

/// Where the line to each part ends: on a line of it near the outside of the view.
fn tips(
    lines: &[ViewLine],
    laid: Laid,
    number_of: impl Fn(u32) -> Option<u32>,
) -> BTreeMap<u32, [f64; 2]> {
    let half = laid.size.map(|side| side / 2.0);
    // How deep within the view a place lies, so the least is the one nearest to the outside.
    let depth = |at: [f64; 2]| (half[0] - at[0].abs()).min(half[1] - at[1].abs());
    let mut known: BTreeMap<u32, Option<u32>> = BTreeMap::new();
    let mut best: BTreeMap<u32, (bool, f64, [f64; 2])> = BTreeMap::new();
    let shows =
        |line: &&ViewLine| !line.hidden && matches!(line.kind, LineKind::Edge | LineKind::Outline);
    for line in lines.iter().filter(shows) {
        let solid = line.from.solid;
        let Some(number) = *known.entry(solid).or_insert_with(|| number_of(solid)) else {
            continue;
        };
        let on_paper =
            |at: [f64; 2]| [0, 1].map(|axis| (at[axis] - laid.middle[axis]) * laid.factor);
        // Finer than any drawing needs where someone sent a scale beyond them.
        let deflection = (1.0 / laid.factor).clamp(1e-4, 1e6);
        let points: Vec<_> = (line.curve.points(deflection).into_iter())
            .map(on_paper)
            .collect();
        let Some((at, length)) = half_way(&points) else {
            continue;
        };
        let new = (length < SHORT, depth(at), at);
        let is_better =
            |old: &(bool, f64, [f64; 2])| (new.0.cmp(&old.0)).then(new.1.total_cmp(&old.1)).is_lt();
        if best.get(&number).is_none_or(is_better) {
            best.insert(number, new);
        }
    }
    best.into_iter()
        .map(|(number, (.., at))| (number, at))
        .collect()
}

/// The place `along` of the way between the two `ends`.
fn between(ends: &[[f64; 2]], along: f64) -> [f64; 2] {
    let [from, to] = [ends[0], ends[1]];
    [0, 1].map(|axis| (to[axis] - from[axis]).mul_add(along, from[axis]))
}

/// The place half way along `points`, with their length.
fn half_way(points: &[[f64; 2]]) -> Option<([f64; 2], f64)> {
    let length: f64 = points
        .windows(2)
        .map(|ends| distance(ends[0], ends[1]))
        .sum();
    let mut left = length / 2.0;
    for ends in points.windows(2) {
        let long = distance(ends[0], ends[1]);
        if left <= long && long > 0.0 {
            let along = left / long;
            return Some((between(ends, along), length));
        }
        left -= long;
    }
    None
}

/// Places around a view of `size`, `away` from it and at least [`APART`] from each other.
fn around(size: [f64; 2], away: f64) -> Vec<[f64; 2]> {
    let [x, y] = size.map(|side| side / 2.0 + away);
    let corners = [[-x, y], [x, y], [x, -y], [-x, -y], [-x, y]];
    let row = |ends: &[[f64; 2]]| {
        let ends = [ends[0], ends[1]];
        let count = (distance(ends[0], ends[1]) / APART)
            .floor()
            .clamp(1.0, MOST);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it lies within a few hundred"
        )]
        let steps = 0..count as u32;
        steps
            .map(move |step| between(&ends, f64::from(step) / count))
            .collect::<Vec<_>>()
    };
    corners.windows(2).flat_map(row).collect()
}

/// A place of `places` for each part, near its tip and so that no two of the lines cross.
fn assigned(parts: &[(u32, [f64; 2])], mut places: Vec<[f64; 2]>) -> Vec<Balloon> {
    let mut found: Vec<Balloon> = Vec::new();
    for &(number, tip) in parts {
        let near = (places.iter().enumerate())
            .min_by(|(_, a), (_, b)| distance(**a, tip).total_cmp(&distance(**b, tip)));
        let Some((index, _)) = near else {
            break;
        };
        let at = places.swap_remove(index);
        found.push(Balloon { number, at, tip });
    }
    // Two lines that cross get shorter together once their circles trade places, so this ends.
    let mut trades = true;
    while trades {
        trades = false;
        for a in 0..found.len() {
            for b in a + 1..found.len() {
                let [one, other] = [found[a], found[b]];
                let now = distance(one.at, one.tip) + distance(other.at, other.tip);
                let then = distance(other.at, one.tip) + distance(one.at, other.tip);
                if then + 1e-6 < now {
                    (found[a].at, found[b].at) = (other.at, one.at);
                    trades = true;
                }
            }
        }
    }
    found
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

impl Balloon {
    /// Its circle, its line and its number, moved by `by`.
    #[must_use]
    pub fn drawn(&self, by: [f64; 2]) -> (Vec<Curve2>, Option<Arrow>, Text) {
        let [at, tip] = [self.at, self.tip].map(|at| [at[0] + by[0], at[1] + by[1]]);
        let mut lines = vec![Curve2::Arc {
            center: at,
            radius: RADIUS,
            start: 0.0,
            sweep: TAU,
        }];
        let far = distance(at, tip);
        let [length, half] = HEAD;
        let arrow = (far > RADIUS + length).then(|| {
            let way = [0, 1].map(|axis| (tip[axis] - at[axis]) / far);
            let on = |along: f64, across: f64| {
                [
                    way[1].mul_add(-across, way[0].mul_add(along, at[0])),
                    way[0].mul_add(across, way[1].mul_add(along, at[1])),
                ]
            };
            lines.push(Curve2::Line([on(RADIUS, 0.0), on(far - length, 0.0)]));
            [tip, on(far - length, half), on(far - length, -half)]
        });
        let words = self.number.to_string();
        // Three digits still fit into the circle.
        let height = HEIGHT.min(1.6 * RADIUS / font::width(&words, 1.0));
        let start = [
            at[0] - font::width(&words, height) / 2.0,
            at[1] - height / 2.0,
        ];
        (lines, arrow, Text::new(start, height, &words))
    }

    /// Millimeters from `place` to its circle, 0 within, both from the middle of the view.
    #[must_use]
    pub fn distance(&self, place: [f64; 2]) -> f64 {
        (distance(self.at, place) - RADIUS).max(0.0)
    }

    /// The area its circle takes, moved by `by`.
    #[must_use]
    pub fn area(&self, by: [f64; 2]) -> Area {
        Area::around([self.at[0] + by[0], self.at[1] + by[1]], [2.0 * RADIUS; 2])
    }
}
