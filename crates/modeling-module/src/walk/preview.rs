use super::chamfer_sides::{into_face, Second};
use super::edge_feature::EdgeFeature;
use super::edge_sets::{EdgeSet, RadiusEnd};
use super::{body_is_empty, PreviewModel, WalkState};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::chamfer::SecondSize;
use crate::operation::extrude::ExtrudeExtent;
use crate::operation::revolve::{Revolve, RevolveExtent};
use crate::topo::registry::NameRegistry;
use nalgebra::Vector3;
use occara::geom::{self, Direction, Point};
use occara::shape::{Edge, Face, Shape, ShapeHistory, Vertex};
use uuid::Uuid;

fn coordinates(point: &Point) -> [f64; 3] {
    [point.x(), point.y(), point.z()]
}

/// The point of `face` nearest `point`.
fn nearest_on(face: &Face, point: [f64; 3]) -> Option<[f64; 3]> {
    let vertex = Vertex::from_point(&Point::new(point[0], point[1], point[2]));
    Some(
        Shape::from_face(face)
            .distance(&Shape::from_vertex(&vertex))?
            .on_self,
    )
}

/// The face of `faces` with the largest area, with what it came with.
fn largest<T>(faces: &[(Face, T)]) -> Option<&(Face, T)> {
    faces
        .iter()
        .filter_map(|entry| Some((entry.0.area()?, entry)))
        .max_by(|(a, _), (b, _)| a.total_cmp(b))
        .map(|(_, entry)| entry)
}

/// An arrow from `from` that reaches `to` at `length`.
fn arrow_to(from: [f64; 3], to: [f64; 3], length: f64) -> HandleAnchor {
    HandleAnchor::Arrow {
        origin: from,
        direction: std::array::from_fn(|i| (to[i] - from[i]) / length),
    }
}

impl WalkState<'_> {
    /// Keeps `tool` out of the body when `step` is the previewed draft, returning whether it did.
    pub(super) fn preview_adds(&mut self, step: Uuid, tool: &Shape) -> bool {
        if self.preview_step != Some(step) {
            return false;
        }
        self.preview.added.push(tool.clone());
        true
    }

    /// Keeps `model`, which the previewed draft's addition with its `names` and `history` makes, for its parts.
    pub(super) fn keep_preview_model(
        &mut self,
        model: &Shape,
        names: NameRegistry,
        history: &[(&dyn ShapeHistory, &Shape)],
    ) {
        if !matches!(self.preview_model, PreviewModel::None) {
            self.preview_model = PreviewModel::Several;
            return;
        }
        let mut all = self.names.clone();
        all.merge(names);
        for (history, made) in history {
            all.apply_history(*history, made);
        }
        self.preview_model = PreviewModel::Made(model.clone(), all);
    }

    /// Records the material `tools` cut out of the body when `step` is the previewed draft.
    pub(super) fn preview_cuts(&mut self, step: Uuid, tools: &[Shape]) {
        if self.preview_step != Some(step) {
            return;
        }
        if let Ok(cut) = self.body.intersect_all_op(tools).shape() {
            self.preview.removed.push(cut);
        }
    }

    /// Records what the previewed `step` added to and removed from `before`
    /// when it recorded neither itself. Records nothing when the volumes don't
    /// add up, so the view tints the step's faces instead.
    pub(super) fn preview_diff(&mut self, step: Uuid, before: &Shape) {
        if self.preview_step != Some(step)
            || self.handle_drag
            || !self.preview.added.is_empty()
            || !self.preview.removed.is_empty()
            || body_is_empty(before)
            || before.is_same(&self.body)
        {
            return;
        }
        let Some((removed, added)) = before.differences(&self.body) else {
            return;
        };
        let (gone, new) = (removed.volume(), added.volume());
        let mismatch = (before.volume() - gone + new - self.body.volume()).abs();
        if mismatch > 1e-3f64.mul_add(gone + new, 1e-9) {
            return;
        }
        for (shape, volume, into) in [
            (removed, gone, &mut self.preview.removed),
            (added, new, &mut self.preview.added),
        ] {
            if volume > 1e-9 {
                into.push(shape);
            }
        }
    }

    /// Records where the previewed extrude's depth ends, for a profile at `origin`.
    pub(super) fn preview_depth(
        &mut self,
        step: Uuid,
        extent: &ExtrudeExtent,
        origin: &Point,
        normal: &Direction,
    ) {
        if self.preview_step != Some(step) || self.preview.handle.is_some() {
            return;
        }
        let per_depth = match extent {
            ExtrudeExtent::Blind { .. } => 1.0,
            ExtrudeExtent::Symmetric { .. } => 0.5,
            _ => return,
        };
        let (x, y, z) = normal.get_components();
        self.preview.handle = Some(HandleAnchor::Arrow {
            origin: coordinates(origin),
            direction: [x * per_depth, y * per_depth, z * per_depth],
        });
    }

    /// Records the axis the previewed revolve turns a profile at `from` about, and with
    /// two sides the Second angle's arc the other way.
    pub(super) fn preview_angle(
        &mut self,
        step: Uuid,
        axis: &geom::Axis,
        from: &Point,
        revolve: &Revolve,
    ) {
        if self.preview_step != Some(step) {
            return;
        }
        let origin = coordinates(&axis.location());
        let (x, y, z) = axis.direction().get_components();
        let from = coordinates(from);
        let (range, second_range) = revolve.ranges();
        self.preview.handle = Some(HandleAnchor::Arc {
            origin,
            axis: [x, y, z],
            from,
            both_ways: revolve.extent == RevolveExtent::Symmetric,
            range,
        });
        if matches!(revolve.extent, RevolveExtent::TwoSides { .. }) {
            self.preview.number_handles.push((
                Number::SecondAngle,
                HandleAnchor::Arc {
                    origin,
                    axis: [-x, -y, -z],
                    from,
                    both_ways: false,
                    range: second_range,
                },
            ));
        }
    }

    /// Records the handle of the size of `set` of the previewed fillet or chamfer, which moves from the
    /// middle of the edge under the largest of `faces` onto that face in proportion to the size,
    /// or the handles at both ends of a radius that changes, or on both faces of a chamfer with a second size.
    pub(super) fn preview_edge_feature(
        &mut self,
        step: Uuid,
        set: &EdgeSet<'_>,
        faces: &[(Face, Edge)],
    ) {
        let (number, size) = (set.number, set.feature.size());
        if self.preview_step != Some(step) || size <= 0.0 {
            return;
        }
        if let Some(ends) = &set.ends {
            self.preview_radius_ends(faces, ends);
            return;
        }
        let Some((face, edge)) = largest(faces) else {
            return;
        };
        if let EdgeFeature::Chamfer {
            distance,
            second: Some(second),
        } = set.feature
        {
            self.preview_second_size(edge, distance, second);
            return;
        }
        // The centroid of a circle or arc lies off the edge, at a circle's center.
        let Some(corner) = edge
            .sample(3)
            .and_then(|points| points.get(1).map(coordinates))
        else {
            return;
        };
        let Some(at) = nearest_on(face, corner) else {
            return;
        };
        self.place_handle(number, arrow_to(corner, at, size));
    }

    /// Records the handles of a chamfer with a second size at the middle of `edge`: each distance along its face,
    /// the angle about the line where the cut leaves the face of the distance.
    fn preview_second_size(&mut self, edge: &Edge, distance: f64, second: Second<'_>) {
        let Some(side) = second.side(edge) else {
            return;
        };
        let (Some(corner), Some(along), Some(other)) = (
            edge.sample(3).map(|points| coordinates(&points[1])),
            into_face(edge, &side.face),
            into_face(edge, &side.other),
        ) else {
            return;
        };
        self.place_handle(
            Number::Distance,
            HandleAnchor::Arrow {
                origin: corner,
                direction: along.into(),
            },
        );
        match second.size {
            SecondSize::Distance(_) => self.place_handle(
                Number::SecondDistance,
                HandleAnchor::Arrow {
                    origin: corner,
                    direction: other.into(),
                },
            ),
            SecondSize::Angle(_) => {
                let Some(axis) = (-along).cross(&other).try_normalize(1e-9) else {
                    return;
                };
                let widest = (-along).angle(&other).to_degrees();
                let center = Vector3::from(corner) + along * distance;
                // Long enough to grab beside a short cut, short enough to stay near it.
                let radius = (edge.length().unwrap_or(0.0) / 5.0)
                    .min(distance * 10.0)
                    .max(distance * 1.5);
                self.place_handle(
                    Number::ChamferAngle,
                    HandleAnchor::Arc {
                        origin: center.into(),
                        axis: axis.into(),
                        from: (center - along * radius).into(),
                        both_ways: false,
                        range: [1.0, (widest - 1.0).max(1.0)],
                    },
                );
            }
        }
    }

    fn place_handle(&mut self, number: Number, anchor: HandleAnchor) {
        if number == Number::Radius || number == Number::Distance {
            self.preview.handle = Some(anchor);
        } else {
            self.preview.number_handles.push((number, anchor));
        }
    }

    /// Records the handles of a changing radius, each at its end of the chain, moving from the
    /// corner there onto the nearest of `faces` in proportion to its radius.
    fn preview_radius_ends(&mut self, faces: &[(Face, Edge)], ends: &[RadiusEnd; 2]) {
        for end in ends.iter().filter(|end| end.radius > 0.0) {
            let Some(corner) = end.vertex.as_vertex().map(|v| coordinates(&v.point())) else {
                continue;
            };
            let far = |at: &[f64; 3]| (0..3).map(|i| (at[i] - corner[i]).powi(2)).sum::<f64>();
            let nearest = faces
                .iter()
                .filter_map(|(face, _)| nearest_on(face, corner))
                .min_by(|a, b| far(a).total_cmp(&far(b)));
            if let Some(at) = nearest {
                self.place_handle(end.number, arrow_to(corner, at, end.radius));
            }
        }
    }

    /// Records the previewed shell's handle, which moves from the kept face
    /// behind its largest inner face onto that face in proportion to `thickness`.
    pub(super) fn preview_offset(&mut self, step: Uuid, faces: &[(Face, Face)], thickness: f64) {
        if self.preview_step != Some(step) || thickness <= 0.0 {
            return;
        }
        let Some((inner, kept)) = largest(faces) else {
            return;
        };
        let Some(at) = inner
            .centroid()
            .and_then(|c| nearest_on(inner, coordinates(&c)))
        else {
            return;
        };
        if let Some(zero) = nearest_on(kept, at) {
            self.preview.handle = Some(arrow_to(zero, at, thickness));
        }
    }
}
