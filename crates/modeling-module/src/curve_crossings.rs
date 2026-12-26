//! Where two curves meet, at least one of them a cubic piece or an ellipse. Two lines or circles have their own formulas in `profile`.

// Regions and the sketch tools read crossings, replay never does, so they may use the platform's math library.
#![allow(clippy::disallowed_methods)]

use crate::free_curve::{Chain, Cubic};
use crate::operation::sketch::Point2D;
use crate::oval::OvalPart;

/// Curves this close run along each other, and places where they do count as one contact.
const TOUCH: f64 = 1e-7;

/// Shorter pieces still running along each other are not split further.
const SHORTEST: f64 = 1e-5;

/// Contacts longer than this are shared stretches, which have two ends.
const STRETCH: f64 = 0.5;

/// Most pairs of parts looked at for two curves.
const MOST_PAIRS: usize = 40_000;

/// A curve with its parameter from 0 to 1.
#[derive(Debug, Clone, Copy)]
pub enum Track<'a> {
    Line {
        a: Point2D,
        b: Point2D,
    },
    Arc {
        center: Point2D,
        radius: f64,
        start: f64,
        sweep: f64,
    },
    Cubic(&'a Cubic),
    Ellipse(&'a OvalPart),
}

/// A place two curves meet, with its parameter on each.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meeting {
    pub at: Point2D,
    pub on: [f64; 2],
}

/// The part of a curve between two of its parameters.
type Span = (f64, f64);

fn cross(a: Point2D, b: Point2D) -> f64 {
    a.x.mul_add(b.y, -(a.y * b.x))
}

fn sub(a: Point2D, b: Point2D) -> Point2D {
    Point2D::new(a.x - b.x, a.y - b.y)
}

fn size(v: Point2D) -> f64 {
    v.x.hypot(v.y)
}

impl Track<'_> {
    fn at(&self, t: f64) -> Point2D {
        match self {
            Self::Line { a, b } => {
                Point2D::new((b.x - a.x).mul_add(t, a.x), (b.y - a.y).mul_add(t, a.y))
            }
            Self::Arc {
                center,
                radius,
                start,
                sweep,
            } => {
                let (sin, cos) = sweep.mul_add(t, *start).sin_cos();
                Point2D::new(radius.mul_add(cos, center.x), radius.mul_add(sin, center.y))
            }
            Self::Cubic(piece) => piece.at(t),
            Self::Ellipse(part) => part.at(part.sweep * t),
        }
    }

    fn first(&self, t: f64) -> Point2D {
        match self {
            Self::Line { a, b } => sub(*b, *a),
            Self::Arc {
                radius,
                start,
                sweep,
                ..
            } => {
                let (sin, cos) = sweep.mul_add(t, *start).sin_cos();
                Point2D::new(-radius * sweep * sin, radius * sweep * cos)
            }
            Self::Cubic(piece) => piece.first(t),
            Self::Ellipse(part) => {
                let d = part.oval.direction(part.sweep.mul_add(t, part.start));
                Point2D::new(d.x * part.sweep, d.y * part.sweep)
            }
        }
    }

    /// The largest second derivative along the curve.
    fn bend(&self) -> f64 {
        match self {
            Self::Line { .. } => 0.0,
            Self::Arc { radius, sweep, .. } => radius * sweep * sweep,
            Self::Cubic(piece) => piece.bend(),
            Self::Ellipse(part) => {
                let [a, b] = part.oval.radii();
                a.max(b) * part.sweep * part.sweep
            }
        }
    }

    /// Parts short enough that none turns by more than a right angle for its bend alone.
    fn spans(&self) -> Vec<Span> {
        let count = match self {
            Self::Line { .. } => 1,
            Self::Arc { sweep, .. } | Self::Ellipse(OvalPart { sweep, .. }) => {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    (sweep.abs().ceil() as usize).max(1)
                }
            }
            Self::Cubic(_) => 2,
        };
        #[allow(clippy::cast_precision_loss)]
        (0..count)
            .map(|i| (i as f64 / count as f64, (i + 1) as f64 / count as f64))
            .collect()
    }
}

/// A part of a curve with its ends and how far it may leave the straight line between them.
struct Part {
    span: Span,
    ends: [Point2D; 2],
    bow: f64,
    chord: f64,
}

impl Part {
    fn of(track: &Track, bend: f64, span: Span) -> Self {
        let ends = [track.at(span.0), track.at(span.1)];
        let width = span.1 - span.0;
        Self {
            span,
            ends,
            bow: bend * width * width / 8.0,
            chord: ends[0].distance(ends[1]),
        }
    }

    /// Whether `other` lies wholly on one side of this part or past its ends.
    fn apart(&self, other: &Self) -> bool {
        let reach = self.bow + other.bow + TOUCH;
        let ([a, b], [c, d]) = (self.ends, other.ends);
        let outside = |a0: f64, a1: f64, c0: f64, c1: f64| {
            a0.min(a1) > c0.max(c1) + reach || c0.min(c1) > a0.max(a1) + reach
        };
        if outside(a.x, b.x, c.x, d.x) || outside(a.y, b.y, c.y, d.y) {
            return true;
        }
        if self.chord <= reach {
            return false;
        }
        let along = sub(b, a);
        let (left, right) = (
            cross(along, sub(c, a)) / self.chord,
            cross(along, sub(d, a)) / self.chord,
        );
        left.min(right) > reach || left.max(right) < -reach
    }

    const fn halves(&self) -> [Span; 2] {
        let middle = f64::midpoint(self.span.0, self.span.1);
        [(self.span.0, middle), (middle, self.span.1)]
    }

    fn flat(&self) -> bool {
        self.bow <= 0.01 * self.chord
    }
}

/// The sine of the widest angle the curve makes with its direction at the middle of `span`.
fn swing(track: &Track, bend: f64, span: Span) -> (Point2D, f64) {
    let middle = track.first(f64::midpoint(span.0, span.1));
    (middle, 0.55 * bend * (span.1 - span.0) / size(middle))
}

/// The one crossing of two parts whose directions never agree, `None` when it lies outside either.
#[allow(clippy::many_single_char_names)]
fn step_to_crossing(a: &Track, b: &Track, sa: Span, sb: Span) -> Option<Meeting> {
    let (mut s, mut t) = (f64::midpoint(sa.0, sa.1), f64::midpoint(sb.0, sb.1));
    let (width_a, width_b) = (sa.1 - sa.0, sb.1 - sb.0);
    for _ in 0..30 {
        let gap = sub(b.at(t), a.at(s));
        let (da, db) = (a.first(s), b.first(t));
        let det = cross(da, db);
        if det == 0.0 {
            return None;
        }
        let (ds, dt) = (cross(gap, db) / det, cross(gap, da) / det);
        // Past half a width outside the crossing lies on another part.
        s = (s + ds).clamp(sa.0 - width_a, sa.1 + width_a);
        t = (t + dt).clamp(sb.0 - width_b, sb.1 + width_b);
        if ds.abs() < 1e-15 && dt.abs() < 1e-15 {
            break;
        }
    }
    let slack = 1e-9;
    let inside = |v: f64, span: Span| v >= span.0 - slack && v <= span.1 + slack;
    if !inside(s, sa) || !inside(t, sb) {
        return None;
    }
    let (s, t) = (s.clamp(0.0, 1.0), t.clamp(0.0, 1.0));
    let (p, q) = (a.at(s), b.at(t));
    (p.distance(q) <= TOUCH).then(|| Meeting {
        at: middle_of(p, q),
        on: [s, t],
    })
}

const fn middle_of(p: Point2D, q: Point2D) -> Point2D {
    Point2D::new(f64::midpoint(p.x, q.x), f64::midpoint(p.y, q.y))
}

/// Whether `p` lies within [`TOUCH`] of `track` near `span`, with its parameter there.
fn beside(track: &Track, span: Span, p: Point2D) -> Option<f64> {
    let width = span.1 - span.0;
    let mut t = f64::midpoint(span.0, span.1);
    for _ in 0..8 {
        let (gap, d) = (sub(p, track.at(t)), track.first(t));
        let speed = d.x.mul_add(d.x, d.y * d.y);
        if speed == 0.0 {
            return None;
        }
        let step = gap.x.mul_add(d.x, gap.y * d.y) / speed;
        t = (t + step)
            .clamp(span.0 - width, span.1 + width)
            .clamp(0.0, 1.0);
        if step.abs() < 1e-14 {
            break;
        }
    }
    (track.at(t).distance(p) <= TOUCH).then_some(t)
}

/// Where the curves run along each other, as parameters on both.
struct Contact {
    a: Span,
    b: Span,
}

/// Every place `a` and `b` meet, in order along `a`.
///
/// Both are halved until their directions can't agree any more, then stepped to the one point there. Where they run along each other within [`TOUCH`] counts as one contact.
pub fn meetings(a: &Track, b: &Track) -> Vec<Meeting> {
    let (bend_a, bend_b) = (a.bend(), b.bend());
    let mut open: Vec<(Span, Span)> = Vec::new();
    for x in a.spans() {
        open.extend(b.spans().into_iter().map(|y| (x, y)));
    }
    let mut crossings: Vec<Meeting> = Vec::new();
    let mut contacts: Vec<Contact> = Vec::new();
    let mut looked = 0;
    while let Some((sa, sb)) = open.pop() {
        looked += 1;
        if looked > MOST_PAIRS {
            break;
        }
        let (pa, pb) = (Part::of(a, bend_a, sa), Part::of(b, bend_b, sb));
        if pa.apart(&pb) || pb.apart(&pa) {
            continue;
        }
        let ((da, ra), (db, rb)) = (swing(a, bend_a, sa), swing(b, bend_b, sb));
        if ra + rb < 0.5 && cross(da, db).abs() > (ra + rb).max(1e-12) * size(da) * size(db) {
            crossings.extend(step_to_crossing(a, b, sa, sb));
            continue;
        }
        if pa.flat() && pb.flat() {
            let samples = [sa.0, f64::midpoint(sa.0, sa.1), sa.1];
            let along: Vec<f64> = samples
                .iter()
                .filter_map(|s| beside(b, sb, a.at(*s)))
                .collect();
            if let [first, _, last] = along[..] {
                contacts.push(Contact {
                    a: sa,
                    b: (first.min(last), first.max(last)),
                });
                continue;
            }
        }
        if pa.chord.max(pa.bow) < SHORTEST && pb.chord.max(pb.bow) < SHORTEST {
            contacts.push(Contact { a: sa, b: sb });
            continue;
        }
        // The longer one is split, so both shrink at the same pace.
        if pa.chord.max(pa.bow) >= pb.chord.max(pb.bow) {
            open.extend(pa.halves().map(|half| (half, sb)));
        } else {
            open.extend(pb.halves().map(|half| (sa, half)));
        }
    }
    let touched = joined(a, b, contacts);
    let near = |m: &Meeting, c: &Contact| {
        let slack = |track: &Track, t: f64| 2.0 * SHORTEST / size(track.first(t)).max(SHORTEST);
        let (sa, sb) = (slack(a, m.on[0]), slack(b, m.on[1]));
        m.on[0] >= c.a.0 - sa
            && m.on[0] <= c.a.1 + sa
            && m.on[1] >= c.b.0 - sb
            && m.on[1] <= c.b.1 + sb
    };
    crossings.retain(|m| !touched.iter().any(|c| near(m, c)));
    let mut found: Vec<Meeting> = Vec::new();
    for contact in &touched {
        found.extend(ends_of(a, b, contact));
    }
    for m in crossings {
        // Parts sharing an end both find a crossing there.
        if !found.iter().any(|f| {
            f.at.distance(m.at) < TOUCH
                && (f.on[0] - m.on[0]).abs() < 1e-3
                && (f.on[1] - m.on[1]).abs() < 1e-3
        }) {
            found.push(m);
        }
    }
    found.sort_by(|x, y| {
        x.on[0]
            .total_cmp(&y.on[0])
            .then(x.on[1].total_cmp(&y.on[1]))
    });
    found
}

/// Contacts next to each other on both curves as one.
fn joined(a: &Track, b: &Track, mut contacts: Vec<Contact>) -> Vec<Contact> {
    contacts.sort_by(|x, y| x.a.0.total_cmp(&y.a.0));
    let next_to = |track: &Track, x: Span, y: Span| {
        let gap = x.0.max(y.0) - x.1.min(y.1);
        gap <= 0.0 || gap * size(track.first(x.1.min(y.1))) <= 4.0 * SHORTEST
    };
    let mut out: Vec<Contact> = Vec::new();
    for c in contacts {
        let same = out
            .iter_mut()
            .find(|o| next_to(a, o.a, c.a) && next_to(b, o.b, c.b));
        match same {
            Some(o) => {
                o.a = (o.a.0.min(c.a.0), o.a.1.max(c.a.1));
                o.b = (o.b.0.min(c.b.0), o.b.1.max(c.b.1));
            }
            None => out.push(c),
        }
    }
    out
}

/// The one point of a short contact, both ends of a long one.
fn ends_of(a: &Track, b: &Track, contact: &Contact) -> Vec<Meeting> {
    let meeting = |s: f64| {
        let p = a.at(s);
        let t = beside(b, contact.b, p)?;
        Some(Meeting {
            at: middle_of(p, b.at(t)),
            on: [s, t],
        })
    };
    let (first, last) = contact.a;
    if a.at(first).distance(a.at(last)) > STRETCH {
        return [first, last].into_iter().filter_map(meeting).collect();
    }
    // The curves lie closest where they run parallel, which halving the angle between them finds.
    let angle = |s: f64| {
        beside(b, contact.b, a.at(s)).map(|t| {
            let (da, db) = (a.first(s), b.first(t));
            let side = da.x.mul_add(db.x, da.y * db.y).signum();
            side * cross(da, db)
        })
    };
    let (mut low, mut high) = (first, last);
    match (angle(low), angle(high)) {
        (Some(at_low), Some(at_high)) if at_low * at_high < 0.0 => {
            for _ in 0..40 {
                let middle = f64::midpoint(low, high);
                match angle(middle) {
                    Some(v) if v * at_low > 0.0 => low = middle,
                    Some(_) => high = middle,
                    None => break,
                }
            }
        }
        // Curves that only part run closest at the end they share.
        (Some(at_low), Some(at_high)) if at_low.abs() <= at_high.abs() => high = low,
        (Some(_), None) => high = low,
        (Some(_) | None, Some(_)) => low = high,
        (None, None) => {}
    }
    meeting(f64::midpoint(low, high)).into_iter().collect()
}

/// A monotone part of a chain: piece `index` between two of its parameters.
struct Stretch {
    index: usize,
    span: Span,
    piece: Cubic,
}

/// Where a curve crosses itself, with both its parameters there, the lower one first.
pub fn self_meetings(chain: &Chain) -> Vec<Meeting> {
    let mut stretches: Vec<Stretch> = Vec::new();
    for (index, piece) in chain.pieces.iter().enumerate() {
        let mut open = vec![(0.0, 1.0, 0)];
        while let Some((t0, t1, depth)) = open.pop() {
            let part = piece.part(t0, t1);
            if one_way(&part.control, sub(part.control[3], part.control[0])) || depth > 12 {
                stretches.push(Stretch {
                    index,
                    span: (t0, t1),
                    piece: part,
                });
            } else {
                let middle = f64::midpoint(t0, t1);
                open.extend([(middle, t1, depth + 1), (t0, middle, depth + 1)]);
            }
        }
    }
    let count = stretches.len();
    // The two ends of an open curve on one spot join there, they don't cross.
    let round = chain.closed || {
        let (first, last) = (&chain.pieces[0], &chain.pieces[chain.pieces.len() - 1]);
        first.control[0].distance(last.control[3]) < TOUCH
    };
    let mut found: Vec<Meeting> = Vec::new();
    for i in 0..count {
        for j in i + 1..count {
            let (a, b) = (&stretches[i], &stretches[j]);
            let after = j == i + 1;
            let before = round && i == 0 && j == count - 1;
            if apart(&a.piece.bounds(), &b.piece.bounds()) {
                continue;
            }
            // Neighbors running on the same way past their joint can't come back to each other.
            let at_joint = if after {
                Some(sub(b.piece.control[1], b.piece.control[0]))
            } else if before {
                Some(sub(a.piece.control[1], a.piece.control[0]))
            } else {
                None
            };
            if at_joint
                .is_some_and(|d| one_way(&a.piece.control, d) && one_way(&b.piece.control, d))
            {
                continue;
            }
            for m in meetings(&Track::Cubic(&a.piece), &Track::Cubic(&b.piece)) {
                let joint = |x: f64, y: f64| x > 1.0 - 1e-3 && y < 1e-3;
                if (after && joint(m.on[0], m.on[1])) || (before && joint(m.on[1], m.on[0])) {
                    continue;
                }
                #[allow(clippy::cast_precision_loss)]
                let param = |s: &Stretch, t: f64| {
                    (s.span.1 - s.span.0).mul_add(t, s.span.0) + s.index as f64
                };
                let on = [param(a, m.on[0]), param(b, m.on[1])];
                if !found.iter().any(|f| {
                    f.at.distance(m.at) < TOUCH
                        && (f.on[0] - on[0]).abs() < 1e-3
                        && (f.on[1] - on[1]).abs() < 1e-3
                }) {
                    found.push(Meeting { at: m.at, on });
                }
            }
        }
    }
    found
}

/// Whether two boxes lie further apart than a touch.
pub fn apart(a: &[f64; 4], b: &[f64; 4]) -> bool {
    b[0] > a[2] + TOUCH || a[0] > b[2] + TOUCH || b[1] > a[3] + TOUCH || a[1] > b[3] + TOUCH
}

/// Whether every leg of the control points runs along `direction`, which keeps the piece from turning back.
fn one_way(control: &[Point2D; 4], direction: Point2D) -> bool {
    control.windows(2).all(|leg| {
        let leg = sub(leg[1], leg[0]);
        leg.x.mul_add(direction.x, leg.y * direction.y) > 0.0
    })
}
