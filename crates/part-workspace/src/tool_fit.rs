//! How the document and the selection fit each model tool, judged from the tool's pick fields.

use crate::{PartWorkspace, ViewCx};

use crate::selection::{PickField, PickSnapshot, Preselection};
use crate::step_kind::{step_kind, StepKind};
use crate::suggestions::Preset;
use crate::toolbar::CREATE_TOOLS;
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
            Self::Complete { dropped } | Self::Partial { dropped } => dropped
                .as_ref()
                .map(|dropped| format!("{}, drops {dropped} of the selection", takes(kind))),
        }
    }
}

/// What a tool takes from the selection.
const fn takes(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Sketch => "Sketch takes one flat face or plane",
        StepKind::Extrude => "Extrude takes sketch regions or flat faces",
        StepKind::Revolve => "Revolve takes sketch regions and an axis",
        StepKind::Sweep => "Sweep takes sketch regions and sketch curves or edges",
        StepKind::Loft => "Loft takes sketch regions",
        StepKind::Coil => "Coil takes an axis: an edge, a face, a plane or a sketch line",
        StepKind::Gear => "Gear takes one flat face, round edge or sketch point",
        StepKind::Fillet => "Fillet takes edges or faces",
        StepKind::Chamfer => "Chamfer takes edges or faces",
        StepKind::Shell => "Shell takes faces",
        StepKind::Lid => "Lid takes the flat rim around an opening",
        StepKind::Pattern => "Pattern takes faces, edges or a body",
        StepKind::Move => "Move takes a face of a body",
        StepKind::Combine => "Combine takes faces or rows of bodies",
        StepKind::Split => "Split takes bodies and a plane or face",
        StepKind::Scale => "Scale takes faces or rows of bodies",
        StepKind::Datum => "Datum takes flat faces or planes",
        StepKind::Image => "Image takes a flat face or plane",
        StepKind::Hole => "Hole takes a click on a face or sketch points",
        StepKind::Thread => "Thread takes the round face of a rod or a hole",
        StepKind::Import => "Import picks a file",
        StepKind::Rib => "Rib takes a sketch curve",
        StepKind::Draft => "Draft takes faces and a plane",
        StepKind::DeleteFace => "Delete face takes faces",
        StepKind::OffsetFace => "Offset face takes faces",
        StepKind::MoveFace => "Move face takes faces and an axis",
        StepKind::Thicken => "Thicken takes faces",
        StepKind::ContourFlange => "Contour flange takes a sketch curve",
        StepKind::Flange => "Flange takes edges",
        StepKind::ConvertToSheet => "Convert to sheet takes a face",
    }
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

/// The fits computed for one document and selection, kept while neither changes.
#[derive(Debug, Default)]
pub struct FitCache {
    view: Weak<project::ProjectView>,
    model: Option<Weak<BuiltModel>>,
    picks: Option<PickSnapshot>,
    body: Option<BodyId>,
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
            && cache.body == self.body_selected;
        if !current {
            let preselection = state
                .as_ref()
                .map_or_default(|s| Preselection::of(s, self.body_selected.clone()));
            *cache = FitCache {
                view: std::sync::Arc::downgrade(cx.view),
                model,
                picks,
                body: self.body_selected.clone(),
                fits: CREATE_TOOLS
                    .iter()
                    .map(|(_, kind)| *kind)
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
                Some("Make two bodies first")
            }
            StepKind::Split | StepKind::Scale if Self::model_in_view(cx).bodies.is_empty() => {
                Some("Make a body first")
            }
            StepKind::Extrude if !has_sketch() && !has_solid() => Some("Draw a sketch first"),
            StepKind::Revolve
            | StepKind::Sweep
            | StepKind::Loft
            | StepKind::Rib
            | StepKind::ContourFlange
                if !has_sketch() =>
            {
                Some("Draw a sketch first")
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
                Some("Make a body first")
            }
            _ => None,
        }
    }
}
