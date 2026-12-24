//! Compares the lines of a view with those the kernel's own routine draws.
#![allow(
    clippy::disallowed_methods,
    reason = "only native tests compare with the kernel"
)]

use occara::hidden_lines::{hidden_lines, KernelLineKind};
use occara::shape::Shape;
use std::collections::HashMap;
use view_lines::{view_lines, Direction, Solid};

pub type Line = Vec<[f64; 2]>;

/// Two lines closer than this, in millimeters, are the same.
const WITHIN: f64 = 0.05;

/// How many millimeters of one side's lines the other side doesn't draw. A hidden line counts as
/// drawn below a visible one, and the kernel's seams don't count, which nobody wants on a sheet.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Differences {
    pub visible_missing: f64,
    pub visible_extra: f64,
    pub hidden_missing: f64,
    pub hidden_extra: f64,
}

impl Differences {
    pub fn of(shape: &Shape, solids: &[Solid], from: Direction) -> Self {
        let frame = from.frame();
        let ours: Vec<(bool, Line)> = view_lines(solids, frame)
            .into_iter()
            .map(|line| (line.hidden, line.curve.points(0.002)))
            .collect();
        let (seams, kernel): (Vec<_>, Vec<_>) =
            hidden_lines(shape, frame.right(), frame.up(), 0.002)
                .unwrap()
                .into_iter()
                .partition(|line| line.kind == KernelLineKind::Sewn);
        let kernel: Vec<(bool, Line)> = kernel.into_iter().map(|l| (l.hidden, l.points)).collect();
        // What we draw may lie on a seam of the kernel.
        let all: Vec<(bool, Line)> = seams.into_iter().map(|l| (l.hidden, l.points)).collect();
        let all = [kernel.clone(), all].concat();
        let pick = |lines: &[(bool, Line)], hidden: bool| {
            let lines = lines.iter().filter(|l| l.0 == hidden);
            lines.map(|l| l.1.clone()).collect::<Vec<_>>()
        };
        let every = |lines: &[(bool, Line)]| lines.iter().map(|l| l.1.clone()).collect::<Vec<_>>();
        Self {
            visible_missing: missing(&pick(&kernel, false), &pick(&ours, false)),
            visible_extra: missing(&pick(&ours, false), &pick(&all, false)),
            hidden_missing: missing(&pick(&kernel, true), &every(&ours)),
            hidden_extra: missing(&pick(&ours, true), &every(&all)),
        }
    }

    pub fn largest(&self) -> f64 {
        self.visible_missing
            .max(self.visible_extra)
            .max(self.hidden_missing)
            .max(self.hidden_extra)
    }
}

/// The length of `lines` that has no line of `others` beside it going about the same way.
pub fn missing(lines: &[Line], others: &[Line]) -> f64 {
    let near = Near::new(others);
    let mut lost = 0.0;
    for pair in lines.iter().flat_map(|line| line.windows(2)) {
        let d = [pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]];
        let l = d[0].hypot(d[1]);
        if l == 0.0 {
            continue;
        }
        let along = [d[0] / l, d[1] / l];
        let count = (l / WITHIN).ceil();
        for i in 0..count as usize {
            let t = (i as f64 + 0.5) / count;
            if !near.has([pair[0][0] + d[0] * t, pair[0][1] + d[1] * t], along) {
                lost += l / count;
            }
        }
    }
    lost
}

/// Finds the segments near a point.
struct Near {
    cells: HashMap<[i64; 2], Vec<[[f64; 2]; 2]>>,
}

const CELL: f64 = 0.5;

impl Near {
    fn new(lines: &[Line]) -> Self {
        let mut cells: HashMap<[i64; 2], Vec<_>> = HashMap::new();
        for pair in lines.iter().flat_map(|line| line.windows(2)) {
            let [a, b] = [pair[0], pair[1]];
            let count = ((b[0] - a[0]).hypot(b[1] - a[1]) / CELL * 2.0)
                .ceil()
                .max(1.0);
            let mut last = None;
            for i in 0..=count as usize {
                let t = i as f64 / count;
                let at = [0, 1].map(|k| ((a[k] + (b[k] - a[k]) * t) / CELL).floor() as i64);
                if last.replace(at) != Some(at) {
                    cells.entry(at).or_default().push([a, b]);
                }
            }
        }
        Self { cells }
    }

    fn has(&self, p: [f64; 2], along: [f64; 2]) -> bool {
        let [x, y] = p.map(|v| (v / CELL).floor() as i64);
        (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| [x + dx, y + dy]))
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
            .any(|[a, b]| {
                let d = [b[0] - a[0], b[1] - a[1]];
                let l = d[0].hypot(d[1]);
                let from = [p[0] - a[0], p[1] - a[1]];
                let t = ((from[0] * d[0] + from[1] * d[1]) / (l * l).max(1e-18)).clamp(0.0, 1.0);
                let off = (from[0] - d[0] * t).hypot(from[1] - d[1] * t);
                let turned = (d[0] * along[1] - d[1] * along[0]).abs();
                off <= WITHIN && (l < 2.0 * WITHIN || turned <= 0.5 * l)
            })
    }
}
