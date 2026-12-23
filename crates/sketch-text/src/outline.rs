//! What a font draws of one letter, sorted into sides and areas.

// A fused multiply-add rounds differently from one platform to the next, and a corner shared by two sides is a copy of one place.
#![allow(clippy::suboptimal_flops, clippy::float_cmp)]

use crate::{Area, Edge, Outline, Place, Side};
use skrifa::outline::OutlinePen;

/// Two sides go on smoothly when the sine of the angle between them is at most this, about one degree. Whole numbers bend a smooth outline by that much.
const SMOOTH: f64 = 0.02;

/// Collects the contours of a letter standing at `from`.
pub struct Pen {
    from: Place,
    at: Place,
    contours: Vec<Vec<Segment>>,
}

#[derive(Clone, Copy)]
enum Segment {
    Line([Place; 2]),
    Curve([Place; 4]),
}

impl Segment {
    const fn ends(&self) -> [Place; 2] {
        match self {
            Self::Line(ends) => *ends,
            Self::Curve([a, _, _, d]) => [*a, *d],
        }
    }

    /// The way the segment leaves its start and the way it reaches its end.
    fn ways(&self) -> [Place; 2] {
        match self {
            Self::Line([a, b]) => [sub(*b, *a); 2],
            Self::Curve([a, b, c, d]) => {
                let first = [*b, *c, *d].into_iter().find(|p| p != a).unwrap_or(*d);
                let last = [*c, *b, *a].into_iter().find(|p| p != d).unwrap_or(*a);
                [sub(first, *a), sub(*d, last)]
            }
        }
    }
}

fn sub(a: Place, b: Place) -> Place {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: Place, b: Place) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: Place, b: Place) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

impl Pen {
    pub const fn new(from: Place) -> Self {
        Self {
            from,
            at: from,
            contours: Vec::new(),
        }
    }

    /// The highest corner reached.
    pub fn top(&self) -> f64 {
        self.contours
            .iter()
            .flatten()
            .map(|segment| segment.ends()[0][1])
            .fold(0.0, f64::max)
    }

    fn place(&self, x: f32, y: f32) -> Place {
        [self.from[0] + f64::from(x), self.from[1] + f64::from(y)]
    }

    fn add(&mut self, segment: Segment) {
        let [start, end] = segment.ends();
        self.at = end;
        if start == end && matches!(segment, Segment::Line(_)) {
            return;
        }
        if let Some(contour) = self.contours.last_mut() {
            contour.push(segment);
        }
    }

    /// The areas drawn, their edges numbered from `first` on.
    ///
    /// A font draws the outside of an area one way round and its holes the other.
    pub fn areas(self, first: u32) -> Vec<Area> {
        let mut number = first;
        let contours: Vec<(f64, Outline)> = self
            .contours
            .into_iter()
            .filter(|contour| !contour.is_empty())
            .map(|contour| {
                let outline = Outline {
                    edges: edges(&contour, &mut number),
                };
                (signed_area(&outline), outline)
            })
            .filter(|(area, _)| *area != 0.0)
            .collect();
        let way = contours
            .iter()
            .max_by(|(a, _), (b, _)| a.abs().total_cmp(&b.abs()))
            .map_or(1.0, |(area, _)| area.signum());
        let (outside, holes): (Vec<_>, Vec<_>) = contours
            .into_iter()
            .partition(|(area, _)| area.signum() == way);
        let mut areas: Vec<(f64, Area)> = outside
            .into_iter()
            .map(|(size, outer)| {
                let holes = Vec::new();
                (size.abs(), Area { outer, holes })
            })
            .collect();
        let around: Vec<Vec<Place>> = areas.iter().map(|(_, a)| polygon(&a.outer)).collect();
        for (_, hole) in holes {
            let inside = start_of(&hole);
            let around = areas
                .iter_mut()
                .zip(&around)
                .filter(|(_, places)| contains(places, inside))
                .map(|(area, _)| area)
                .min_by(|(a, _), (b, _)| a.total_cmp(b));
            if let Some((_, area)) = around {
                area.holes.push(hole);
            }
        }
        areas.into_iter().map(|(_, area)| area).collect()
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.place(x, y);
        self.contours.push(Vec::new());
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let end = self.place(x, y);
        self.add(Segment::Line([self.at, end]));
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let (control, end) = (self.place(cx0, cy0), self.place(x, y));
        // The same curve as a cubic has its inner points two thirds of the way to the one of the quadratic.
        let toward = |p: Place| [0, 1].map(|i| (p[i] + 2.0 * control[i]) / 3.0);
        self.add(Segment::Curve([self.at, toward(self.at), toward(end), end]));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.add(Segment::Curve([
            self.at,
            self.place(cx0, cy0),
            self.place(cx1, cy1),
            self.place(x, y),
        ]));
    }

    fn close(&mut self) {
        if let Some(start) = self
            .contours
            .last()
            .and_then(|contour| contour.first())
            .map(|segment| segment.ends()[0])
        {
            self.add(Segment::Line([self.at, start]));
        }
    }
}

/// Whether `next` goes on from `segment` without a corner.
fn goes_on(segment: &Segment, next: &Segment) -> bool {
    let (a, b) = (segment.ways()[1], next.ways()[0]);
    let turn = cross(a, b);
    dot(a, b) > 0.0 && turn * turn <= SMOOTH * SMOOTH * dot(a, a) * dot(b, b)
}

/// `contour` as edges from corner to corner. A straight side stays its own edge, so it makes a flat face.
fn edges(contour: &[Segment], number: &mut u32) -> Vec<Edge> {
    let joined = |segment: &Segment, next: &Segment| {
        matches!((segment, next), (Segment::Curve(_), Segment::Curve(_))) && goes_on(segment, next)
    };
    let count = contour.len();
    // Start where an edge starts, so none is cut in two.
    let first = (0..count)
        .find(|i| !joined(&contour[(i + count - 1) % count], &contour[*i]))
        .unwrap_or(0);
    let mut shapes: Vec<Side> = Vec::new();
    for i in 0..count {
        let segment = &contour[(first + i) % count];
        match (segment, shapes.last_mut()) {
            (Segment::Curve(piece), Some(Side::Curve(pieces)))
                if joined(&contour[(first + i + count - 1) % count], segment) =>
            {
                pieces.push(*piece);
            }
            (Segment::Curve(piece), _) => shapes.push(Side::Curve(vec![*piece])),
            (Segment::Line(ends), _) => shapes.push(Side::Line(*ends)),
        }
    }
    shapes
        .into_iter()
        .map(|shape| {
            let edge = Edge {
                number: *number,
                shape,
            };
            *number += 1;
            edge
        })
        .collect()
}

fn start_of(outline: &Outline) -> Place {
    match &outline.edges[0].shape {
        Side::Line([a, _]) => *a,
        Side::Curve(pieces) => pieces[0][0],
    }
}

/// A few places along the outline, enough to tell sides and areas apart.
fn polygon(outline: &Outline) -> Vec<Place> {
    /// How many places stand for one curve.
    const STEPS: u32 = 8;
    let mut places = Vec::new();
    for edge in &outline.edges {
        match &edge.shape {
            Side::Line([a, _]) => places.push(*a),
            Side::Curve(pieces) => {
                for [a, b, c, d] in pieces {
                    for step in 0..STEPS {
                        let t = f64::from(step) / f64::from(STEPS);
                        let u = 1.0 - t;
                        places.push([0, 1].map(|i| {
                            u * u * (u * a[i] + 3.0 * t * b[i])
                                + t * t * (3.0 * u * c[i] + t * d[i])
                        }));
                    }
                }
            }
        }
    }
    places
}

fn signed_area(outline: &Outline) -> f64 {
    let places = polygon(outline);
    let next = places.iter().cycle().skip(1);
    places
        .iter()
        .zip(next)
        .map(|(a, b)| cross(*a, *b))
        .sum::<f64>()
        / 2.0
}

fn contains(places: &[Place], p: Place) -> bool {
    let next = places.iter().cycle().skip(1);
    let crossed = places
        .iter()
        .zip(next)
        .filter(|(a, b)| {
            (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        })
        .count();
    crossed % 2 == 1
}
