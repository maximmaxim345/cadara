use crate::body::{BodyId, PieceMark};
use crate::expression::{Expression, LengthUnit, Parameter, Units};
use crate::flat_pattern::FlatPattern;
use crate::number::Input;
use crate::operation::{ModelingChange, ModelingOperation};
use crate::persistent_data::{Settled, SettledStep};
use crate::topo::name::TopoRef;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelingTransaction {
    Create(Create),
    Delete(Delete),
    Rename(Rename),
    Reorder(Reorder),
    /// Makes the walk skip a step, or build it again.
    Suppress {
        step_id: Uuid,
        suppressed: bool,
    },
    RenameBody(RenameBody),
    Edit {
        step_id: Uuid,
        change: ModelingChange,
    },
    /// Types an input of a step as an expression, `None` keeps only its value.
    SetExpression {
        step_id: Uuid,
        input: Input,
        expression: Option<Expression>,
        /// What the sketch solve settled on when the change was made, which replay applies
        /// instead of solving. `None` solves, as every change before modeling version 2 does.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settled: Option<Settled>,
    },
    /// Adds a parameter, or changes the expression of the one with its name.
    SetParameter(Parameter),
    /// Renames a parameter and every use of it.
    RenameParameter {
        from: String,
        to: String,
    },
    /// Removes a parameter, putting `value` where it was used.
    DeleteParameter {
        name: String,
        /// Text of the parameter's value when deleted, `None` leaves its uses unresolved.
        value: Option<String>,
        /// What the solve of each sketch it solved moved, as for `SetExpression`, empty for one that
        /// moved nothing. A sketch left out was not solved and moves nothing, one marked `unsolved`
        /// keeps its expressions.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settled: Option<Vec<SettledStep>>,
    },
    SetUnits(Units),
    /// Puts each second reference in place of the first wherever the step holds it. Of several for
    /// one, a list of picks takes all and any other field the first.
    ReplaceReferences {
        step_id: Uuid,
        replacements: Vec<(TopoRef, TopoRef)>,
    },
    /// Lays a body flat this way from now on, `None` for the default way.
    SetFlatPattern {
        body: BodyId,
        pattern: Option<Box<FlatPattern>>,
    },
    /// Sets what tells the picked pieces of cut bodies from the pieces beside them.
    MarkPieces {
        step_id: Uuid,
        marks: Vec<PieceMark>,
    },
    SetBodyMaterial(SetBodyMaterial),
    /// Drops what a body was given, as if it never had it.
    ClearBody(ClearBody),
    /// Puts adjacent steps into a new folder.
    Group {
        id: Uuid,
        name: String,
        /// All steps from the first to the last selected one.
        steps: Vec<Uuid>,
    },
    RenameFolder {
        id: Uuid,
        new_name: String,
    },
    /// Removes a folder and keeps its steps.
    Ungroup {
        id: Uuid,
        /// The folder's name when removed, for naming the change in undo history.
        name: String,
    },
    /// Moves the steps of a folder before a step, `None` moves them to the end.
    MoveFolder {
        id: Uuid,
        before: Option<Uuid>,
        /// The steps in the folder when moved. One in another folder by now moves too, and all of
        /// them do when the folder is gone.
        steps: Vec<Uuid>,
    },
}

/// Gives the body `id` its own material, replacing the entry it has.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SetBodyMaterial {
    pub id: BodyId,
    /// A material of the project's library, `None` for no material on purpose, which the body
    /// it came from never overrides.
    pub material: Option<Uuid>,
}

/// Drops an entry of the body `id`, nothing when it has none.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ClearBody {
    pub id: BodyId,
    pub entry: BodyEntry,
}

/// What a Part keeps for a body it was given to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BodyEntry {
    /// Without it the body shows its default name.
    Name,
    /// Without it the body has the material of the body it came from, unlike with one of `None`.
    Material,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Create {
    pub id: Uuid,
    pub before: Option<Uuid>,
    pub name: String,
    pub operation: ModelingOperation,
    pub part_number: Option<u32>,
    /// [`Step::joins_touching`](crate::persistent_data::Step::joins_touching).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joins_touching: bool,
    /// The folder the step goes into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Delete {
    pub id: Uuid,
    /// The step's name when deleted, for naming the change in undo history.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rename {
    pub id: Uuid,
    pub new_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RenameBody {
    pub id: BodyId,
    pub new_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Reorder {
    pub id: Uuid,
    pub before: Option<Uuid>,
    /// The folder the step goes into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Uuid>,
}

impl ModelingTransaction {
    /// What a new part records to show lengths in `length`, `None` for the unit it has anyway.
    #[must_use]
    pub fn start_in(length: LengthUnit) -> Option<Self> {
        let units = Units {
            length,
            ..Units::default()
        };
        (units != Units::default()).then_some(Self::SetUnits(units))
    }

    /// The step an edit or expression transaction targets.
    #[must_use]
    pub(crate) const fn step_id(&self) -> Option<Uuid> {
        match self {
            Self::Edit { step_id, .. }
            | Self::SetExpression { step_id, .. }
            | Self::ReplaceReferences { step_id, .. }
            | Self::MarkPieces { step_id, .. } => Some(*step_id),
            Self::Create(_)
            | Self::Delete(_)
            | Self::Rename(_)
            | Self::Reorder(_)
            | Self::Suppress { .. }
            | Self::RenameBody(_)
            | Self::SetBodyMaterial(_)
            | Self::ClearBody(_)
            | Self::SetParameter(_)
            | Self::RenameParameter { .. }
            | Self::DeleteParameter { .. }
            | Self::SetUnits(_)
            | Self::SetFlatPattern { .. }
            | Self::Group { .. }
            | Self::RenameFolder { .. }
            | Self::Ungroup { .. }
            | Self::MoveFolder { .. } => None,
        }
    }

    /// Whether applying this transaction may run the sketch solver without a stored result.
    pub(crate) const fn may_solve(&self) -> bool {
        matches!(
            self,
            Self::SetExpression {
                expression: Some(_),
                settled: None,
                ..
            } | Self::DeleteParameter {
                value: Some(_),
                settled: None,
                ..
            }
        )
    }

    /// Whether this transaction makes `earlier` redundant: both set the same field of the same step.
    #[must_use]
    pub fn supersedes(&self, earlier: &Self) -> bool {
        match (self, earlier) {
            (
                Self::Edit { step_id, change },
                Self::Edit {
                    step_id: earlier_step,
                    change: earlier_change,
                },
            ) => step_id == earlier_step && change.sets_same_field(earlier_change),
            (
                Self::SetExpression { step_id, input, .. },
                Self::SetExpression {
                    step_id: earlier_step,
                    input: earlier_input,
                    ..
                },
            ) => step_id == earlier_step && input == earlier_input,
            (
                Self::MarkPieces { step_id, .. },
                Self::MarkPieces {
                    step_id: earlier_step,
                    ..
                },
            ) => step_id == earlier_step,
            (Self::Rename(rename), Self::Rename(earlier)) => rename.id == earlier.id,
            _ => false,
        }
    }

    pub(super) fn undo_name(&self) -> String {
        match self {
            Self::Create(_) => "Create",
            Self::Delete(_) => "Delete",
            Self::Rename(_) => "Rename",
            Self::RenameBody(_)
            | Self::ClearBody(ClearBody {
                entry: BodyEntry::Name,
                ..
            }) => "Rename part",
            Self::SetBodyMaterial(_)
            | Self::ClearBody(ClearBody {
                entry: BodyEntry::Material,
                ..
            }) => "Set material",
            Self::Reorder(_) => "Reorder",
            Self::Suppress {
                suppressed: true, ..
            } => "Suppress",
            Self::Suppress {
                suppressed: false, ..
            } => "Unsuppress",
            Self::Edit { change, .. } => change.undo_name(),
            Self::SetExpression { .. } => "Set expression",
            Self::SetParameter(_) => "Set parameter",
            Self::RenameParameter { .. } => "Rename parameter",
            Self::DeleteParameter { .. } => "Delete parameter",
            Self::SetUnits(_) => "Set units",
            Self::ReplaceReferences { .. } | Self::MarkPieces { .. } => "Accept repair",
            Self::Group { .. } => "Group",
            Self::RenameFolder { .. } => "Rename folder",
            Self::Ungroup { .. } => "Ungroup",
            Self::MoveFolder { .. } => "Move folder",
            Self::SetFlatPattern { .. } => "Set flat pattern",
        }
        .into()
    }
}
