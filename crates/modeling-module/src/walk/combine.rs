use super::{
    overlaps, sound_boolean, touches, unify_same_domain, Shared, WalkState, SHARED_TOLERANCE,
};
use crate::body::{Body, Heir};
use crate::operation::combine::{Combine, CombineMode};
use crate::step_error::{CombineError, StepWarning};
use crate::topo::name::{NameTag, SubshapeKind, TopoName};
use crate::topo::registry::NameRegistry;
use occara::shape::{Compound, FaceVolumes, OperationError, Shape, ShapeOperation};
use uuid::Uuid;

fn boolean(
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
        let removes =
            c.mode != CombineMode::Cut || operands.iter().any(|tool| overlaps(&target.shape, tool));
        // Intersect keeps what the Target shares with every Tool, so it takes them one at a time.
        let groups: Vec<&[Shape]> = if c.mode == CombineMode::Intersect {
            operands.chunks(1).collect()
        } else {
            vec![&operands]
        };
        let mut names = self.names.clone();
        names.merge(copy_names);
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
            if c.mode == CombineMode::Join && c.keep_tools {
                // A copy that fused with nothing would lie on its kept tool.
                pieces.retain(|piece| touches(piece, &target.shape));
            }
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
        match c.mode {
            CombineMode::Join => {
                let tools_volume = total(&self.volumes, &operands);
                let added = total(&self.volumes, &pieces) - self.volume_of(&target.shape);
                let message = if pieces.len() > 1 || combined.solids().len() > pieces.len() {
                    Some("One of the other bodies doesn't touch the body to keep, so it stays a separate part.")
                } else if added <= tools_volume * 1e-6 {
                    Some("This adds nothing.")
                } else {
                    None
                };
                if let Some(message) = message {
                    self.warn(step, message);
                }
            }
            CombineMode::Cut if pieces.is_empty() => {
                self.fail(step, CombineError::RemovesTarget);
                return;
            }
            CombineMode::Cut if !removes => self.warn(step, "This cut removes nothing."),
            CombineMode::Cut | CombineMode::Intersect => {}
        }
        self.preview_combine(step, c.mode, &target.shape, &operands, &combined);
        self.names = names;
        let before = self.body.clone();
        let agrees = |volume: f64| {
            let beside = total(&self.volumes, &others) + total(&self.volumes, &pieces)
                - self.volumes.volume(&combined);
            combined_volume(&self.volumes, c.mode, &target.shape, &operands).is_some_and(|right| {
                (volume - beside - right).abs()
                    <= total(&self.volumes, &operands) * SHARED_TOLERANCE
            })
        };
        self.body = unify_same_domain(&mut self.names, model, &before, &self.volumes, agrees);
        self.drop_used_up_gears(c, &target, &tools);
        self.heir = Some(heir(c, target, &tools));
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

    pub(super) fn warn(&mut self, step: Uuid, message: &str) {
        self.warnings.push(StepWarning {
            step,
            message: message.into(),
            accept: vec![],
            pick_again: None,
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
