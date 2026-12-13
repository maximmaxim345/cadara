use super::{kernel_direction, kernel_point, point3, WalkState};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::coil::{Coil, CoilSection, CoilSize};
use crate::operation::pattern::{Axis, AxisRef};
use crate::step_error::{AxisError, CoilError, ProfileFeature};
use crate::topo::name::{CapSide, NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use nalgebra::{Point3, Vector3};
use occara::geom;
use occara::pipe_shell::PipeShell;
use occara::shape::{Edge, Face, Shape, Wire};
use uuid::Uuid;

/// Where a coil starts and which way it rises.
struct CoilAxis {
    origin: Point3<f64>,
    along: Vector3<f64>,
    /// Across the axis, toward the first section.
    out: Vector3<f64>,
}

impl WalkState<'_> {
    pub(super) fn apply_coil(&mut self, step: Uuid, coil: &Coil) {
        // A coil without an axis yet builds nothing.
        let Some(axis) = &coil.axis else {
            return;
        };
        let line = match self.coil_axis(axis) {
            Ok(line) => line,
            Err(e) => {
                self.fail_axis(step, axis, e, |e| CoilError::Axis(e).into());
                return;
            }
        };
        if coil.diameter <= coil.section_size {
            self.fail(step, CoilError::ReachesAxis);
            return;
        }
        if coil.pitch() <= coil.section_size {
            let error = match coil.size {
                CoilSize::Pitch { .. } => CoilError::TurnsOverlap,
                CoilSize::Height { .. } => CoilError::TurnsOverlapByHeight,
            };
            self.fail(step, error);
            return;
        }
        let radius = coil.diameter / 2.0;
        let center = line.origin + line.out * radius;
        let Some((section, sides)) = section(coil, &center, &line) else {
            self.fail(step, CoilError::Kernel);
            return;
        };
        let (Ok(along), Ok(out)) = (kernel_direction(&line.along), kernel_direction(&line.out))
        else {
            self.fail(step, CoilError::Kernel);
            return;
        };
        let axis = geom::Axis::new(&kernel_point(&line.origin), &along);
        let pipe = PipeShell::coil(
            &section,
            &axis,
            &out,
            radius,
            coil.pitch(),
            coil.revolutions,
        );
        let Ok(solid) = pipe.shape() else {
            self.fail(step, CoilError::Kernel);
            return;
        };
        let mut names = NameRegistry::default();
        let name = |tag| TopoName {
            step,
            kind: SubshapeKind::Face,
            tag,
            parents: vec![],
        };
        for (edge, side) in &sides {
            for (turn, face) in (0..).zip(pipe.generated(&Shape::from_edge(edge))) {
                names.insert(name(NameTag::CoilSide { side: *side, turn }), face);
            }
        }
        for (cap, side) in [
            (pipe.first_shape(), CapSide::Start),
            (pipe.last_shape(), CapSide::End),
        ] {
            if let Some(cap) = cap {
                names.insert(name(NameTag::CoilCap { side }), cap);
            }
        }
        self.preview_coil(step, coil, &line, &center);
        let samples = coil
            .samples(line.origin, line.along, line.out, 384)
            .into_iter()
            .map(|(point, weight)| ([point.x, point.y, point.z], weight))
            .collect();
        self.merge_feature_tool(
            step,
            vec![(solid, names)],
            coil.mode,
            ProfileFeature::Coil,
            None,
            Some(samples),
        );
    }

    /// The coil's axis, starting at the end of a curved face or an edge the axis runs away from.
    fn coil_axis(&self, axis: &Axis) -> Result<CoilAxis, AxisError> {
        let resolved = self.resolve_axis(axis)?;
        let mut origin = point3(&resolved.location());
        let (x, y, z) = resolved.direction().get_components();
        let along = Vector3::new(x, y, z);
        let extent = match &axis.reference {
            AxisRef::Face(reference) => {
                let face = self
                    .names
                    .resolve_single(reference)
                    .and_then(Shape::as_face)
                    .ok_or(AxisError::MissingFace)?;
                face.surface()
                    .as_plane()
                    .is_none()
                    .then(|| Shape::from_face(&face))
            }
            AxisRef::Edge(reference) => Some(
                self.names
                    .resolve_single(reference)
                    .ok_or(AxisError::MissingEdge)?
                    .clone(),
            ),
            _ => None,
        };
        let nearest = extent.and_then(|extent| {
            extent
                .vertices()
                .map(|v| (point3(&v.point()) - origin).dot(&along))
                .reduce(f64::min)
        });
        if let Some(nearest) = nearest {
            origin += along * nearest;
        }
        // The start rule of `docs/specs/coil.md`, which every saved coil depends on, frozen apart from its twin `snap::frame`.
        let reference = if along.x.abs() > 0.9 {
            Vector3::y()
        } else {
            Vector3::x()
        };
        let out = (reference - along * reference.dot(&along)).normalize();
        Ok(CoilAxis { origin, along, out })
    }

    /// Records the drag handles of the previewed coil.
    fn preview_coil(&mut self, step: Uuid, coil: &Coil, line: &CoilAxis, center: &Point3<f64>) {
        if self.preview_step != Some(step) {
            return;
        }
        let at = |p: &Point3<f64>| [p.x, p.y, p.z];
        let vector = |v: Vector3<f64>| [v.x, v.y, v.z];
        self.preview.handle = Some(HandleAnchor::Arrow {
            origin: at(&line.origin),
            direction: vector(line.out * 0.5),
        });
        let rise = match coil.size {
            CoilSize::Pitch { .. } => Number::Pitch,
            CoilSize::Height { .. } => Number::Height,
        };
        self.preview.number_handles = vec![
            (
                rise,
                HandleAnchor::Arrow {
                    origin: at(center),
                    direction: vector(line.along),
                },
            ),
            (
                Number::SectionSize,
                HandleAnchor::Arrow {
                    origin: at(center),
                    direction: vector(line.out * 0.5),
                },
            ),
        ];
    }
}

/// The section around `center` in the plane through the axis, with each edge and the side it is named by.
fn section(coil: &Coil, center: &Point3<f64>, line: &CoilAxis) -> Option<(Face, Vec<(Edge, u8)>)> {
    let half = coil.section_size / 2.0;
    let edges: Vec<Edge> = match coil.section {
        CoilSection::Circle => {
            let normal = kernel_direction(&line.out.cross(&line.along)).ok()?;
            // The seam away from the axis, since a shaft of the coil's diameter cuts the section through its points along the axis.
            let seam = kernel_point(&(center + line.out * half));
            vec![Edge::circle_from(&kernel_point(center), &normal, &seam)?]
        }
        CoilSection::Square => {
            let corner = |out: f64, along: f64| {
                kernel_point(&(center + line.out * (out * half) + line.along * (along * half)))
            };
            let corners = [
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
                corner(-1.0, -1.0),
            ];
            (0..4)
                .map(|i| Edge::line(&corners[i], &corners[(i + 1) % 4]).ok())
                .collect::<Option<_>>()?
        }
    };
    let wire: Vec<&dyn occara::shape::AddableToWire> = edges
        .iter()
        .map(|edge| edge as &dyn occara::shape::AddableToWire)
        .collect();
    let face = Face::from_wires(&Wire::new(&wire).ok()?, &[]).ok()?;
    // The face's own edges, since the pipe's history knows only those.
    let sides = Shape::from_face(&face)
        .edges()
        .map(|edge| {
            let middle = edge.centroid().map_or(*center, |p| point3(&p)) - center;
            let (out, along) = (middle.dot(&line.out), middle.dot(&line.along));
            // Away from the axis, toward its start, toward the axis, toward its end.
            let side = if coil.section == CoilSection::Circle {
                0
            } else if out.abs() >= along.abs() {
                if out >= 0.0 {
                    0
                } else {
                    2
                }
            } else if along < 0.0 {
                1
            } else {
                3
            };
            (edge, side)
        })
        .collect();
    Some((face, sides))
}
