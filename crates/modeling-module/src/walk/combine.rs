use super::join::{join, Join};
use super::{
    compound_of, grow, overlaps, sound_boolean, touches, unify_same_domain, FuseError, Shared,
    WalkState, SHARED_TOLERANCE,
};
use crate::body::{Body, Heir};
use crate::operation::combine::{Combine, CombineMode};
use crate::operation::extrude::ADDS_NOTHING;
use crate::step_error::{CombineError, StepWarning};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::{Compound, FaceVolumes, OperationError, Shape, ShapeOperation};
use std::rc::Rc;
use uuid::Uuid;

pub(super) fn boolean(
    mode: CombineMode,
    target: &Shape,
    tools: &[Shape],
    fuzzy: Option<f64>,
) -> Result<(ShapeOperation, Shape), OperationError> {
    let op = match (mode, fuzzy) {
        (CombineMode::Join, None) => target.fuse_all_op(tools),
        (CombineMode::Join, Some(fuzzy)) => target.fuse_all_fuzzy_op(tools, fuzzy),
        (CombineMode::Cut, None) => target.subtract_all_op(tools),
        (CombineMode::Cut, Some(fuzzy)) => target.subtract_all_fuzzy_op(tools, fuzzy),
        (CombineMode::Intersect, None) => target.intersect_all_op(tools),
        (CombineMode::Intersect, Some(fuzzy)) => target.intersect_all_fuzzy_op(tools, fuzzy),
    };
    let result = op.shape()?;
    Ok((op, result))
}

fn total(volumes: &FaceVolumes, shapes: &[Shape]) -> f64 {
    shapes.iter().map(|shape| volumes.volume(shape)).sum()
}

/// The volume a Combine should leave, from what its bodies share, `None` for an Intersect or when that can't
/// be made.
fn combined_volume(
    volumes: &FaceVolumes,
    mode: CombineMode,
    target: &Shape,
    tools: &[Shape],
) -> Option<f64> {
    let whole = volumes.volume(target);
    match mode {
        CombineMode::Join => {
            let mut joined = vec![target.clone()];
            tools.iter().try_fold(whole, |volume, tool| {
                let shared = Shared::measure(tool, &joined, None)?;
                joined.push(tool.clone());
                Some(volume + volumes.volume(tool) - shared)
            })
        }
        CombineMode::Cut => Some(whole - Shared::measure(target, tools, None)?),
        CombineMode::Intersect => None,
    }
}

impl WalkState<'_> {
    pub(super) fn apply_combine(&mut self, step: Uuid, c: &Combine) {
        let Some((target, tools)) = self.combined_bodies(step, c) else {
            return;
        };
        let (operands, copy_names) = if c.keep_tools {
            let Some(copies) = self.tool_copies(step, &tools) else {
                self.fail(step, CombineError::Boolean);
                return;
            };
            copies
        } else {
            (
                tools.iter().map(|tool| tool.shape.clone()).collect(),
                NameRegistry::default(),
            )
        };
        let others: Vec<Shape> = self
            .bodies
            .bodies()
            .into_iter()
            .filter(|body| {
                body.id != target.id && (c.keep_tools || tools.iter().all(|t| t.id != body.id))
            })
            .map(|body| body.shape)
            .collect();
        if c.mode == CombineMode::Join {
            self.join_bodies(step, c, (target, &tools), &operands, (copy_names, &others));
            return;
        }
        let mut names = self.names.clone();
        names.merge(copy_names);
        let beside: Vec<&Shape> = std::iter::once(&target.shape).chain(&others).collect();
        let Some(operands) = self.grown_tools(step, c, &tools, operands, &beside, &mut names)
        else {
            return;
        };
        let removes =
            c.mode != CombineMode::Cut || operands.iter().any(|tool| overlaps(&target.shape, tool));
        // Intersect keeps what the Target shares with every Tool, so it takes them one at a time.
        let groups: Vec<&[Shape]> = if c.mode == CombineMode::Intersect {
            operands.chunks(1).collect()
        } else {
            vec![&operands]
        };
        let mut combined = target.shape.clone();
        let mut pieces = Vec::new();
        let mut model = self.body.clone();
        for (i, group) in groups.iter().enumerate() {
            let combine = |fuzzy| boolean(c.mode, &combined, group, fuzzy);
            let inputs = [std::slice::from_ref(&combined), group].concat();
            let Ok(checked) = sound_boolean(combine, inputs, &self.volumes) else {
                self.fail(step, CombineError::Boolean);
                return;
            };
            let (op, result) = (checked.op, checked.result);
            pieces = result.solids();
            if c.mode == CombineMode::Intersect && total(&self.volumes, &pieces) <= 1e-9 {
                self.fail(step, intersect_error(&target.shape, &operands));
                return;
            }
            let mut builder = Compound::builder();
            for shape in pieces
                .iter()
                .chain(groups[i + 1..].iter().copied().flatten())
                .chain(&others)
            {
                builder.add(shape);
            }
            model = builder.build();
            names.apply_history(&op, &model);
            combined = result;
        }
        if c.mode == CombineMode::Cut {
            if pieces.is_empty() {
                self.fail(step, CombineError::RemovesTarget);
                return;
            }
            if !removes {
                self.warn(step, "This cut removes nothing.", false);
            }
        }
        self.preview_combine(step, c.mode, &target.shape, &operands, &combined);
        let beside = total(&self.volumes, &others) + total(&self.volumes, &pieces)
            - self.volumes.volume(&combined);
        self.take_combined(names, model, (c, target, &tools), &operands, beside);
    }

    /// Joins the `operands`, which are the tools or copies of them, into the target.
    fn join_bodies(
        &mut self,
        step: Uuid,
        c: &Combine,
        (target, tools): (Body, &[Body]),
        operands: &[Shape],
        (copy_names, others): (NameRegistry, &[Shape]),
    ) {
        // The order the tools were picked in must not matter.
        let bodies = self.bodies.bodies();
        let age = |tool: &Body| bodies.iter().position(|body| body.id == tool.id);
        let mut oldest_first: Vec<(&Body, &Shape)> = tools.iter().zip(operands).collect();
        oldest_first.sort_by_key(|(tool, _)| age(tool));
        let oldest_first: Vec<Shape> = oldest_first.into_iter().map(|(_, s)| s.clone()).collect();
        let joined = match join(&target.shape, operands, &oldest_first, &self.volumes) {
            Ok(joined) => joined,
            Err(error) => {
                let error = match error {
                    FuseError::Kernel => CombineError::Boolean,
                    FuseError::LineContact => CombineError::LineContact,
                };
                self.fail(step, error);
                return;
            }
        };
        let Join {
            steps,
            stepped_aside,
        } = joined;
        let mut names = self.names.clone();
        names.merge(copy_names);
        let mut pieces = Vec::new();
        let mut apart = false;
        let mut dropped = 0.0;
        let mut model = self.body.clone();
        let last = steps.len() - 1;
        for (i, (op, solids)) in steps.into_iter().enumerate() {
            pieces = solids;
            if i == last {
                apart = pieces.len() > 1;
                if c.keep_tools {
                    let made = total(&self.volumes, &pieces);
                    // A copy that fused with nothing would lie on its kept tool.
                    pieces.retain(|piece| {
                        touches(piece, &target.shape)
                            && (!stepped_aside || overlaps(piece, &target.shape))
                    });
                    dropped = made - total(&self.volumes, &pieces);
                }
            }
            model = compound_of(&[pieces.as_slice(), others].concat());
            names.apply_history(&op, &model);
        }
        let tools_volume = total(&self.volumes, operands);
        let added = total(&self.volumes, &pieces) - self.volume_of(&target.shape);
        let message = if stepped_aside {
            Some("The bodies touch only along a line, so they aren't joined there. Move one into the other.")
        } else if apart {
            Some("One of the other bodies doesn't touch the body to keep, so it stays a separate part.")
        } else if added <= tools_volume * 1e-6 {
            Some(ADDS_NOTHING)
        } else {
            None
        };
        if let Some(message) = message {
            self.warn(step, message, message == ADDS_NOTHING);
        }
        self.preview_combine(step, c.mode, &target.shape, operands, &model);
        let beside = total(&self.volumes, others) - dropped;
        self.take_combined(names, model, (c, target, tools), operands, beside);
    }

    /// Makes `model` the bodies, with the faces the Combine left side by side merged.
    /// `beside` is the volume `model` has besides what the Combine makes of the target and the `operands`.
    fn take_combined(
        &mut self,
        names: NameRegistry,
        model: Shape,
        (c, target, tools): (&Combine, Body, &[Body]),
        operands: &[Shape],
        beside: f64,
    ) {
        self.names = names;
        let before = self.body.clone();
        let volumes = Rc::clone(&self.volumes);
        let agrees = |volume: f64| {
            combined_volume(&volumes, c.mode, &target.shape, operands).is_some_and(|right| {
                (volume - beside - right).abs() <= total(&volumes, operands) * SHARED_TOLERANCE
            })
        };
        self.body = unify_same_domain(&mut self.names, model, &before, &volumes, agrees);
        self.drop_used_up_gears(c, &target, tools);
        self.heir = Some(heir(c, target, tools));
    }

    /// Drops the gears of `tools` that `c` cut away or intersected with, whose faces keep their
    /// names around the hole they left.
    fn drop_used_up_gears(&mut self, c: &Combine, target: &Body, tools: &[Body]) {
        if c.mode == CombineMode::Join || c.keep_tools {
            return;
        }
        let used_up = |step| tools.iter().any(|tool| tool.has_gear(step));
        self.gears
            .retain(|gear| target.has_gear(gear.step) || !used_up(gear.step));
    }

    /// The target and the distinct tools of `c` other than it, failing `step` when one is gone.
    fn combined_bodies(&mut self, step: Uuid, c: &Combine) -> Option<(Body, Vec<Body>)> {
        let target_id = c.target.as_ref()?;
        if c.tools.is_empty() {
            return None;
        }
        let Some(target) = self.bodies.body(target_id).cloned() else {
            self.fail(step, CombineError::MissingTarget);
            return None;
        };
        if self.lose_bodies(step, &c.tools) {
            self.fail(step, CombineError::MissingTool);
            return None;
        }
        let mut tools: Vec<Body> = Vec::new();
        for tool in c.tools.iter().filter_map(|id| self.bodies.body(id)) {
            if tool.id != target.id && !tools.iter().any(|t| t.id == tool.id) {
                tools.push(tool.clone());
            }
        }
        (!tools.is_empty()).then_some((target, tools))
    }

    /// `operands`, what `tools` cut with, grown by the gap of `c`. Their `names` move to the grown ones, those of
    /// `beside` stay.
    fn grown_tools(
        &mut self,
        step: Uuid,
        c: &Combine,
        tools: &[Body],
        operands: Vec<Shape>,
        beside: &[&Shape],
        names: &mut NameRegistry,
    ) -> Option<Vec<Shape>> {
        let gap = c.growth();
        if gap == 0.0 {
            return Some(operands);
        }
        let mut grown = Vec::new();
        let mut growths = Vec::new();
        for (tool, operand) in tools.iter().zip(&operands) {
            let (growth, shape) = match grow::grown(operand, gap, self.sources, grow::Limit::FULL) {
                Ok(grown) => grown,
                Err(ungrown) => {
                    let error = self.growth_error(tool, gap, &ungrown);
                    self.fail(step, error);
                    return None;
                }
            };
            grown.push(shape);
            growths.push(growth);
        }
        // A growth drops the names of what the model lacks, so the tools still to grow are in it too.
        let mut builder = Compound::builder();
        for shape in beside.iter().copied().chain(&operands).chain(&grown) {
            builder.add(shape);
        }
        let model = builder.build();
        for growth in &growths {
            names.apply_history(growth, &model);
        }
        Some(grown)
    }

    pub(super) fn warn(&mut self, step: Uuid, message: &str, only_here: bool) {
        self.warnings.push(StepWarning {
            step,
            message: message.into(),
            accept: vec![],
            pick_again: None,
            only_here,
        });
    }

    /// Copies of `tools` with their faces, edges and vertices named as copies of the tools' own.
    fn tool_copies(&self, step: Uuid, tools: &[Body]) -> Option<(Vec<Shape>, NameRegistry)> {
        let mut names = NameRegistry::default();
        let mut copies = Vec::new();
        for tool in tools {
            let op = tool.shape.copy_op();
            copies.push(op.shape().ok()?);
            let subshapes = tool
                .shape
                .faces()
                .map(|f| (SubshapeKind::Face, Shape::from_face(&f)))
                .chain(
                    tool.shape
                        .edges()
                        .map(|e| (SubshapeKind::Edge, Shape::from_edge(&e))),
                )
                .chain(
                    tool.shape
                        .vertices()
                        .map(|v| (SubshapeKind::Vertex, Shape::from_vertex(&v))),
                );
            for (kind, sub) in subshapes {
                let (Some(parent), Some(copy)) = (self.names.name_of(&sub), op.image(&sub)) else {
                    continue;
                };
                names.insert(
                    TopoName {
                        step,
                        kind,
                        tag: NameTag::CombineTool,
                        parents: vec![parent.clone()],
                    },
                    copy,
                );
            }
        }
        Some((copies, names))
    }

    /// Records what the previewed Combine adds to and removes from `target`, which became `result`.
    fn preview_combine(
        &mut self,
        step: Uuid,
        mode: CombineMode,
        target: &Shape,
        tools: &[Shape],
        result: &Shape,
    ) {
        if self.preview_step != Some(step) || self.handle_drag {
            return;
        }
        let solid = |shape: Option<Shape>| shape.filter(|s| s.volume() > 1e-9);
        match mode {
            CombineMode::Join => {
                for tool in tools {
                    if let Some(added) = solid(tool.subtract_op(target).shape().ok()) {
                        self.preview.added.push(added);
                    }
                }
            }
            CombineMode::Cut => {
                if let Some(removed) = solid(target.intersect_all_op(tools).shape().ok()) {
                    self.preview.removed.push(removed);
                }
            }
            CombineMode::Intersect => {
                if let Some(removed) = solid(target.subtract_op(result).shape().ok()) {
                    self.preview.removed.push(removed);
                }
            }
        }
    }
}

/// The body whose identity the result of `c` takes.
fn heir(c: &Combine, target: Body, tools: &[Body]) -> Heir {
    // Every piece a Cut or Intersect leaves lies inside the Target, also one without its faces.
    if c.mode == CombineMode::Join {
        return Heir::Sharing(target.id);
    }
    let consumed = if c.keep_tools {
        Vec::new()
    } else {
        tools.iter().map(|tool| tool.id.clone()).collect()
    };
    Heir::Every {
        id: target.id,
        consumed,
    }
}

/// Why an Intersect of `target` with `tools` leaves nothing.
fn intersect_error(target: &Shape, tools: &[Shape]) -> CombineError {
    if tools.iter().all(|tool| overlaps(target, tool)) {
        CombineError::NoCommonPart
    } else {
        CombineError::NothingLeft
    }
}
