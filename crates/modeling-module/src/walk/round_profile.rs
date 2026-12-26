//! The round profile of a sweep, a circle or ring across the start of its path.

use super::corners::{mitred_sweep, turns_at_corner, Along};
use super::sweep::{checked_sweep, StartCap};
use super::sweep_path::{key, SweepPath};
use super::{kernel_direction, kernel_point, WalkState};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::sketch::{BoundaryEdge, SketchRegion};
use crate::operation::sweep::{RoundProfile, Sweep};
use crate::step_error::{ProfileError, ProfileFeature};
use crate::topo::name::{CurveFragmentKey, RegionKey};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::shape::{Edge, EdgeEnd, Face, Shape, Wire};
use std::f64::consts::PI;
use uuid::{uuid, Uuid};

/// Name the outer and the inner circle, which no sketch holds. Part of the saved format.
const OUTER: Uuid = uuid!("0f8f3c5e-6d0b-4c56-9a43-6f0f5f2d7b11");
const INNER: Uuid = uuid!("b7a1c9d2-2f64-4e0e-8c1b-3d9a5e80c4f6");

impl WalkState<'_> {
    /// Sweeps `round` along `path` in place of the regions of `sweep`.
    pub(super) fn apply_round_sweep(
        &mut self,
        step: Uuid,
        sweep: &Sweep,
        round: &RoundProfile,
        path: &SweepPath,
    ) {
        self.preview_round_profile(step, round, path);
        match round_sweep(round, step, path) {
            Ok(swept) => {
                let feature = ProfileFeature::Sweep;
                self.merge_feature_tool(step, vec![swept], sweep.mode, feature, None, None);
            }
            Err(error) => self.fail(step, error),
        }
    }

    /// Records the drag handles of the previewed profile's sizes, on opposite sides of the path's start.
    fn preview_round_profile(&mut self, step: Uuid, round: &RoundProfile, path: &SweepPath) {
        if self.preview_step != Some(step) {
            return;
        }
        let Some(start) = PathStart::of_path(path) else {
            return;
        };
        let arrow = |origin: Point3<f64>, direction: Vector3<f64>| HandleAnchor::Arrow {
            origin: origin.into(),
            direction: direction.into(),
        };
        self.preview.handle = Some(arrow(start.center, start.up * 0.5));
        if round.wall.is_some() {
            let below = start.center - start.up * (round.diameter / 2.0);
            let wall = (Number::Thickness, arrow(below, start.up));
            self.preview.number_handles.push(wall);
        }
    }
}

fn round_sweep(
    round: &RoundProfile,
    step: Uuid,
    path: &SweepPath,
) -> Result<(Shape, NameRegistry), ProfileError> {
    let radius = round.diameter / 2.0;
    if radius <= 1e-9 {
        return Err(ProfileError::ZeroDiameter);
    }
    let bore = match round.wall {
        Some(wall) if wall <= 1e-9 => return Err(ProfileError::ZeroWall),
        Some(wall) if radius - wall <= 1e-9 => return Err(ProfileError::WallFillsTube),
        Some(wall) => Some(radius - wall),
        None => None,
    };
    let kernel = ProfileError::Kernel(ProfileFeature::Sweep);
    let sweep = |edges: &[Edge],
                 keys: &[CurveFragmentKey],
                 closed_in_space: bool,
                 start: Option<PathStart>| {
        let start = start.ok_or(kernel)?;
        let region = section(step, radius, bore, &start).ok_or(kernel)?;
        let path = (edges, keys, closed_in_space);
        let cap = StartCap::At(start.center);
        checked_sweep(&region, step, path, (cap, None), || false)
    };
    let start = PathStart::of_path(path);
    if turns_at_corner(&path.edges, path.closed_in_space) {
        let start = start.ok_or(kernel)?;
        let region = section(step, radius, bore, &start).ok_or(kernel)?;
        let along = Along {
            edges: &path.edges,
            keys: &path.keys,
            plane: (start.center, start.along),
            round: true,
            closed_in_space: path.closed_in_space,
        };
        return mitred_sweep(&region, step, &along, StartCap::At(start.center));
    }
    match sweep(&path.edges, &path.keys, path.closed_in_space, start) {
        // A circle that comes back turned still meets itself, so the two halves of the path join.
        Err(ProfileError::TurningPath) if path.edges.len() > 1 => {
            let (edges, more_edges) = path.edges.split_at(path.edges.len() / 2);
            let (keys, more_keys) = path.keys.split_at(edges.len());
            let (half, mut names) = sweep(edges, keys, false, PathStart::of(edges))?;
            let (other, other_names) =
                sweep(more_edges, more_keys, false, PathStart::of(more_edges))?;
            let op = half.fuse_op(&other);
            let whole = op.shape().map_err(|_| kernel)?;
            let volume = half.volume() + other.volume();
            let bore = bore.unwrap_or(0.0);
            let section = PI * radius.mul_add(radius, -bore * bore);
            // Against one thickness of the profile, since a crossing is little beside a long rod.
            if (whole.volume() - volume).abs() > section * round.diameter * 1e-2 {
                return Err(ProfileError::SweepSelfIntersects);
            }
            names.merge(other_names);
            names.apply_history(&op, &whole);
            Ok((whole, names))
        }
        swept => swept,
    }
}

/// Where a path starts, with unit directions along and across it.
struct PathStart {
    center: Point3<f64>,
    along: Vector3<f64>,
    /// Across the path, as upright as it can be.
    up: Vector3<f64>,
    side: Vector3<f64>,
}

impl PathStart {
    /// The start of a whole path, whatever order and direction its curves were picked in.
    fn of_path(path: &SweepPath) -> Option<Self> {
        let Some(at) = path.start else {
            return Self::of(&path.edges);
        };
        let away = |end: &EdgeEnd| (Point3::from(end.point) - at).norm();
        path.edges
            .iter()
            .filter_map(Edge::curve_ends)
            .flat_map(|[first, last]| [(first, 1.0), (last, -1.0)])
            .min_by(|(a, _), (b, _)| away(a).total_cmp(&away(b)))
            .map(|(end, sign)| Self::at(end, sign))
    }

    /// The start of an open path, at the free end of its first edge.
    fn of(edges: &[Edge]) -> Option<Self> {
        let [first, last] = edges.first()?.curve_ends()?;
        let backward = edges.get(1).and_then(Edge::curve_ends).is_some_and(|next| {
            let away = |from: [f64; 3]| {
                next.iter()
                    .map(|end| (Point3::from(end.point) - Point3::from(from)).norm())
                    .fold(f64::INFINITY, f64::min)
            };
            away(first.point) < away(last.point)
        });
        let (start, sign) = if backward { (last, -1.0) } else { (first, 1.0) };
        Some(Self::at(start, sign))
    }

    /// The start at `start`, the path running along the edge there or, with a `sign` of -1, against it.
    fn at(start: EdgeEnd, sign: f64) -> Self {
        let along = Vector3::from(start.direction) * sign;
        let upright = if along.z.abs() > 0.9 {
            Vector3::x()
        } else {
            Vector3::z()
        };
        let side = along.cross(&upright).normalize();
        Self {
            center: start.point.into(),
            along,
            up: side.cross(&along),
            side,
        }
    }
}

/// The disc of `radius`, with a hole of radius `bore` in a tube, across the path at `start`.
fn section(step: Uuid, radius: f64, bore: Option<f64>, start: &PathStart) -> Option<SketchRegion> {
    // The seam off the axes, since the faces beside an edge of the body cut the circle there.
    let seam = (start.side - start.up * 3.0).normalize();
    let normal = kernel_direction(&start.along).ok()?;
    let circle = |radius: f64| {
        let first = kernel_point(&(start.center + seam * radius));
        let circle = Edge::circle_from(&kernel_point(&start.center), &normal, &first)?;
        Wire::new(&[&circle]).ok()
    };
    let outer = circle(radius)?;
    let inner = match bore {
        Some(bore) => Some(circle(bore)?),
        None => None,
    };
    let face = Face::from_wires(&outer, &inner.iter().collect::<Vec<_>>()).ok()?;
    let between = bore.map_or(0.0, |bore| f64::midpoint(bore, radius));
    // The face's own edges, since the pipe's history knows only those.
    let boundary_edges = Shape::from_face(&face)
        .edges()
        .map(|edge| {
            let outside = edge.circle_radius()? > between;
            let key = key(if outside { OUTER } else { INNER });
            Some(BoundaryEdge {
                key,
                shared: key,
                twin: None,
                edge,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(SketchRegion {
        key: RegionKey {
            sketch: step,
            // Without the inner circle, so the ends keep their names when a rod turns into a tube.
            boundary: vec![key(OUTER)],
            ordinal: 0,
        },
        face,
        outer,
        outline: vec![key(OUTER)],
        boundary_edges,
        text: None,
    })
}
