use super::extrude::RegionTools;
use super::naming::{boundary_name, cap_name};
use super::revolve::{range_along, SIDE_TOLERANCE};
use super::{kernel_direction, kernel_point, point3, WalkState};
use crate::built_model::HandleAnchor;
use crate::number::Number;
use crate::operation::coil::{Coil, CoilSection, CoilSize, MAX_TURNS};
use crate::operation::pattern::{Axis, AxisRef};
use crate::operation::sketch::SketchRegion;
use crate::step_error::{AxisError, CoilError, ProfileError, ProfileFeature, WalkError};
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
        if coil.revolutions > MAX_TURNS {
            self.fail(step, CoilError::TooManyTurns);
            return;
        }
        if coil.section == CoilSection::Sketch {
            self.apply_profile_coil(step, coil, &line);
            return;
        }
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

    /// Sweeps the picked regions of the coil's sketch along the helix, each from where it is drawn.
    fn apply_profile_coil(&mut self, step: Uuid, coil: &Coil, line: &CoilAxis) {
        // A coil without a profile yet builds nothing.
        let Some(profile) = &coil.profile else {
            return;
        };
        self.apply_region_feature(
            step,
            ProfileFeature::Coil,
            profile.sketch_id,
            &profile.regions,
            (coil.mode, None),
            |state, frame, selected| -> Result<RegionTools, WalkError> {
                let on_plane = |v: f64| v.abs() <= SIDE_TOLERANCE;
                if !on_plane(line.along.dot(&frame.normal))
                    || !on_plane((line.origin - frame.origin).dot(&frame.normal))
                {
                    return Err(CoilError::AxisOutOfPlane.into());
                }
                let across = frame.normal.cross(&line.along).normalize();
                let (near, far) = selected
                    .iter()
                    .map(|region| range_along(region, &line.origin, &across))
                    .fold(
                        (f64::INFINITY, f64::NEG_INFINITY),
                        |(lo, hi), (min, max)| (lo.min(min), hi.max(max)),
                    );
                if near < -SIDE_TOLERANCE && far > SIDE_TOLERANCE {
                    return Err(ProfileError::CrossesAxis.into());
                }
                if near.abs() <= SIDE_TOLERANCE || far.abs() <= SIDE_TOLERANCE {
                    return Err(CoilError::ProfileReachesAxis.into());
                }
                let out = if far > 0.0 { across } else { -across };
                let (low, high) = selected
                    .iter()
                    .map(|region| range_along(region, &line.origin, &line.along))
                    .fold(
                        (f64::INFINITY, f64::NEG_INFINITY),
                        |(lo, hi), (min, max)| (lo.min(min), hi.max(max)),
                    );
                let pitch = coil.pitch();
                if pitch <= high - low {
                    return Err(match coil.size {
                        CoilSize::Pitch { .. } => CoilError::ProfileTurnsOverlap,
                        CoilSize::Height { .. } => CoilError::ProfileTurnsOverlapByHeight,
                    }
                    .into());
                }
                if let Some(center) = selected[0].face.centroid() {
                    state.preview_profile_coil(step, coil, line, &point3(&center));
                }
                let parts = selected
                    .iter()
                    .map(|region| profile_coil(region, step, coil, line))
                    .collect::<Option<Vec<_>>>()
                    .ok_or(CoilError::Kernel)?;
                let faces: Vec<&Face> = selected.iter().map(|region| &region.face).collect();
                let bounds = (
                    [near.abs().min(far.abs()), low],
                    [near.abs().max(far.abs()), high],
                );
                let helix = Helix {
                    origin: line.origin,
                    along: line.along,
                    out,
                    pitch,
                    revolutions: coil.revolutions,
                };
                Ok(RegionTools {
                    parts,
                    samples: Some(helix.samples(&faces, bounds, 384)),
                })
            },
        );
    }

    /// Records the rise handle of the previewed coil at the profile's `center`.
    fn preview_profile_coil(
        &mut self,
        step: Uuid,
        coil: &Coil,
        line: &CoilAxis,
        center: &Point3<f64>,
    ) {
        if self.preview_step != Some(step) {
            return;
        }
        let rise = match coil.size {
            CoilSize::Pitch { .. } => Number::Pitch,
            CoilSize::Height { .. } => Number::Height,
        };
        self.preview.number_handles = vec![(
            rise,
            HandleAnchor::Arrow {
                origin: [center.x, center.y, center.z],
                direction: [line.along.x, line.along.y, line.along.z],
            },
        )];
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
                    .resolve_nearest(reference)
                    .and_then(Shape::as_face)
                    .ok_or(AxisError::MissingFace)?;
                face.surface()
                    .as_plane()
                    .is_none()
                    .then(|| Shape::from_face(&face))
            }
            AxisRef::Edge(reference) => Some(
                self.names
                    .resolve_axis_edge(reference)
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
        CoilSection::Sketch => return None,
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

/// The helical motion a profile coil sweeps its regions by.
struct Helix {
    origin: Point3<f64>,
    along: Vector3<f64>,
    /// Across the axis in the profile's plane, toward the profile.
    out: Vector3<f64>,
    pitch: f64,
    revolutions: f64,
}

impl Helix {
    /// Up to `count` points spread evenly through the coil of `faces`, each with its weight in the coil's volume.
    /// `bounds` holds the lowest and highest distance of the faces from the axis and along it.
    fn samples(
        &self,
        faces: &[&Face],
        bounds: ([f64; 2], [f64; 2]),
        count: usize,
    ) -> Vec<([f64; 3], f64)> {
        // The steps of a low discrepancy sequence that spreads points evenly through three dimensions.
        const STEPS: [f64; 3] = [
            0.819_172_513_396_164_4,
            0.671_043_606_703_789,
            0.549_700_477_901_970_1,
        ];
        let ([near, low], [far, high]) = bounds;
        let side = self.along.cross(&self.out);
        let mut samples = Vec::with_capacity(count);
        for n in 1..=count * 16 {
            if samples.len() == count {
                break;
            }
            #[allow(clippy::cast_precision_loss)]
            let [turns, away, up] = STEPS.map(|step| (n as f64).mul_add(step, 0.5).fract());
            let radius = away.mul_add(far - near, near);
            let rise = up.mul_add(high - low, low);
            let drawn = self.origin + self.out * radius + self.along * rise;
            if !faces
                .iter()
                .any(|face| face.contains_point(&kernel_point(&drawn)))
            {
                continue;
            }
            let turns = turns * self.revolutions;
            let (sin, cos) = (turns * std::f64::consts::TAU).sin_cos();
            let point = self.origin
                + self.along * self.pitch.mul_add(turns, rise)
                + (self.out * cos + side * sin) * radius;
            // A helical sweep stands for volume in proportion to the distance from its axis.
            samples.push(([point.x, point.y, point.z], radius));
        }
        samples
    }
}

/// The coil of one region, starting at the region as drawn, with its faces named by profile fragment and turn.
fn profile_coil(
    region: &SketchRegion,
    step: Uuid,
    coil: &Coil,
    line: &CoilAxis,
) -> Option<(Shape, NameRegistry)> {
    let center = point3(&region.face.centroid()?);
    let rise = (center - line.origin).dot(&line.along);
    let base = line.origin + line.along * rise;
    let radial = center - base;
    let radius = radial.norm();
    let along = kernel_direction(&line.along).ok()?;
    let out = kernel_direction(&(radial / radius)).ok()?;
    let axis = geom::Axis::new(&kernel_point(&base), &along);
    let pipe = PipeShell::coil(
        &region.face,
        &axis,
        &out,
        radius,
        coil.pitch(),
        coil.revolutions,
    );
    let solid = pipe.shape().ok()?;
    let mut names = NameRegistry::default();
    for boundary in &region.boundary_edges {
        let faces = pipe
            .generated(&Shape::from_edge(&boundary.edge))
            .into_iter()
            .filter(|face| face.as_face().is_some());
        for (turn, face) in (0..).zip(faces) {
            let name = boundary_name(boundary, |boundary| TopoName {
                step,
                kind: SubshapeKind::Face,
                tag: NameTag::CoilProfileSide { boundary, turn },
                parents: vec![],
            });
            names.insert(name, face);
        }
    }
    for (cap, side) in [
        (pipe.first_shape(), CapSide::Start),
        (pipe.last_shape(), CapSide::End),
    ] {
        if let Some(cap) = cap {
            names.insert(cap_name(step, region, side), cap);
        }
    }
    Some((solid, names))
}
