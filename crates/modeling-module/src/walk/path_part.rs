//! The part of its path a sweep runs along.

use super::sweep::nearer;
use super::sweep_path::{SweepPath, LOOSEST_JOIN};
use super::{kernel_direction, kernel_point, point3, WalkState};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::sketch::{ResolvedFrame, SketchRegion};
use crate::operation::sweep::{PartLength, Sweep};
use nalgebra::{Point3, Vector3};
use occara::shape::{Edge, Shape, Vertex};
use std::ops::Range;
use uuid::Uuid;

/// Stretches shorter than this are left out, in millimeters.
const SHORTEST: f64 = 1e-7;
/// Points along a curved stretch of the path its drag handle follows.
const HANDLE_POINTS: usize = 65;

/// What tells where along its path a sweep starts.
#[derive(Clone, Copy)]
pub(super) enum StartNear<'a> {
    /// The end of the path nearest the region, on a closed path where it crosses the profile's plane.
    Profile(&'a ResolvedFrame, &'a SketchRegion),
    /// The end of a curve of the path nearest the path's own start.
    Start,
}

impl WalkState<'_> {
    /// The part of `path` that `sweep` runs along, all of it when the sweep is set no part.
    /// Records the drag handle of the part's length for a preview. `None` when the kernel can't
    /// measure or cut the path.
    pub(super) fn swept_part(
        &mut self,
        step: Uuid,
        sweep: &Sweep,
        path: SweepPath,
        near: StartNear<'_>,
    ) -> Option<SweepPath> {
        let placed = |(number, _): &(Number, HandleAnchor)| *number == Number::Distance;
        let handles =
            self.preview_step == Some(step) && !self.preview.number_handles.iter().any(placed);
        if sweep.part.is_none() && !handles {
            return Some(path);
        }
        let flipped = sweep.part.is_some_and(|part| part.flipped);
        let kept = sweep.part.and_then(|part| part.start);
        let Some(route) = Route::along(&path, near, flipped) else {
            return sweep.part.is_none().then_some(path);
        };
        if handles {
            let points = route.points();
            let to = |most: f64| {
                let scale = most / route.length;
                HandleAnchor::Path(points.iter().map(|(at, p)| (at * scale, *p)).collect())
            };
            let handles = [
                (Number::Distance, to(route.length)),
                (Number::Share, to(100.0)),
            ];
            if sweep.round.is_none() {
                // The first number of a drawn sweep that is set a part, so its handle stays while
                // Taper or Twist is typed into.
                self.preview.handle = match sweep.part.map(|part| part.length) {
                    Some(PartLength::Distance(_)) => Some(handles[0].1.clone()),
                    Some(PartLength::Share(_)) => Some(handles[1].1.clone()),
                    None => None,
                };
            }
            self.preview.number_handles.extend(handles);
            self.preview.path_start = route.from.and_then(|at| path.end_at(&at, kept));
        }
        let Some(part) = sweep.part else {
            return Some(path);
        };
        let start = route.start();
        let length = part.length.of(route.length);
        if length >= route.length - SHORTEST {
            return Some(SweepPath { start, ..path });
        }
        let (edges, curves) = route.take(length)?;
        Some(SweepPath {
            keys: curves.iter().map(|&i| path.keys[i]).collect(),
            edges,
            arc: None,
            closed_in_space: false,
            start,
            ends: Vec::new(),
            normal: path.normal,
        })
    }
}

/// A stretch of one curve of the path, between two lengths from the curve's first end.
#[derive(Debug, Clone)]
struct Stretch {
    curve: usize,
    span: Range<f64>,
    /// The path runs along it toward the curve's first end.
    backward: bool,
}

impl Stretch {
    fn length(&self) -> f64 {
        self.span.end - self.span.start
    }

    /// The two stretches before and after `length` along the path.
    fn split(self, length: f64) -> [Self; 2] {
        let Range { start, end } = self.span;
        let spans = if self.backward {
            [end - length..end, start..end - length]
        } else {
            [start..start + length, start + length..end]
        };
        spans.map(|span| Self { span, ..self })
    }
}

/// Whether each curve, given by its two ends in the order the curves join, runs toward its first end.
pub(super) fn runs_backward(ends: &[[Point3<f64>; 2]]) -> Vec<bool> {
    let mut at: Option<Point3<f64>> = None;
    ends.iter()
        .enumerate()
        .map(|(curve, &[first, last])| {
            let backward = match (at, ends.get(curve + 1)) {
                (Some(at), _) => (last - at).norm() < (first - at).norm(),
                (None, Some(next)) => {
                    let away = |p: Point3<f64>| (next[0] - p).norm().min((next[1] - p).norm());
                    away(first) < away(last)
                }
                (None, None) => false,
            };
            at = Some(if backward { first } else { last });
            backward
        })
        .collect()
}

/// A path as the sweep runs along it, from its start to its far end.
struct Route<'a> {
    edges: &'a [Edge],
    stretches: Vec<Stretch>,
    /// The stretches run against the order the path's curves join in.
    reversed: bool,
    length: f64,
    /// The end the path runs from unless flipped, `None` on a closed one that starts at the profile.
    from: Option<Point3<f64>>,
}

impl<'a> Route<'a> {
    fn along(path: &'a SweepPath, near: StartNear<'_>, flipped: bool) -> Option<Self> {
        let edges = &path.edges[..];
        let ends: Vec<[Point3<f64>; 2]> = edges
            .iter()
            .map(|edge| {
                edge.curve_ends()
                    .map(|ends| ends.map(|end| end.point.into()))
            })
            .collect::<Option<_>>()?;
        let mut stretches = Vec::with_capacity(edges.len());
        for ((curve, edge), backward) in edges.iter().enumerate().zip(runs_backward(&ends)) {
            stretches.push(Stretch {
                curve,
                span: 0.0..edge.length()?,
                backward,
            });
        }
        let length = stretches.iter().map(Stretch::length).sum();
        let mut route = Self {
            edges,
            stretches,
            reversed: false,
            length,
            from: None,
        };
        let [start, end] = [route.start()?, route.end()?];
        let gap = (end - start).norm();
        if gap <= SHORTEST * 10.0 || path.closed_in_space && gap <= LOOSEST_JOIN {
            route.start_loop(path, near, flipped)?;
        } else {
            let from_end = match near {
                StartNear::Profile(_, region) => {
                    let to_start = off_region(region, &start)?;
                    let to_end = off_region(region, &end)?;
                    if (to_start - to_end).abs() > SHORTEST {
                        to_end < to_start
                    } else {
                        path.start
                            .is_some_and(|at| (end - at).norm() < (start - at).norm())
                    }
                }
                StartNear::Start => path
                    .start
                    .is_some_and(|at| (end - at).norm() < (start - at).norm()),
            };
            route.from = Some(if from_end { end } else { start });
            if from_end != flipped {
                route.reverse();
            }
        }
        Some(route)
    }

    fn reverse(&mut self) {
        self.stretches.reverse();
        for stretch in &mut self.stretches {
            stretch.backward = !stretch.backward;
        }
        self.reversed = !self.reversed;
    }

    /// Starts a closed path where the sweep does, running counterclockwise as its sketch is seen.
    /// One in no single sketch runs so as seen from above, from the front when upright and from
    /// the right when across the front.
    fn start_loop(&mut self, path: &SweepPath, near: StartNear<'_>, flipped: bool) -> Option<()> {
        let points = self.points();
        let area: Vector3<f64> = points
            .windows(2)
            .map(|pair| {
                let [a, b] =
                    [pair[0].1, pair[1].1].map(|p| Point3::from(p) - Point3::from(points[0].1));
                a.cross(&b)
            })
            .sum();
        let facing = path.normal.map_or_else(
            || {
                [area.z, -area.y, area.x]
                    .into_iter()
                    .find(|part| part.abs() > area.norm() * 1e-6)
                    .unwrap_or(1.0)
            },
            |normal| area.dot(&normal),
        );
        if (facing < 0.0) != flipped {
            self.reverse();
        }
        let start = match near {
            StartNear::Profile(frame, region) => {
                let centroid = point3(&region.face.centroid()?);
                self.crossing(frame, region, &centroid)
                    .or_else(|| self.nearest(&centroid))
            }
            StartNear::Start => {
                self.from = path.start;
                path.start.and_then(|at| self.nearest_corner(&at))
            }
        };
        let (curve, at) = start?;
        let first = self.stretches.iter().position(|s| s.curve == curve)?;
        self.stretches.rotate_left(first);
        let whole = self.stretches.remove(0);
        let before = if whole.backward {
            whole.length() - at
        } else {
            at
        };
        let [last, first] = whole.split(before);
        for (stretch, place) in [(first, 0), (last, self.stretches.len() + 1)] {
            if stretch.length() > SHORTEST {
                let place = place.min(self.stretches.len());
                self.stretches.insert(place, stretch);
            }
        }
        Some(())
    }

    /// Where the path crosses the plane of `frame` nearest to the region, or to its middle where
    /// it does so twice inside, as a curve and the length along it.
    fn crossing(
        &self,
        frame: &ResolvedFrame,
        region: &SketchRegion,
        middle: &Point3<f64>,
    ) -> Option<(usize, f64)> {
        let away = |p: &Point3<f64>| Some([off_region(region, p)?, (p - middle).norm()]);
        (self.edges.iter().enumerate())
            .flat_map(|(curve, edge)| {
                let crossings = crossings(edge, frame, 1e-6).into_iter();
                crossings.map(move |(at, p)| (curve, at, p))
            })
            .filter_map(|(curve, at, p)| Some((away(&p)?, (curve, at))))
            .min_by(|(a, _), (b, _)| nearer(a, b))
            .map(|(_, place)| place)
    }

    /// The place on the path about nearest to `to`.
    fn nearest(&self, to: &Point3<f64>) -> Option<(usize, f64)> {
        self.stretches
            .iter()
            .flat_map(|stretch| {
                let points = self.points_on(stretch);
                points.into_iter().map(|(along, p)| {
                    let at = if stretch.backward {
                        stretch.span.end - along
                    } else {
                        stretch.span.start + along
                    };
                    ((Point3::from(p) - to).norm(), (stretch.curve, at))
                })
            })
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, place)| place)
    }

    /// The start of the curve of the path nearest to `to`.
    fn nearest_corner(&self, to: &Point3<f64>) -> Option<(usize, f64)> {
        self.stretches
            .iter()
            .filter_map(|stretch| {
                let at = if stretch.backward {
                    stretch.span.end
                } else {
                    stretch.span.start
                };
                let away = (self.at(stretch.curve, at)? - to).norm();
                Some((away, (stretch.curve, at)))
            })
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, place)| place)
    }

    /// The point on a curve at a length from its first end.
    fn at(&self, curve: usize, length: f64) -> Option<Point3<f64>> {
        point_at(&self.edges[curve], length)
    }

    fn start(&self) -> Option<Point3<f64>> {
        let first = self.stretches.first()?;
        let at = if first.backward {
            first.span.end
        } else {
            first.span.start
        };
        self.at(first.curve, at)
    }

    fn end(&self) -> Option<Point3<f64>> {
        let last = self.stretches.last()?;
        let at = if last.backward {
            last.span.start
        } else {
            last.span.end
        };
        self.at(last.curve, at)
    }

    /// Points along the path from its start, each with the length there.
    fn points(&self) -> Vec<(f64, [f64; 3])> {
        let mut points: Vec<(f64, [f64; 3])> = Vec::new();
        let mut before = 0.0;
        for stretch in &self.stretches {
            let skip = usize::from(!points.is_empty());
            let on = self.points_on(stretch).into_iter().skip(skip);
            points.extend(on.map(|(along, p)| (before + along, p)));
            before += stretch.length();
        }
        points
    }

    /// Points along one stretch in the path's direction, each with the length from its start.
    fn points_on(&self, stretch: &Stretch) -> Vec<(f64, [f64; 3])> {
        // The whole curve where the kernel can't cut the stretch out of it.
        let edge = self
            .stretch_edge(stretch)
            .unwrap_or_else(|| self.edges[stretch.curve].clone());
        let count = if edge.is_line() { 2 } else { HANDLE_POINTS };
        let mut points = edge.sample(count).unwrap_or_default();
        if stretch.backward {
            points.reverse();
        }
        let mut along = 0.0;
        let mut previous: Option<Point3<f64>> = None;
        let mut on: Vec<(f64, [f64; 3])> = points
            .iter()
            .map(|p| {
                let p = point3(p);
                along += previous.map_or(0.0, |previous| (p - previous).norm());
                previous = Some(p);
                (along, p.into())
            })
            .collect();
        // The chords between the points fall short of the curve.
        let scale = stretch.length() / along.max(SHORTEST);
        for (at, _) in &mut on {
            *at *= scale;
        }
        on
    }

    fn stretch_edge(&self, stretch: &Stretch) -> Option<Edge> {
        let edge = &self.edges[stretch.curve];
        let Range { start, end } = stretch.span;
        if start <= SHORTEST && end >= edge.length()? - SHORTEST {
            Some(edge.clone())
        } else {
            edge.part(start, end)
        }
    }

    /// The first `length` millimeters of the path as edges, each with the place of its curve, in
    /// the order the path's curves join in.
    fn take(&self, length: f64) -> Option<(Vec<Edge>, Vec<usize>)> {
        let mut left = length;
        let mut taken: Vec<Stretch> = Vec::new();
        for stretch in &self.stretches {
            if left <= SHORTEST {
                break;
            }
            let along = stretch.length();
            taken.push(if left < along - SHORTEST {
                let [first, _] = stretch.clone().split(left);
                first
            } else {
                stretch.clone()
            });
            left -= along;
        }
        // One edge across the seam of a circle, so the sweep gets one face there.
        if let [a, b] = &taken[..] {
            if a.curve == b.curve {
                let edge = &self.edges[a.curve];
                let whole = edge.length()?;
                let across = if a.backward {
                    edge.part(b.span.start - whole, a.span.end)
                } else {
                    edge.part(a.span.start, whole + b.span.end)
                };
                if let Some(across) = across {
                    return Some((vec![across], vec![a.curve]));
                }
            }
        }
        if self.reversed {
            taken.reverse();
        }
        let curves = taken.iter().map(|stretch| stretch.curve).collect();
        let edges: Vec<Edge> = taken
            .iter()
            .map(|stretch| self.stretch_edge(stretch))
            .collect::<Option<_>>()?;
        (!edges.is_empty()).then_some((edges, curves))
    }
}

/// The point on `edge` at a length from its first end.
fn point_at(edge: &Edge, length: f64) -> Option<Point3<f64>> {
    let [first, _] = edge.curve_ends()?;
    if length <= SHORTEST {
        return Some(first.point.into());
    }
    let [_, last] = edge.part(0.0, length)?.curve_ends()?;
    Some(last.point.into())
}

/// Where `edge` crosses the plane of `frame` or ends within `tolerance` of it, each with the length
/// from its first end.
fn crossings(edge: &Edge, frame: &ResolvedFrame, tolerance: f64) -> Vec<(f64, Point3<f64>)> {
    let Ok(normal) = kernel_direction(&frame.normal) else {
        return Vec::new();
    };
    let lengths = edge.crossings(&kernel_point(&frame.origin), &normal);
    let mut found: Vec<_> = (lengths.into_iter())
        .filter_map(|at| Some((at, point_at(edge, at)?)))
        .collect();
    if let Some((ends, length)) = edge.curve_ends().zip(edge.length()) {
        for (end, at) in ends.iter().zip([0.0, length]) {
            let p = Point3::from(end.point);
            if (p - frame.origin).dot(&frame.normal).abs() <= tolerance {
                found.push((at, p));
            }
        }
    }
    found
}

/// Whether `part` of the path `whole` holds the place nearest the region where the path meets the
/// region's plane, as it does when the path never meets it.
pub(super) fn holds_profile(
    part: &[Edge],
    whole: &[Edge],
    frame: &ResolvedFrame,
    region: &SketchRegion,
) -> bool {
    let nearest = |edges: &[Edge]| {
        (edges.iter())
            .flat_map(|edge| crossings(edge, frame, LOOSEST_JOIN))
            .filter_map(|(_, p)| off_region(region, &p))
            .min_by(f64::total_cmp)
    };
    nearest(whole).is_none_or(|off| nearest(part).is_some_and(|own| own <= off + LOOSEST_JOIN))
}

fn off_region(region: &SketchRegion, p: &Point3<f64>) -> Option<f64> {
    let vertex = Shape::from_vertex(&Vertex::from_point(&kernel_point(p)));
    Some(Shape::from_face(&region.face).distance(&vertex)?.value)
}
