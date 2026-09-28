//! Draft lifecycle of steps edited in their dialog: open, edit, accept, cancel.

use crate::App;
use modeling_module::operation::{
    extrude::ExtrudeExtent,
    fillet::FilletTarget,
    sketch::{Point2D, Sketch, SketchEntity},
    ModelingOperation,
};
use modeling_module::persistent_data::{ModelingTransaction, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionChange};
use modeling_module::topo::name::TopoRef;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;

/// Step kinds whose dialog edits a draft instead of committing each change.
pub const fn uses_draft(operation: &ModelingOperation) -> bool {
    matches!(
        operation,
        ModelingOperation::Extrude(_) | ModelingOperation::Fillet(_)
    )
}

pub fn record_edit(
    data: &project::DataView<modeling_module::ModelingModule>,
    cb: &mut project::ChangeBuilder,
    to_draft: bool,
    tx: ModelingTransaction,
) {
    if to_draft {
        data.apply_session(SessionChange::EditDraft(tx), cb);
    } else {
        data.apply_persistent(tx, cb);
    }
}

impl App {
    pub(crate) fn draft(&self) -> Option<Draft> {
        self.session().draft
    }

    pub(crate) fn drafting(&self, step_id: Uuid) -> bool {
        self.draft().is_some_and(|d| d.step.id == step_id)
    }

    /// The step as this session sees it: the draft version while drafting.
    pub(crate) fn step(&self, step_id: Uuid) -> Option<Step> {
        if let Some(draft) = self.draft().filter(|d| d.step.id == step_id) {
            return Some(draft.step);
        }
        self.steps().into_iter().find(|s| s.id == step_id)
    }

    /// Sends a per-step edit to the draft when it targets the draft, otherwise commits it.
    pub(crate) fn edit_step(&mut self, step_id: Uuid, tx: ModelingTransaction) {
        let to_draft = self.drafting(step_id);
        self.commit(|data, cb| record_edit(data, cb, to_draft, tx));
    }

    pub(crate) fn open_draft(&mut self, draft: Draft) {
        self.value_input = draft_value(&draft.step.operation)
            .map(format_length)
            .unwrap_or_default();
        self.value_edited = false;
        self.rename_draft.clone_from(&draft.step.name);
        self.selected_step = Some(draft.step.id);
        self.pending_step = None;
        self.commit_session(SessionChange::OpenDraft(draft));
    }

    /// Opens a new step's dialog, starting on the pick each kind needs first.
    pub(crate) fn add_draft_step(
        &mut self,
        mut operation: ModelingOperation,
        id: Uuid,
        name: String,
        before: Option<Uuid>,
        edge_target: Option<Vec<TopoRef>>,
    ) {
        let last_sketch = self
            .steps()
            .into_iter()
            .rev()
            .find_map(|s| match s.operation {
                ModelingOperation::Sketch(sketch) => Some((s.id, sketch)),
                _ => None,
            });
        let preselected = edge_target.is_some();
        match &mut operation {
            ModelingOperation::Extrude(extrude) => {
                if let Some((sketch_id, sketch)) = &last_sketch {
                    extrude.sketch_id = *sketch_id;
                    extrude.extent = ExtrudeExtent::Blind {
                        depth: default_depth(sketch),
                    };
                }
            }
            ModelingOperation::Fillet(fillet) => {
                fillet.radius = DEFAULT_RADIUS;
                if let Some(refs) = edge_target {
                    fillet.radius = default_radius(&refs);
                    fillet.target = FilletTarget::Edges(refs);
                }
            }
            _ => {}
        }
        let extrude = matches!(operation, ModelingOperation::Extrude(_));
        self.open_draft(Draft {
            step: Step {
                id,
                name,
                operation,
            },
            origin: DraftOrigin::New { before },
            preview: true,
        });
        if preselected {
            self.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| s.selected.clear());
        }
        if extrude {
            if let Some((sketch_id, _)) = last_sketch {
                self.start_region_pick(id, sketch_id);
            }
        } else if !preselected {
            self.start_edge_pick(id);
        }
    }

    pub(crate) fn open_edit_draft(&mut self, step: Step) {
        // Editing a step from sketch mode walks the whole tree again.
        if self.session().active_sketch.is_some() {
            self.commit_session(SessionChange::LeaveSketch);
        }
        self.open_draft(Draft {
            step,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
        });
    }

    /// Commits the draft as one change batch and closes its dialog.
    pub(crate) fn accept_draft(&mut self) {
        self.finish_stale_pick();
        let Some(draft) = self.draft() else {
            return;
        };
        let committed = self.steps().into_iter().find(|s| s.id == draft.step.id);
        let (transactions, session) = draft.accept(committed.as_ref(), self.session().rollback);
        self.commit(|data, cb| {
            for tx in transactions {
                data.apply_persistent(tx, cb);
            }
            for change in session {
                data.apply_session(change, cb);
            }
        });
        self.selected_step = None;
    }

    /// Drops the draft without touching the model or its history.
    pub(crate) fn cancel_draft(&mut self) {
        self.cancel_pick();
        self.commit_session(SessionChange::CloseDraft);
        self.selected_step = None;
    }

    /// Applies the value field to the drafted depth or radius when it changed.
    pub(crate) fn apply_draft_value(&mut self) {
        let Some(draft) = self.draft() else {
            return;
        };
        let Some(value) = crate::dialogs::parse_length(&self.value_input) else {
            return;
        };
        if draft_value(&draft.step.operation) == Some(value) {
            return;
        }
        let step_id = draft.step.id;
        let tx = match &draft.step.operation {
            ModelingOperation::Extrude(e) if value.abs() > 0.0 => {
                ModelingTransaction::EditExtrude {
                    step_id,
                    change: modeling_module::operation::extrude::ExtrudeChange::SetExtent(
                        if matches!(e.extent, ExtrudeExtent::Symmetric { .. }) {
                            ExtrudeExtent::Symmetric { depth: value }
                        } else {
                            ExtrudeExtent::Blind { depth: value }
                        },
                    ),
                }
            }
            ModelingOperation::Fillet(_) if value > 0.0 => ModelingTransaction::EditFillet {
                step_id,
                change: modeling_module::operation::fillet::FilletChange::SetRadius(value),
            },
            _ => return,
        };
        self.commit_session(SessionChange::EditDraft(tx));
    }
}

/// The length the value field edits for a drafted step.
pub const fn draft_value(operation: &ModelingOperation) -> Option<f64> {
    match operation {
        ModelingOperation::Extrude(e) => match e.extent {
            ExtrudeExtent::Blind { depth } | ExtrudeExtent::Symmetric { depth } => Some(depth),
            ExtrudeExtent::TwoSides { .. }
            | ExtrudeExtent::ThroughAll
            | ExtrudeExtent::UpToFace(_)
            | ExtrudeExtent::UpToNext => None,
        },
        ModelingOperation::Fillet(f) => Some(f.radius),
        _ => None,
    }
}

/// Fillet radius used until edges are picked.
pub const DEFAULT_RADIUS: f64 = 1.0;

/// Extrude depth used for sketches without profile geometry.
const DEFAULT_DEPTH: f64 = 10.0;

/// Half the larger extent of the sketch's profile geometry.
pub fn default_depth(sketch: &Sketch) -> f64 {
    let pos = |id: &Uuid| {
        sketch
            .points
            .iter()
            .find(|(p, _)| p == id)
            .map(|(_, p)| p.pos)
    };
    // Each entry is a circle around a point, radius zero for plain points.
    let mut extents: Vec<(Point2D, f64)> = vec![];
    for (id, entity) in &sketch.entities {
        if sketch.construction.contains(id) {
            continue;
        }
        match entity {
            SketchEntity::Line { start, end } => {
                extents.extend([start, end].into_iter().filter_map(pos).map(|p| (p, 0.0)));
            }
            SketchEntity::Circle { center, radius } => {
                extents.extend(pos(center).map(|c| (c, *radius)));
            }
            SketchEntity::Arc { center, start, .. } => {
                if let (Some(c), Some(s)) = (pos(center), pos(start)) {
                    extents.push((c, (s.x - c.x).hypot(s.y - c.y)));
                }
            }
            SketchEntity::ProjectedEdge { .. } => {}
        }
    }
    let (mut min, mut max) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for (p, r) in extents {
        for (axis, v) in [p.x, p.y].into_iter().enumerate() {
            min[axis] = min[axis].min(v - r);
            max[axis] = max[axis].max(v + r);
        }
    }
    let extent = (max[0] - min[0]).max(max[1] - min[1]);
    if extent.is_finite() && extent > 0.0 {
        round_nice(extent / 2.0)
    } else {
        DEFAULT_DEPTH
    }
}

/// A tenth of the shortest picked edge.
pub fn default_radius(edges: &[TopoRef]) -> f64 {
    let shortest = edges
        .iter()
        .map(|e| e.fingerprint.size)
        .filter(|size| *size > 0.0)
        .fold(f64::INFINITY, f64::min);
    if shortest.is_finite() {
        round_nice(shortest / 10.0)
    } else {
        DEFAULT_RADIUS
    }
}

/// A length in millimetres for a dialog field.
pub fn format_length(value: f64) -> String {
    format!("{} mm", (value * 1e4).round() / 1e4)
}

/// Rounds down to 1, 2 or 5 times a power of ten.
pub fn round_nice(value: f64) -> f64 {
    let magnitude = 10f64.powf(value.log10().floor());
    let mantissa = value / magnitude;
    let step = if mantissa >= 5.0 {
        5.0
    } else if mantissa >= 2.0 {
        2.0
    } else {
        1.0
    };
    step * magnitude
}
