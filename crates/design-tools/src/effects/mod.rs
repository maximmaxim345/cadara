//! What a command may write at most, as data.
//!
//! [`of`] states it from the command and the view it runs on, without asking
//! the planner. [`State`] reads what a transaction actually writes. Whoever
//! accepts a plan compares the two and refuses a transaction no [`Allowed`]
//! covers. Neither side knows a window, a grant or a transport.
//!
//! A declaration never proves that a value is right. A caller that has to
//! trust solved positions or picked geometry still recomputes them.
mod assembly;
#[cfg(not(target_arch = "wasm32"))]
mod drawing;
mod library;
mod part;
mod sketch;
mod state;

pub use part::StepKind;
pub use state::State;

use crate::edited::{edited, primary};
use assembly_module::AssemblyModule;
use design_commands::{
    assembly_edit::Edit as AssemblyEdit, part_edit::Edit as PartEdit, sketch_edit::Target as Named,
    Operation,
};
#[cfg(not(target_arch = "wasm32"))]
use drawing_module::DrawingModule;
use drawing_module::{Cut, DimensionText, Finite, GivenTolerance, TitleField, Tolerance};
use modeling_module::{
    expression::Units,
    flat_pattern::KFactor,
    number::{Input, Number},
    operation::{
        sketch::SketchEntity,
        sketch_text::{SketchFont, TextAlign, TextPlace},
    },
    ModelingModule,
};
use module::Module;
use project::{DataId, ModuleId, ProjectView};
use std::collections::BTreeSet;
use uuid::Uuid;

/// Everything one command may write: in the data listed here, all of this document, and in the
/// material library of the branch, which belongs to none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Effects {
    pub document: Uuid,
    /// The data the command edits: the primary data of the document, or the one part modeled in it
    /// that a command on a Part names. An edit of an Assembly has the parts modeled in it that it
    /// reaches after it, those that live in this same document. Any other data stays as it is.
    pub data: Vec<DataEffects>,
    /// The part a command makes in the Assembly, of the document's own data and listed there by a
    /// write of the command. Without one, no data comes to be.
    pub created: Option<DataId>,
    /// In the material library, which the first material a command adds also makes. Without any,
    /// the library stays as it is.
    pub library: Vec<Allowed>,
    /// The material the bodies get, which the command may add to the library again as it is there,
    /// so that it stays when the merge that brought it is undone. That changes nothing now.
    pub kept: Option<Uuid>,
    /// The Parts of any document in which bodies have the material the command deletes. It takes
    /// that off them and does nothing else there.
    pub cleared: Vec<DataEffects>,
}

/// What one command may write in one data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataEffects {
    pub data: DataId,
    pub module: ModuleId,
    pub allowed: Vec<Allowed>,
}

impl DataEffects {
    fn new<M: Module>(data: DataId, allowed: Vec<Allowed>) -> Self {
        Self {
            data,
            module: ModuleId::from_module::<M>(),
            allowed,
        }
    }
}

/// One kind of write a command may make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub action: Action,
    pub item: Item,
    pub target: Target,
    /// The sketch step of a sketch item, the sheet of a drawing item.
    pub within: Option<Uuid>,
    /// What the command itself says about the content, when it does.
    pub value: Option<Value>,
    /// How many writes this covers, any number without it.
    pub most: Option<usize>,
}

/// What one transaction writes, in the same terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Write {
    pub action: Action,
    pub item: Item,
    pub id: Uuid,
    pub within: Option<Uuid>,
    pub value: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Adds an item under an ID nothing has yet.
    Create,
    Edit(Field),
    Remove,
    Reorder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    /// A parameter of a Part or an Assembly.
    Parameter,
    // A Part. The first is the settings of the Part itself.
    Part,
    /// A body goes by the step that made it.
    Body,
    Step,
    Folder,
    // A sketch step of a Part.
    Point,
    Curve,
    Constraint,
    /// Of a sketch, or of the parts of an Assembly.
    Pattern,
    Polygon,
    Fillet,
    // An Assembly.
    Instance,
    /// A part modeled in it, under the ID of its data.
    InlinePart,
    Joint,
    MotionLink,
    ExplodedView,
    /// Of the material library.
    Material,
    // A Drawing. The first is the settings all its sheets share.
    Drawing,
    Sheet,
    View,
    Note,
    Dimension,
    PartsList,
}

/// The group of fields an edit writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    /// The formula of a sketch dimension, a placement or a joint.
    Formula,
    // A Part, a step of it and its parameters.
    Units,
    FlatPattern,
    Material,
    Suppressed,
    /// The definition of a feature, which its number inputs belong to.
    Inputs(StepKind),
    NumberFormula(Number),
    /// The formula of an input of a sketch that is no dimension, which no command types.
    InputFormula(Input),
    PieceMarks,
    ParameterValue,
    /// How far a datum plane or the plane of a sketch lies from its base.
    PlaneOffset,
    // A sketch step and what is in it.
    Plane,
    /// Copies stored where the patterns put them.
    Copies,
    Position,
    Fixed,
    Radius,
    Construction,
    /// The definition of a curve, a relation, a pattern, a polygon or a fillet. Of a pattern of
    /// parts its kind and the joint it fills holes by.
    Shape,
    DimensionValue,
    Driven,
    Automatic,
    Label,
    CircleOrigin,
    SplinePoints,
    SplineArms,
    TextHeight,
    Font,
    Align,
    Stands,
    Turned,
    /// A fillet or chamfer whose curves stay as plain ones.
    Released,
    // The parts and joints of an Assembly.
    Placement,
    PlacementNumbers,
    /// Where a flexible placement holds a joint inside it.
    InnerPosition,
    Flexible,
    Grounded,
    Overrides,
    JointKind,
    FirstSnap,
    SecondSnap,
    Axis,
    Flip,
    Limits,
    /// The angle, the shifts and the swing a joint stands at.
    Motion,
    Together,
    LinkedMotion,
    ExplodeSteps,
    Trails,
    /// What a pattern copies.
    CopiedParts,
    /// The count, spacing and angle of a pattern.
    PatternNumbers,
    /// Whether a pattern leaves one of its places out.
    LeftOut,
    // A material of the library.
    Density,
    Color,
    Metalness,
    Roughness,
    // A Drawing, its sheets and what is on them.
    ProjectionAngle,
    LengthUnit,
    Paper,
    Landscape,
    Scale,
    Title(TitleField),
    Source,
    Direction,
    Place,
    Side,
    Gap,
    HiddenLines,
    TangentEdges,
    CenterMarks,
    CenterLines,
    Explosion,
    /// The parts of an Assembly a view leaves out.
    HiddenParts,
    CutLine,
    Whole,
    Text,
    Measures,
    Decimals,
    Tolerance,
    /// The numbers its parts have.
    Numbers,
    Balloons,
    BalloonPlace,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Id(Uuid),
    OneOf(BTreeSet<Uuid>),
    /// One of the IDs a planner derives in order from the seed.
    Derived,
    /// Something this same plan created.
    Added,
    /// Any item of its kind within the scope, present or created by the plan.
    Any,
}

/// Content a command states itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A pattern whose axis, direction or center is gone at the time of deletion.
    MissingReference,
    /// The new state of a switch, or whether a formula is set.
    Flag(bool),
    Text(String),
    Feature {
        kind: StepKind,
        name: String,
    },
    Curve(CurveKind),
    Font(SketchFont),
    Align(TextAlign),
    Stands(TextPlace),
    /// Where a step goes in the timeline, or a sheet in its Drawing.
    Order {
        before: Option<Uuid>,
        folder: Option<Uuid>,
    },
    Folder {
        name: String,
        steps: Vec<Uuid>,
    },
    /// The model an instance places or a view shows.
    Source(DataId),
    /// The view a side view belongs to.
    Beside(Uuid),
    Explosion(Option<Uuid>),
    Units(Units),
    KFactor(KFactor),
    /// Millimeters, as the bits of the number.
    Length(u64),
    /// `None` for no material on purpose.
    Material(Option<Uuid>),
    /// Whether a view shows one of the placed parts of its Assembly.
    PartShown {
        part: Uuid,
        shown: bool,
    },
    /// Whether a section keeps one of the placed parts whole.
    PartWhole {
        part: Uuid,
        whole: bool,
    },
    /// The view a new parts list is of, and whether that shows the numbers.
    PartsList {
        view: Uuid,
        balloons: bool,
    },
    /// The number of a parts list whose circle moves, and whether it finds its place itself.
    Balloon {
        number: u32,
        free: bool,
    },
    /// Where a section goes across a view.
    CutLine([[Finite; 2]; 2]),
    /// The view a new section cuts, how, and the letter it gets.
    Section {
        of: Uuid,
        cut: Cut,
        letter: String,
    },
    /// The exact tolerance of a dimension with what it is of, `None` for none.
    Tolerance(Option<GivenTolerance>),
    /// The text beside or in place of the number of a dimension.
    OwnText(Option<DimensionText>),
    /// The view of a new dimension with its tolerance and text. Its picks decide what it measures.
    Dimension {
        view: Uuid,
        tolerance: Option<Tolerance>,
        text: Option<DimensionText>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveKind {
    Line,
    Circle,
    Arc,
    Ellipse,
    EllipticalArc,
    Spline,
    Text,
    Projected,
    Fixed,
}

impl CurveKind {
    const fn of(entity: &SketchEntity) -> Self {
        match entity {
            SketchEntity::Line { .. } => Self::Line,
            SketchEntity::Circle { .. } => Self::Circle,
            SketchEntity::Arc { .. } => Self::Arc,
            SketchEntity::Ellipse { .. } => Self::Ellipse,
            SketchEntity::EllipticalArc { .. } => Self::EllipticalArc,
            SketchEntity::Spline { .. } => Self::Spline,
            SketchEntity::Text(_) => Self::Text,
            SketchEntity::Projected { .. } => Self::Projected,
            SketchEntity::Curve(_) => Self::Fixed,
        }
    }
}

impl Allowed {
    const fn new(action: Action, item: Item, target: Target) -> Self {
        Self {
            action,
            item,
            target,
            within: None,
            value: None,
            most: None,
        }
    }

    const fn create(item: Item, target: Target) -> Self {
        Self::new(Action::Create, item, target)
    }

    const fn edit(item: Item, field: Field, target: Target) -> Self {
        Self::new(Action::Edit(field), item, target)
    }

    const fn remove(item: Item, target: Target) -> Self {
        Self::new(Action::Remove, item, target)
    }

    const fn within(mut self, scope: Uuid) -> Self {
        self.within = Some(scope);
        self
    }

    fn value(mut self, value: Value) -> Self {
        self.value = Some(value);
        self
    }

    const fn most(mut self, count: usize) -> Self {
        self.most = Some(count);
        self
    }

    const fn once(self) -> Self {
        self.most(1)
    }
}

/// Resolved commands name their targets by ID. An alias left over names nothing.
const fn id(target: &Named) -> Option<Uuid> {
    target.id()
}

/// The effects of a resolved command run on `view`, where `seed` is the ID its
/// new item gets.
///
/// `None` when the command names no document of its kind, an item that is not
/// there or, for the old separate Extrude command, when it is not a command of
/// a batch. Nothing may be written then.
#[must_use]
pub fn of(view: &ProjectView, operation: &Operation, seed: Uuid) -> Option<Effects> {
    let mut created = None;
    let (document, data) = match operation {
        Operation::PartEdit { document, edit, .. } => {
            let (_, inline_part) = operation.place();
            // A part modeled in an Assembly shows the units of the Assembly.
            if inline_part.is_some() && matches!(edit, PartEdit::SetUnits { .. }) {
                return None;
            }
            let data = edited(view, *document, inline_part)?;
            let part = view.open_data_by_id::<ModelingModule>(data)?.persistent;
            if edit.writes_library() {
                return library::effects(view, *document, edit, seed);
            }
            let allowed = part::effects(part, edit, seed)?;
            (
                *document,
                vec![DataEffects::new::<ModelingModule>(data, allowed)],
            )
        }
        Operation::SketchEdit { document, edit, .. } => {
            let (_, inline_part) = operation.place();
            let data = edited(view, *document, inline_part)?;
            let part = view.open_data_by_id::<ModelingModule>(data)?.persistent;
            let allowed = sketch::effects(part, edit, seed)?;
            (
                *document,
                vec![DataEffects::new::<ModelingModule>(data, allowed)],
            )
        }
        Operation::AssemblyEdit { document, edit, .. } => {
            let data = edited(view, *document, None)?;
            let assembly = view.open_data_by_id::<AssemblyModule>(data)?.persistent;
            let allowed = assembly::effects(view, (data, assembly), edit, seed)?;
            created =
                matches!(edit, AssemblyEdit::CreateInline { .. }).then(|| DataId::from_uuid(seed));
            let mut all = vec![DataEffects::new::<AssemblyModule>(data, allowed)];
            // A grant covers a document, so a part that lives in another one is left out.
            let own = assembly::in_parts(view, assembly, edit)
                .into_iter()
                .filter(|(part, _)| view.owner_of(*part) == view.owner_of(data));
            all.extend(
                own.map(|(part, allowed)| DataEffects::new::<ModelingModule>(part, allowed)),
            );
            (*document, all)
        }
        #[cfg(not(target_arch = "wasm32"))]
        Operation::DrawingEdit { document, edit, .. } => {
            let data = edited(view, *document, None)?;
            let drawing = view.open_data_by_id::<DrawingModule>(data)?.persistent;
            let allowed = drawing::effects(view, drawing, edit, seed)?;
            (
                *document,
                vec![DataEffects::new::<DrawingModule>(data, allowed)],
            )
        }
        #[cfg(target_arch = "wasm32")]
        Operation::DrawingEdit { .. } => return None,
        Operation::ChangeExtrude { .. } => return None,
    };
    let kept = match operation {
        Operation::PartEdit {
            edit: design_commands::part_edit::Edit::SetMaterial { material, .. },
            ..
        } => Some(id(material)?),
        _ => None,
    };
    Some(Effects {
        document,
        data,
        created,
        library: Vec::new(),
        kept,
        cleared: Vec::new(),
    })
}
