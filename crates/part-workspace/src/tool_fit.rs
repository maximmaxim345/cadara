//! How the document and the selection fit each model tool, judged from the tool's pick fields.

use crate::{PartWorkspace, ViewCx};

use crate::selection::{PickField, PickSnapshot, Preselection};
use crate::step_kind::{step_kind, StepKind};
use crate::suggestions::Preset;
use crate::toolbar::{words, CREATE_TOOLS};
use modeling_module::body::BodyId;
use modeling_module::operation::reference_image::ReferenceImage;
use modeling_module::operation::sketch::SketchPlane;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::BuiltModel;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::sync::Weak;

/// How the document and the selection fit a tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolFit {
    /// The selection fills every input the tool needs, leaving out `dropped`.
    Complete { dropped: Option<String> },
    /// The tool opens with some inputs or none filled, leaving out `dropped`.
    Partial { dropped: Option<String> },
    /// The document lacks what the tool needs.
    Invalid(&'static str),
}

impl ToolFit {
    /// The tip of the tool's button: why it is greyed, or what of the selection it leaves out.
    pub fn tip(&self, kind: StepKind) -> Option<String> {
        match self {
            Self::Invalid(why) => Some((*why).into()),
            Self::Complete { dropped } | Self::Partial { dropped } => {
                dropped.as_ref().and_then(|dropped| drops(kind, dropped))
            }
        }
    }
}

/// What the tool of `kind` takes and that it leaves out `dropped`, `None` for one that takes no picks.
fn drops(kind: StepKind, dropped: &str) -> Option<String> {
    Some(match kind {
        StepKind::Sketch => words::tools_sketch_drops(dropped),
        StepKind::Extrude => words::tools_extrude_drops(dropped),
        StepKind::Revolve => words::tools_revolve_drops(dropped),
        StepKind::Sweep => words::tools_sweep_drops(dropped),
        StepKind::Loft => words::tools_loft_drops(dropped),
        StepKind::Coil => words::tools_coil_drops(dropped),
        StepKind::Gear => words::tools_gear_drops(dropped),
        StepKind::Rib => words::tools_rib_drops(dropped),
        StepKind::ContourFlange => words::tools_contour_flange_drops(dropped),
        StepKind::Flange => words::tools_flange_drops(dropped),
        StepKind::ConvertToSheet => words::tools_convert_to_sheet_drops(dropped),
        StepKind::Hole => words::tools_hole_drops(dropped),
        StepKind::Thread => words::tools_thread_drops(dropped),
        StepKind::Fillet => words::tools_fillet_drops(dropped),
        StepKind::Chamfer => words::tools_chamfer_drops(dropped),
        StepKind::Shell => words::tools_shell_drops(dropped),
        StepKind::Draft => words::tools_draft_drops(dropped),
        StepKind::Lid => words::tools_lid_drops(dropped),
        StepKind::Combine => words::tools_combine_drops(dropped),
        StepKind::Split => words::tools_split_drops(dropped),
        StepKind::Pattern => words::tools_pattern_drops(dropped),
        StepKind::Move => words::tools_move_drops(dropped),
        StepKind::Scale => words::tools_scale_drops(dropped),
        StepKind::Datum => words::tools_datum_drops(dropped),
        StepKind::Image => words::tools_image_drops(dropped),
        StepKind::DeleteFace => words::tools_delete_face_drops(dropped),
        StepKind::OffsetFace => words::tools_offset_face_drops(dropped),
        StepKind::MoveFace => words::tools_move_face_drops(dropped),
        StepKind::Thicken => words::tools_thicken_drops(dropped),
        StepKind::Import => return None,
    })
}

/// Whether a step of `kind` can make the first body of a part.
const fn makes_body(kind: StepKind) -> bool {
    match kind {
        StepKind::Extrude
        | StepKind::Revolve
        | StepKind::Sweep
        | StepKind::Loft
        | StepKind::Coil
        | StepKind::ContourFlange
        | StepKind::Gear
        | StepKind::Import => true,
        StepKind::Sketch
        | StepKind::Fillet
        | StepKind::Chamfer
        | StepKind::Shell
        | StepKind::Lid
        | StepKind::Pattern
        | StepKind::Move
        | StepKind::Combine
        | StepKind::Split
        | StepKind::Scale
        | StepKind::Datum
        | StepKind::Image
        | StepKind::Hole
        | StepKind::Rib
        | StepKind::Draft
        | StepKind::DeleteFace
        | StepKind::OffsetFace
        | StepKind::Thicken
        | StepKind::Flange
        | StepKind::ConvertToSheet
        | StepKind::Thread
        | StepKind::MoveFace => false,
    }
}

/// The fits computed for one document, selection and language, kept while none changes.
#[derive(Debug, Default)]
pub struct FitCache {
    view: Weak<project::ProjectView>,
    model: Option<Weak<BuiltModel>>,
    picks: Option<PickSnapshot>,
    body: Option<BodyId>,
    /// The language of the reasons in `fits`.
    language: Option<texts::Language>,
    fits: Vec<(StepKind, ToolFit)>,
}

impl PartWorkspace {
    /// How the shown document and the current selection fit each tool of the toolbar.
    pub(crate) fn tool_fits(&self, cx: &ViewCx<'_>) -> Vec<(StepKind, ToolFit)> {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        let picks = state.as_deref().map(crate::selection::pick_snapshot);
        let model = Self::shown_model(cx).map(|m| std::sync::Arc::downgrade(&m));
        let mut cache = self.tool_fits.borrow_mut();
        let current = cache.view.ptr_eq(&std::sync::Arc::downgrade(cx.view))
            && match (&cache.model, &model) {
                (Some(a), Some(b)) => a.ptr_eq(b),
                (None, None) => true,
                _ => false,
            }
            && cache.picks == picks
            && cache.body == self.body_selected
            && cache.language == Some(texts::language());
        if !current {
            let preselection = state
                .as_ref()
                .map_or_default(|s| Preselection::of(s, self.body_selected.clone()));
            *cache = FitCache {
                view: std::sync::Arc::downgrade(cx.view),
                model,
                picks,
                body: self.body_selected.clone(),
                language: Some(texts::language()),
                fits: CREATE_TOOLS
                    .into_iter()
                    .map(|kind| (kind, Self::judge(cx, kind, &preselection)))
                    .collect(),
            };
        }
        cache.fits.clone()
    }

    fn judge(cx: &ViewCx<'_>, kind: StepKind, preselection: &Preselection) -> ToolFit {
        Self::judge_with(cx, kind, preselection, None)
    }

    /// How the selection fits a new step of `kind` with `preset` applied.
    pub(crate) fn judge_with(
        cx: &ViewCx<'_>,
        kind: StepKind,
        preselection: &Preselection,
        preset: Option<&Preset>,
    ) -> ToolFit {
        if let Some(missing) = Self::missing(cx, kind) {
            return ToolFit::Invalid(missing);
        }
        let leaves_selection = matches!(kind, StepKind::Import);
        if leaves_selection || (preselection.no_picks() && preselection.body().is_none()) {
            return ToolFit::Partial { dropped: None };
        }
        let operation = match kind {
            StepKind::Sketch => {
                let face = Self::picked_face_ref(cx);
                let datum = face.is_none().then(|| preselection.first_datum()).flatten();
                let dropped = preselection.dropped_besides(face.as_ref().map(|f| &f.name), datum);
                return if face.is_some() || datum.is_some() {
                    ToolFit::Complete { dropped }
                } else {
                    ToolFit::Partial { dropped }
                };
            }
            StepKind::Image => Some(ModelingOperation::ReferenceImage(ReferenceImage {
                image: project::AttachmentId::of(&[]),
                pixels: [1, 1],
                plane: SketchPlane::default(),
                center: [0.0; 2],
                rotation_deg: 0.0,
                width: 1.0,
                flipped: false,
                opacity: ReferenceImage::DEFAULT_OPACITY,
            })),
            _ => Self::new_step_operation(cx, kind).map(|(operation, _)| operation),
        };
        let Some(mut operation) = operation else {
            return ToolFit::Partial {
                dropped: preselection.dropped_besides(None, None),
            };
        };
        Self::pick_bodies(preselection, &mut operation);
        let filled =
            Self::fill_new_step(cx, &mut operation, preselection, uuid::Uuid::nil(), preset);
        let complete = filled.took
            && PickField::fields(&operation)
                .into_iter()
                .all(|f| f.optional() || !f.waits(&operation));
        if complete {
            ToolFit::Complete {
                dropped: filled.dropped,
            }
        } else {
            ToolFit::Partial {
                dropped: filled.dropped,
            }
        }
    }

    /// What the part lacks before the rollback bar for a new step of `kind`.
    fn missing(cx: &ViewCx<'_>, kind: StepKind) -> Option<&'static str> {
        let steps = Self::tool(cx).built_steps();
        let has_sketch = || {
            steps
                .iter()
                .any(|s| matches!(s.operation, ModelingOperation::Sketch(_)))
        };
        let has_solid = || steps.iter().any(|s| makes_body(step_kind(&s.operation)));
        match kind {
            StepKind::Combine if Self::model_in_view(cx).bodies.len() < 2 => {
                Some(words::tools_needs_two_bodies())
            }
            StepKind::Split | StepKind::Scale if Self::model_in_view(cx).bodies.is_empty() => {
                Some(words::tools_needs_body())
            }
            StepKind::Extrude if !has_sketch() && !has_solid() => Some(words::tools_needs_sketch()),
            StepKind::Revolve
            | StepKind::Sweep
            | StepKind::Loft
            | StepKind::Rib
            | StepKind::ContourFlange
                if !has_sketch() =>
            {
                Some(words::tools_needs_sketch())
            }
            StepKind::Fillet
            | StepKind::Chamfer
            | StepKind::Flange
            | StepKind::ConvertToSheet
            | StepKind::Shell
            | StepKind::Lid
            | StepKind::Hole
            | StepKind::Thread
            | StepKind::Pattern
            | StepKind::Move
            | StepKind::Rib
            | StepKind::Draft
            | StepKind::DeleteFace
            | StepKind::OffsetFace
            | StepKind::Thicken
            | StepKind::MoveFace
                if !has_solid() =>
            {
                Some(words::tools_needs_body())
            }
            StepKind::Sketch
            | StepKind::Extrude
            | StepKind::Fillet
            | StepKind::Chamfer
            | StepKind::Datum
            | StepKind::Hole
            | StepKind::Thread
            | StepKind::Shell
            | StepKind::Lid
            | StepKind::Combine
            | StepKind::Revolve
            | StepKind::Sweep
            | StepKind::Loft
            | StepKind::Coil
            | StepKind::Gear
            | StepKind::Pattern
            | StepKind::Move
            | StepKind::Image
            | StepKind::Import
            | StepKind::Rib
            | StepKind::Draft
            | StepKind::DeleteFace
            | StepKind::OffsetFace
            | StepKind::MoveFace
            | StepKind::Thicken
            | StepKind::ContourFlange
            | StepKind::Flange
            | StepKind::ConvertToSheet
            | StepKind::Split
            | StepKind::Scale => None,
        }
    }
}
