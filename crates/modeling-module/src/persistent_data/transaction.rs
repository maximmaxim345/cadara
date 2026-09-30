use crate::body::BodyId;
use crate::expression::{Expression, Parameter, Units};
use crate::number::Input;
use crate::operation::chamfer::ChamferChange;
use crate::operation::datum::DatumChange;
use crate::operation::extrude::ExtrudeChange;
use crate::operation::fillet::FilletChange;
use crate::operation::hole::HoleChange;
use crate::operation::insert::InsertChange;
use crate::operation::joint::JointChange;
use crate::operation::loft::LoftChange;
use crate::operation::pattern::PatternChange;
use crate::operation::revolve::RevolveChange;
use crate::operation::shell::ShellChange;
use crate::operation::sketch::SketchChange;
use crate::operation::sweep::SweepChange;
use crate::operation::ModelingOperation;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelingTransaction {
    Create(Create),
    Delete(Delete),
    Rename(Rename),
    Reorder(Reorder),
    RenameBody(RenameBody),
    EditSketch {
        step_id: Uuid,
        change: SketchChange,
    },
    EditExtrude {
        step_id: Uuid,
        change: ExtrudeChange,
    },
    EditFillet {
        step_id: Uuid,
        change: FilletChange,
    },
    EditDatum {
        step_id: Uuid,
        change: DatumChange,
    },
    EditChamfer {
        step_id: Uuid,
        change: ChamferChange,
    },
    EditHole {
        step_id: Uuid,
        change: HoleChange,
    },
    EditShell {
        step_id: Uuid,
        change: ShellChange,
    },
    EditRevolve {
        step_id: Uuid,
        change: RevolveChange,
    },
    EditSweep {
        step_id: Uuid,
        change: SweepChange,
    },
    EditLoft {
        step_id: Uuid,
        change: LoftChange,
    },
    EditPattern {
        step_id: Uuid,
        change: PatternChange,
    },
    EditInsert {
        step_id: Uuid,
        change: InsertChange,
    },
    EditJoint {
        step_id: Uuid,
        change: JointChange,
    },
    /// Types an input of a step as an expression, `None` keeps only its value.
    SetExpression {
        step_id: Uuid,
        input: Input,
        expression: Option<Expression>,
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
    },
    SetUnits(Units),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Create {
    pub id: Uuid,
    pub before: Option<Uuid>,
    pub name: String,
    pub operation: ModelingOperation,
    #[serde(default)]
    pub part_number: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Delete {
    pub id: Uuid,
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
}

impl ModelingTransaction {
    /// The step a per-step edit transaction targets.
    #[must_use]
    pub const fn step_id(&self) -> Option<Uuid> {
        match self {
            Self::EditSketch { step_id, .. }
            | Self::EditExtrude { step_id, .. }
            | Self::EditFillet { step_id, .. }
            | Self::EditDatum { step_id, .. }
            | Self::EditChamfer { step_id, .. }
            | Self::EditHole { step_id, .. }
            | Self::EditShell { step_id, .. }
            | Self::EditRevolve { step_id, .. }
            | Self::EditSweep { step_id, .. }
            | Self::EditLoft { step_id, .. }
            | Self::EditPattern { step_id, .. }
            | Self::EditInsert { step_id, .. }
            | Self::EditJoint { step_id, .. }
            | Self::SetExpression { step_id, .. } => Some(*step_id),
            Self::Create(_)
            | Self::Delete(_)
            | Self::Rename(_)
            | Self::Reorder(_)
            | Self::RenameBody(_)
            | Self::SetParameter(_)
            | Self::RenameParameter { .. }
            | Self::DeleteParameter { .. }
            | Self::SetUnits(_) => None,
        }
    }
}
