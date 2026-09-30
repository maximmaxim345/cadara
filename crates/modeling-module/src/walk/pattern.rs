use super::{body_is_empty, WalkState};
use crate::built_model::StepError;
use crate::operation::pattern::Pattern;
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::geom::{self, Point, Vector};
use occara::shape::{Compound, Shape, ShapeHistory};
use uuid::Uuid;

/// What a pattern step adds and removes per copy.
struct PatternDeltas {
    add: Shape,
    sub: Shape,
    sub_mass: f64,
}

/// Measures of the body kept between pattern copies, `None` once stale.
#[derive(Default)]
struct BodyMeasure {
    mass: Option<f64>,
    solids: Option<usize>,
}

struct InstanceFit {
    cuts_fully: bool,
    touches: bool,
}

/// Whether a pattern copy lands on its original, as a mirror through the feature does.
fn coincides(copy: &Shape, original: &Shape) -> bool {
    match (copy.bounding_box(), original.bounding_box()) {
        (Some((a_min, a_max)), Some((b_min, b_max))) => {
            (0..3).all(|i| (a_min[i] - b_min[i]).abs() < 1e-6 && (a_max[i] - b_max[i]).abs() < 1e-6)
        }
        _ => false,
    }
}

impl WalkState<'_> {
    pub(super) fn apply_pattern(&mut self, step: Uuid, p: &Pattern) {
        if p.source_steps().is_empty() {
            return;
        }
        let mut indices: Vec<usize> = Vec::new();
        for id in p.source_steps() {
            let Some(i) = self.snapshots.iter().position(|(s, _)| s == id) else {
                self.fail(
                    step,
                    "A pattern source step does not exist before the pattern.",
                );
                return;
            };
            indices.push(i);
        }
        let first = *indices.iter().min().expect("sources checked non-empty");
        let last = *indices.iter().max().expect("sources checked non-empty");
        let before = if first == 0 {
            Compound::builder().build()
        } else {
            self.snapshots[first - 1].1.clone()
        };
        let after = self.snapshots[last].1.clone();
        // Material the source range added and removed.
        let empty = || Compound::builder().build();
        let delta_add = if body_is_empty(&before) {
            after.clone()
        } else {
            let op = after.subtract_op(&before);
            let Ok(delta) = op.shape() else {
                self.fail(step, "The pattern delta boolean failed in the kernel.");
                return;
            };
            delta
        };
        let delta_sub = if body_is_empty(&before) || body_is_empty(&after) {
            empty()
        } else {
            let op = before.subtract_op(&after);
            let Ok(delta) = op.shape() else {
                self.fail(step, "The pattern delta boolean failed in the kernel.");
                return;
            };
            delta
        };
        if body_is_empty(&delta_add) && body_is_empty(&delta_sub) {
            self.fail(step, "The pattern source steps changed no material.");
            return;
        }
        let Some(transforms) = self.pattern_transforms(step, p) else {
            return;
        };
        let deltas = PatternDeltas {
            sub_mass: delta_sub.mass(),
            add: delta_add,
            sub: delta_sub,
        };
        let mut body = BodyMeasure::default();
        let (mut short_cuts, mut loose_joins) = (Vec::new(), Vec::new());
        for (offset, transformation) in transforms.iter().enumerate() {
            let index = u32::try_from(offset).unwrap_or(u32::MAX).saturating_add(1);
            let Some(fit) =
                self.apply_pattern_instance(step, index, transformation, &deltas, &mut body)
            else {
                return;
            };
            if !fit.cuts_fully {
                short_cuts.push((index + 1).to_string());
            }
            if !fit.touches {
                loose_joins.push((index + 1).to_string());
            }
        }
        let plural = |list: &[String]| list.len() > 1;
        if !short_cuts.is_empty() {
            let verb = if plural(&short_cuts) { "cut" } else { "cuts" };
            self.warn_instances(step, &short_cuts, &format!("{verb} less than the original"));
        }
        if !loose_joins.is_empty() {
            let verb = if plural(&loose_joins) {
                "don't"
            } else {
                "doesn't"
            };
            self.warn_instances(step, &loose_joins, &format!("{verb} touch the body"));
        }
    }

    fn warn_instances(&mut self, step: Uuid, instances: &[String], what: &str) {
        let noun = if instances.len() > 1 {
            "Instances"
        } else {
            "Instance"
        };
        self.warnings.push(StepError {
            step,
            message: format!("{noun} {} {what}.", instances.join(", ")),
        });
    }

    /// Applies one transformed copy of the pattern deltas to the body,
    /// `None` when a kernel boolean failed.
    fn apply_pattern_instance(
        &mut self,
        step: Uuid,
        index: u32,
        transformation: &geom::Transformation,
        deltas: &PatternDeltas,
        body: &mut BodyMeasure,
    ) -> Option<InstanceFit> {
        let mut fit = InstanceFit {
            cuts_fully: true,
            touches: true,
        };
        for (delta, subtract) in [(&deltas.add, false), (&deltas.sub, true)] {
            if body_is_empty(delta) {
                continue;
            }
            let op = delta.transform_op(transformation);
            let Ok(copy) = op.shape() else {
                self.fail(step, "The pattern transform failed in the kernel.");
                return None;
            };
            if coincides(&copy, delta) {
                continue;
            }
            // Copied faces inherit their source subshape's name as parent.
            let mut names = NameRegistry::default();
            for face in delta.faces() {
                let sub = Shape::from_face(&face);
                let Some(source) = self.names.name_of(&sub).cloned() else {
                    continue;
                };
                for moved in op.modified(&sub) {
                    names.insert(
                        TopoName {
                            step,
                            kind: SubshapeKind::Face,
                            tag: NameTag::PatternInstance { index },
                            parents: vec![source.clone()],
                        },
                        moved,
                    );
                }
            }
            if subtract {
                if body_is_empty(&self.body) {
                    continue;
                }
                let bop = self.body.subtract_op(&copy);
                let Ok(result) = bop.shape() else {
                    self.fail(step, "The pattern boolean failed in the kernel.");
                    return None;
                };
                self.preview_cuts(step, &copy);
                let before = body.mass.unwrap_or_else(|| self.body.mass());
                let after = result.mass();
                fit.cuts_fully &= before - after >= deltas.sub_mass * (1.0 - 1e-3);
                *body = BodyMeasure {
                    mass: Some(after),
                    solids: None,
                };
                self.names.merge(names);
                self.names.apply_operation(&bop, step, &result);
                self.body = result;
            } else if body_is_empty(&self.body) {
                if self.preview_adds(step, &copy) {
                    continue;
                }
                self.names.merge(names);
                self.names.name_unclaimed_diagnostics(step, &copy);
                self.body = copy;
                *body = BodyMeasure::default();
            } else {
                let bop = self.body.fuse_op(&copy);
                let Ok(result) = bop.shape() else {
                    self.fail(step, "The pattern boolean failed in the kernel.");
                    return None;
                };
                let before = body.solids.unwrap_or_else(|| self.body.solids().len());
                let after = result.solids().len();
                fit.touches &= after <= before;
                if self.preview_adds(step, &copy) {
                    continue;
                }
                *body = BodyMeasure {
                    mass: None,
                    solids: Some(after),
                };
                self.names.merge(names);
                self.names.apply_operation(&bop, step, &result);
                self.body = result;
            }
        }
        Some(fit)
    }

    /// Instance transforms of a pattern, without the identity instance.
    fn pattern_transforms(&mut self, step: Uuid, p: &Pattern) -> Option<Vec<geom::Transformation>> {
        match p {
            Pattern::Mirror { plane, .. } => match self.resolve_sketch_plane(plane) {
                Ok(frame) => {
                    let origin = Point::new(frame.origin[0], frame.origin[1], frame.origin[2]);
                    let normal = frame.normal_dir();
                    let mirror_plane = origin.plane_axis_with(&normal);
                    Some(vec![geom::Transformation::plane_mirror(&mirror_plane)])
                }
                Err(message) => {
                    self.fail(step, &message);
                    None
                }
            },
            Pattern::Linear {
                direction,
                along,
                flip,
                count,
                spacing,
                ..
            } => {
                if *count < 2 {
                    self.fail(step, "Pattern count must be at least two.");
                    return None;
                }
                let direction = match along.as_ref().map(|a| self.resolve_axis(a)) {
                    None => *direction,
                    Some(Ok(axis)) => {
                        let (x, y, z) = axis.direction().get_components();
                        let side = if *flip { -1.0 } else { 1.0 };
                        [x * side, y * side, z * side]
                    }
                    Some(Err(message)) => {
                        self.fail(step, &message);
                        return None;
                    }
                };
                let length = direction[0]
                    .mul_add(
                        direction[0],
                        direction[1].mul_add(direction[1], direction[2] * direction[2]),
                    )
                    .sqrt();
                if length <= 1e-12 {
                    self.fail(step, "The pattern direction is degenerate.");
                    return None;
                }
                Some(
                    (1..*count)
                        .map(|i| {
                            let d = f64::from(i) * spacing / length;
                            geom::Transformation::translation(&Vector::new(
                                direction[0] * d,
                                direction[1] * d,
                                direction[2] * d,
                            ))
                        })
                        .collect(),
                )
            }
            Pattern::Circular {
                axis, count, angle, ..
            } => {
                if *count < 2 {
                    self.fail(step, "Pattern count must be at least two.");
                    return None;
                }
                let axis = match self.resolve_axis(axis) {
                    Ok(axis) => axis,
                    Err(message) => {
                        self.fail(step, &message);
                        return None;
                    }
                };
                let per_instance = angle / f64::from(*count);
                Some(
                    (1..*count)
                        .map(|i| geom::Transformation::rotation(&axis, per_instance * f64::from(i)))
                        .collect(),
                )
            }
        }
    }
}
