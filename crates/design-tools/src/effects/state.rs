//! Reads what transactions write, one after the other, on a copy of the data.
//!
//! Every match names each variant. A new transaction does not compile until
//! someone decides what it writes, and one that no command makes reads as
//! `None`, which nothing can allow.
use super::{Action, CurveKind, Field, Item, StepKind, Value, Write};
use assembly_module::{
    assembly::{Assembly, AssemblyTransaction, InstanceChange},
    explosion::ExplosionChange,
    joint::JointChange,
    motion_link::MotionLinkChange,
    pattern::InstancePatternChange,
    AssemblyModule,
};
use drawing_module::{
    DimensionChange, Drawing, DrawingModule, DrawingTransaction, NoteChange, PartsTableChange,
    SheetChange, Shows, ViewChange,
};
use materials::{Library, LibraryChange, MaterialChange, MaterialsModule};
use modeling_module::{
    expression::Parameter,
    flat_pattern::BendAllowance,
    number::Input,
    operation::{
        datum::DatumChange,
        sketch::{Sketch, SketchChange},
        sketch_text::TextChange,
        ModelingChange, ModelingOperation,
    },
    persistent_data::{ModelingTransaction, PersistentData},
    ModelingModule,
};
use module::DataSection;
use project::{Change, DataId, ProjectView};
use std::collections::BTreeSet;
use uuid::Uuid;

/// The data of one document, or the material library, while the writes of a plan are read.
#[derive(Debug, Clone)]
pub enum State {
    Part {
        data: PersistentData,
        /// Relations deleted so far, by their sketch. One that comes back under its ID is changed.
        lifted: BTreeSet<(Uuid, Uuid)>,
    },
    Assembly(Assembly),
    Drawing(Drawing),
    Library(Library),
}

impl State {
    /// The data `data` of `view`, `None` for another module.
    #[must_use]
    pub fn open(view: &ProjectView, data: DataId) -> Option<Self> {
        if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
            return Some(Self::Part {
                data: part.persistent.clone(),
                lifted: BTreeSet::new(),
            });
        }
        if let Some(assembly) = view.open_data_by_id::<AssemblyModule>(data) {
            return Some(Self::Assembly(assembly.persistent.clone()));
        }
        let drawing = view.open_data_by_id::<DrawingModule>(data)?;
        Some(Self::Drawing(drawing.persistent.clone()))
    }

    /// What `change` writes at this point, `None` for what no command makes.
    /// It has to be a transaction of the module this data belongs to.
    #[must_use]
    pub fn read(&self, change: &Change) -> Option<Write> {
        match self {
            Self::Part { data, lifted } => {
                let tx = change.transaction::<ModelingModule>()?.1;
                let mut write = part_write(data, tx)?;
                if (write.action, write.item) == (Action::Create, Item::Constraint)
                    && write
                        .within
                        .is_some_and(|step| lifted.contains(&(step, write.id)))
                {
                    write.action = Action::Edit(Field::Shape);
                }
                Some(write)
            }
            Self::Assembly(a) => assembly_write(a, change.transaction::<AssemblyModule>()?.1),
            Self::Drawing(d) => drawing_write(d, change.transaction::<DrawingModule>()?.1),
            Self::Library(_) => Some(library_write(change.transaction::<MaterialsModule>()?.1)),
        }
    }

    /// Takes `change` into account for the ones after it.
    pub fn apply(&mut self, change: &Change) {
        match self {
            Self::Part { data, lifted } => {
                if let Some((_, tx)) = change.transaction::<ModelingModule>() {
                    if let ModelingTransaction::Edit {
                        step_id,
                        change: ModelingChange::Sketch(change),
                    } = tx
                    {
                        match change {
                            SketchChange::DeleteConstraint { id } => {
                                lifted.insert((*step_id, *id));
                            }
                            SketchChange::AddConstraint { id, .. } => {
                                lifted.remove(&(*step_id, *id));
                            }
                            _ => {}
                        }
                    }
                    data.apply(tx.clone());
                }
            }
            Self::Assembly(assembly) => {
                if let Some((_, tx)) = change.transaction::<AssemblyModule>() {
                    assembly.apply(tx.clone());
                }
            }
            Self::Drawing(drawing) => {
                if let Some((_, tx)) = change.transaction::<DrawingModule>() {
                    drawing.apply(tx.clone());
                }
            }
            Self::Library(library) => {
                if let Some((_, tx)) = change.transaction::<MaterialsModule>() {
                    library.apply(tx.clone());
                }
            }
        }
    }

    /// Whether the item a write is about is there, of its kind and in its scope.
    #[must_use]
    pub fn holds(&self, write: &Write) -> bool {
        let id = write.id;
        match self {
            Self::Part { data: part, .. } => match (write.within, write.item) {
                (Some(step), item) => {
                    sketch(part, step).is_some_and(|s| in_sketch(s, item, id))
                        || keeps_formula(part, step, write)
                }
                (None, Item::Part) => id.is_nil(),
                (None, Item::Body) => {
                    part.steps().iter().any(|s| s.id == id)
                        || part.flat_patterns().iter().any(|(body, _)| body.step == id)
                        || part.body_names().iter().any(|(body, _)| body.step == id)
                        || part
                            .body_materials()
                            .iter()
                            .any(|(body, _)| body.step == id)
                }
                (None, Item::Step) => part.steps().iter().any(|s| s.id == id),
                (None, Item::Folder) => part.folder(id).is_some(),
                // The parameters around the part belong to its Assembly.
                (None, Item::Parameter) if id.is_nil() => true,
                (None, Item::Parameter) => part.parameters().iter().any(|p| p.id == id),
                (None, _) => false,
            },
            Self::Assembly(assembly) => match write.item {
                Item::Instance => assembly.instance(id).is_some(),
                Item::InlinePart => assembly.parts().iter().any(|p| p.data.uuid() == id),
                Item::Joint => assembly.joint(id).is_some(),
                Item::MotionLink => assembly.motion_link(id).is_some(),
                Item::ExplodedView => assembly.explosion(id).is_some(),
                Item::Pattern => assembly.pattern(id).is_some(),
                Item::Parameter => assembly.parameters().iter().any(|p| p.id == id),
                _ => false,
            },
            Self::Drawing(drawing) => {
                let page = match write.item {
                    Item::Drawing => return id.is_nil(),
                    Item::Sheet => return drawing.sheet(id).is_some(),
                    Item::View => drawing.view(id).map(|(sheet, _)| sheet.id),
                    Item::Note => note_page(drawing, id),
                    Item::Dimension => dimension_page(drawing, id),
                    Item::PartsList => list_page(drawing, id),
                    _ => None,
                };
                page.is_some() && page == write.within
            }
            Self::Library(library) => library.get(id).is_some_and(|material| !material.deleted),
        }
    }

    /// Whether a pattern of the Assembly places a copy under this ID, which only
    /// a command that makes a part of that copy may use. The copies of a pattern
    /// that fills holes are missing, since only a build knows them.
    #[must_use]
    pub fn copied(&self, id: Uuid) -> bool {
        let Self::Assembly(assembly) = self else {
            return false;
        };
        let copies = |pattern| assembly.copies_of(pattern).unwrap_or_default();
        let mut patterns = assembly.patterns().iter();
        patterns.any(|pattern| copies(pattern.id).contains(&id))
    }

    /// Whether anything a new item could be mistaken for has its ID.
    #[must_use]
    pub fn taken(&self, write: &Write) -> bool {
        let id = write.id;
        match self {
            Self::Part { data: part, .. } => {
                let items = [
                    Item::Point,
                    Item::Curve,
                    Item::Constraint,
                    Item::Pattern,
                    Item::Polygon,
                    Item::Fillet,
                ];
                let drawn = |step| {
                    sketch(part, step)
                        .is_none_or(|s| items.into_iter().any(|item| in_sketch(s, item, id)))
                };
                part.steps().iter().any(|s| s.id == id)
                    || part.folder(id).is_some()
                    || part.parameters().iter().any(|p| p.id == id)
                    || write.within.is_some_and(drawn)
            }
            Self::Assembly(assembly) => {
                let mut exploded = assembly.explosions().iter().flat_map(|e| &e.steps);
                assembly.instance(id).is_some()
                    || assembly.parts().iter().any(|p| p.data.uuid() == id)
                    || assembly.joint(id).is_some()
                    || assembly.pattern(id).is_some()
                    || assembly.motion_link(id).is_some()
                    || assembly.explosion(id).is_some()
                    || exploded.any(|step| step.id == id)
                    || assembly.parameters().iter().any(|p| p.id == id)
            }
            Self::Drawing(drawing) => {
                drawing.sheet(id).is_some()
                    || drawing.view(id).is_some()
                    || drawing.note(id).is_some()
                    || drawing.dimension(id).is_some()
            }
            // Adding a deleted material lists it again.
            Self::Library(library) => library.get(id).is_some_and(|material| !material.deleted),
        }
    }
}

fn sketch(part: &PersistentData, step: Uuid) -> Option<&Sketch> {
    let step = part.steps().iter().find(|s| s.id == step)?;
    match &step.operation {
        ModelingOperation::Sketch(sketch) => Some(sketch),
        _ => None,
    }
}

/// Whether `write` changes the formula the sketch `step` keeps of a dimension deleted since.
fn keeps_formula(part: &PersistentData, step: Uuid, write: &Write) -> bool {
    let formula = write.item == Item::Constraint && write.action == Action::Edit(Field::Formula);
    let step = part.steps().iter().find(|s| s.id == step);
    formula && step.is_some_and(|s| s.formula(&Input::Dimension(write.id)).is_some())
}

fn in_sketch(sketch: &Sketch, item: Item, id: Uuid) -> bool {
    match item {
        Item::Point => sketch.points.iter().any(|(i, _)| *i == id),
        Item::Curve => sketch.entities.iter().any(|(i, _)| *i == id),
        Item::Constraint => sketch.constraints.iter().any(|(i, _)| *i == id),
        Item::Pattern => sketch.pattern(id).is_some(),
        Item::Polygon => sketch.polygon(id).is_some(),
        Item::Fillet => sketch.fillet(id).is_some(),
        _ => false,
    }
}

fn note_page(drawing: &Drawing, id: Uuid) -> Option<Uuid> {
    let mut sheets = drawing.sheets().iter();
    let sheet = sheets.find(|s| s.notes().iter().any(|n| n.id == id))?;
    Some(sheet.id)
}

fn list_page(drawing: &Drawing, id: Uuid) -> Option<Uuid> {
    let mut sheets = drawing.sheets().iter();
    let sheet = sheets.find(|s| s.parts_tables().iter().any(|list| list.id == id))?;
    Some(sheet.id)
}

fn dimension_page(drawing: &Drawing, id: Uuid) -> Option<Uuid> {
    let mut sheets = drawing.sheets().iter();
    let sheet = sheets.find(|s| s.dimensions().iter().any(|d| d.id == id))?;
    Some(sheet.id)
}

const fn write(action: Action, item: Item, id: Uuid) -> Write {
    Write {
        action,
        item,
        id,
        within: None,
        value: None,
    }
}

const fn edit(item: Item, field: Field, id: Uuid) -> Write {
    write(Action::Edit(field), item, id)
}

impl Write {
    fn value(mut self, value: Value) -> Self {
        self.value = Some(value);
        self
    }

    const fn within(mut self, scope: Option<Uuid>) -> Self {
        self.within = scope;
        self
    }
}

const fn flag(set: bool) -> Value {
    Value::Flag(set)
}

fn library_write(tx: &LibraryChange) -> Write {
    match tx {
        LibraryChange::Add(material) => write(Action::Create, Item::Material, material.id)
            .value(Value::Text(material.name.clone())),
        LibraryChange::Edit { id, change } => {
            let field = match change {
                MaterialChange::SetName(name) => {
                    return edit(Item::Material, Field::Name, *id).value(Value::Text(name.clone()))
                }
                MaterialChange::SetDensity(_) => Field::Density,
                MaterialChange::SetBaseColor(_) => Field::Color,
                MaterialChange::SetBaseMetalness(_) => Field::Metalness,
                MaterialChange::SetSpecularRoughness(_) => Field::Roughness,
            };
            edit(Item::Material, field, *id)
        }
        LibraryChange::Delete(id) => write(Action::Remove, Item::Material, *id),
    }
}

fn part_write(part: &PersistentData, tx: &ModelingTransaction) -> Option<Write> {
    use ModelingTransaction as Tx;
    // Parameters are written by name.
    let parameter = |name: &str| part.parameters().iter().find(|p| p.name == name);
    Some(match tx {
        // Every command appends its step and leaves it out of the folders.
        Tx::Create(c) if c.before.is_none() && c.folder.is_none() => {
            write(Action::Create, Item::Step, c.id).value(Value::Feature {
                kind: StepKind::of(&c.operation),
                name: c.name.clone(),
            })
        }
        Tx::Delete(d) => write(Action::Remove, Item::Step, d.id),
        Tx::Rename(r) => edit(Item::Step, Field::Name, r.id).value(Value::Text(r.new_name.clone())),
        Tx::Reorder(r) => write(Action::Reorder, Item::Step, r.id).value(Value::Order {
            before: r.before,
            folder: r.folder,
        }),
        Tx::Suppress {
            step_id,
            suppressed,
        } => edit(Item::Step, Field::Suppressed, *step_id).value(flag(*suppressed)),
        Tx::Edit {
            step_id,
            change: ModelingChange::Sketch(change),
        } => sketch_write(part, *step_id, change)?,
        Tx::Edit {
            step_id,
            change: ModelingChange::Datum(DatumChange::SetOffset(offset)),
        } => {
            let write = edit(Item::Step, Field::PlaneOffset, *step_id);
            write.value(Value::Length(offset.to_bits()))
        }
        Tx::Edit { step_id, change } => {
            let kind = StepKind::of_change(change)?;
            edit(Item::Step, Field::Inputs(kind), *step_id)
        }
        // `settled` holds the solve of this same sketch.
        Tx::SetExpression {
            step_id,
            input,
            expression,
            settled: _,
        } => {
            let set = flag(expression.is_some());
            match input {
                Input::Number(number) => {
                    edit(Item::Step, Field::NumberFormula(*number), *step_id).value(set)
                }
                Input::Dimension(id) => edit(Item::Constraint, Field::Formula, *id)
                    .within(Some(*step_id))
                    .value(set),
                Input::SketchOffset | Input::SketchPattern { .. } | Input::TextHeight(_) => {
                    edit(Item::Step, Field::InputFormula(*input), *step_id).value(set)
                }
            }
        }
        Tx::SetParameter(p) => parameter_write(part.parameters(), p)?,
        Tx::RenameParameter { from, to } => {
            edit(Item::Parameter, Field::Name, parameter(from)?.id).value(Value::Text(to.clone()))
        }
        Tx::DeleteParameter { name, .. } => {
            write(Action::Remove, Item::Parameter, parameter(name)?.id)
        }
        Tx::MarkPieces { step_id, .. } => edit(Item::Step, Field::PieceMarks, *step_id),
        Tx::Group { id, name, steps } => {
            write(Action::Create, Item::Folder, *id).value(Value::Folder {
                name: name.clone(),
                steps: steps.clone(),
            })
        }
        Tx::RenameFolder { id, new_name } => {
            edit(Item::Folder, Field::Name, *id).value(Value::Text(new_name.clone()))
        }
        Tx::Ungroup { id, .. } => write(Action::Remove, Item::Folder, *id),
        Tx::SetUnits(units) => {
            edit(Item::Part, Field::Units, Uuid::nil()).value(Value::Units(*units))
        }
        // It takes along other steps only when they are not the ones it holds.
        Tx::MoveFolder { id, before, steps }
            if part.folder(*id).is_some_and(|f| f.steps == *steps) =>
        {
            write(Action::Reorder, Item::Folder, *id).value(Value::Order {
                before: *before,
                folder: None,
            })
        }
        Tx::SetFlatPattern { body, pattern } => {
            let BendAllowance::KFactor(share) =
                (pattern.as_ref()).map_or_else(BendAllowance::default, |pattern| pattern.bend);
            edit(Item::Body, Field::FlatPattern, body.step).value(Value::KFactor(share))
        }
        Tx::RenameBody(rename) => edit(Item::Body, Field::Name, rename.id.step)
            .value(Value::Text(rename.new_name.clone())),
        Tx::SetBodyMaterial(set) => {
            edit(Item::Body, Field::Material, set.id.step).value(Value::Material(set.material))
        }
        // Repairs, a step put elsewhere and what only taking back
        // a command writes have no command.
        Tx::Create(_) | Tx::ClearBody(_) | Tx::ReplaceReferences { .. } | Tx::MoveFolder { .. } => {
            return None
        }
    })
}

#[allow(clippy::too_many_lines, reason = "one arm per change of a sketch")]
fn sketch_write(part: &PersistentData, step: Uuid, change: &SketchChange) -> Option<Write> {
    use SketchChange as S;
    let point = |field, id: &Uuid| edit(Item::Point, field, *id);
    let curve = |field, id: &Uuid| edit(Item::Curve, field, *id);
    let relation = |field, id: &Uuid| edit(Item::Constraint, field, *id);
    let create = |item, id: &Uuid| write(Action::Create, item, *id);
    let remove = |item, id: &Uuid| write(Action::Remove, item, *id);
    // Setting one that is not there would add it.
    let set = |item, id: &Uuid| {
        let there = sketch(part, step).is_some_and(|s| in_sketch(s, item, *id));
        let edit = edit(item, Field::Shape, *id);
        if there {
            edit
        } else {
            create(item, id)
        }
    };
    let item = match change {
        // The plane of the sketch is a field of the step itself.
        S::SetBase(_) => return Some(edit(Item::Step, Field::Plane, step)),
        S::SetOffset(_) => return Some(edit(Item::Step, Field::PlaneOffset, step)),
        S::SettleCopies => return Some(edit(Item::Step, Field::Copies, step)),
        S::AddPoint { id, point } => create(Item::Point, id).value(flag(point.fixed)),
        S::MovePoint { id, .. } => point(Field::Position, id),
        S::SetPointFixed { id, fixed } => point(Field::Fixed, id).value(flag(*fixed)),
        S::DeletePoint { id } => remove(Item::Point, id),
        S::AddEntity { id, entity } => {
            create(Item::Curve, id).value(Value::Curve(CurveKind::of(entity)))
        }
        S::DeleteEntity { id } => remove(Item::Curve, id),
        S::SetEntity { id, .. } => curve(Field::Shape, id),
        S::SetCircleRadius { id, .. } => curve(Field::Radius, id),
        S::SetConstruction { id, construction } => {
            curve(Field::Construction, id).value(flag(*construction))
        }
        S::SetFromCircle { id, .. } => curve(Field::CircleOrigin, id),
        S::AddSplinePoint { entity, .. } => curve(Field::SplinePoints, entity),
        S::SetSplineHandle { entity, .. } => curve(Field::SplineArms, entity),
        S::SetText { entity, change } => match change {
            TextChange::Content(text) => {
                curve(Field::Text, entity).value(Value::Text(text.clone()))
            }
            TextChange::Font(font) => curve(Field::Font, entity).value(Value::Font(font.clone())),
            TextChange::Height(_) => curve(Field::TextHeight, entity),
            TextChange::Align(align) => curve(Field::Align, entity).value(Value::Align(*align)),
            TextChange::Stands(place) => curve(Field::Stands, entity).value(Value::Stands(*place)),
            TextChange::Turned(turned) => curve(Field::Turned, entity).value(flag(*turned)),
        },
        S::AddConstraint { id, .. } => create(Item::Constraint, id),
        S::DeleteConstraint { id } => remove(Item::Constraint, id),
        S::SetConstraint { id, .. } => relation(Field::Shape, id),
        S::SetConstraintValue { id, .. } => relation(Field::DimensionValue, id),
        S::SetDriven { id, driven } => relation(Field::Driven, id).value(flag(*driven)),
        S::SetAutomatic { id, snapped } => {
            relation(Field::Automatic, id).value(flag(snapped.is_some()))
        }
        S::PlaceDimension { id, .. } => relation(Field::Label, id),
        S::SetPattern { id, .. } => set(Item::Pattern, id),
        S::DeletePattern { id } => {
            let deletion = remove(Item::Pattern, id);
            let current = sketch(part, step)?;
            if current
                .pattern(*id)
                .is_some_and(|p| !p.kind.has_references(current))
            {
                deletion.value(Value::MissingReference)
            } else {
                deletion
            }
        }
        S::SetPolygon { id, .. } => set(Item::Polygon, id),
        S::DeletePolygon { id } => remove(Item::Polygon, id),
        S::SetFillet { id, .. } => set(Item::Fillet, id),
        S::DeleteFillet { id } => remove(Item::Fillet, id),
        S::ReleaseFillet { id } => edit(Item::Fillet, Field::Released, *id),
        // No command puts a sketch on a face, takes a polygon apart or opens
        // a spline.
        S::SetPlane(_)
        | S::SetDistanceAxis { .. }
        | S::BreakPolygon { .. }
        | S::RemoveSplinePoint { .. }
        | S::SetSplineClosed { .. }
        | S::KeepSize => return None,
    };
    Some(item.within(Some(step)))
}

/// What setting `new` writes among `parameters`, `None` when it would replace another one of its
/// name.
fn parameter_write(parameters: &[Parameter], new: &Parameter) -> Option<Write> {
    match parameters.iter().find(|p| p.name == new.name) {
        Some(old) if old.id == new.id => Some(edit(Item::Parameter, Field::ParameterValue, new.id)),
        Some(_) => None,
        None => {
            let created = write(Action::Create, Item::Parameter, new.id);
            Some(created.value(Value::Text(new.name.clone())))
        }
    }
}

fn assembly_write(assembly: &Assembly, tx: &AssemblyTransaction) -> Option<Write> {
    use AssemblyTransaction as Tx;
    use InstanceChange as I;
    use JointChange as J;
    let parameter = |name: &str| {
        let mut parameters = assembly.parameters().iter();
        parameters.find(|p| p.name == name).map(|p| p.id)
    };
    Some(match tx {
        Tx::AddInstance(i) => {
            write(Action::Create, Item::Instance, i.id).value(Value::Source(i.source))
        }
        Tx::EditInstance { id, change } => {
            let edit = |field| edit(Item::Instance, field, *id);
            match change {
                I::SetPlacement(_) => edit(Field::Placement),
                I::MoveNumbers(_) => edit(Field::PlacementNumbers),
                I::SetGrounded(set) => edit(Field::Grounded).value(flag(*set)),
                I::Rename(name) => edit(Field::Name).value(Value::Text(name.clone())),
                I::SetOverrides(_) | I::ChangeOverrides(_) => edit(Field::Overrides),
                I::SetExpression(_, formula) => edit(Field::Formula).value(flag(formula.is_some())),
                I::SetPosition(_) => edit(Field::InnerPosition),
                I::SetFlexible(set) => edit(Field::Flexible).value(flag(*set)),
                I::SetTarget(_) | I::SetOrigin(_) => return None,
            }
        }
        Tx::RemoveInstance(id) => write(Action::Remove, Item::Instance, *id),
        Tx::AddJoint(j) => write(Action::Create, Item::Joint, j.id).value(flag(j.flip)),
        Tx::EditJoint { id, change } => {
            let edit = |field| edit(Item::Joint, field, *id);
            match change {
                J::SetKind(_) => edit(Field::JointKind),
                J::SetFirst(_) => edit(Field::FirstSnap),
                J::SetSecond(_) => edit(Field::SecondSnap),
                J::SetAxis(_) => edit(Field::Axis),
                J::SetOffset(_) | J::SetAngle(_) | J::SetSwing(_) => edit(Field::Motion),
                J::SetFlip(_) => edit(Field::Flip),
                J::SetLimits(_) => edit(Field::Limits),
                J::Rename(name) => edit(Field::Name).value(Value::Text(name.clone())),
                J::SetExpression(_, formula) => edit(Field::Formula).value(flag(formula.is_some())),
                J::SetTogether(set) => edit(Field::Together).value(flag(*set)),
            }
        }
        Tx::RemoveJoint(id) => write(Action::Remove, Item::Joint, *id),
        Tx::AddMotionLink(link) => write(Action::Create, Item::MotionLink, link.id),
        Tx::EditMotionLink { id, change } => match change {
            MotionLinkChange::SetMotion(_) => edit(Item::MotionLink, Field::LinkedMotion, *id),
            MotionLinkChange::Rename(name) => {
                edit(Item::MotionLink, Field::Name, *id).value(Value::Text(name.clone()))
            }
        },
        Tx::RemoveMotionLink(id) => write(Action::Remove, Item::MotionLink, *id),
        Tx::AddExplosion(e) => {
            write(Action::Create, Item::ExplodedView, e.id).value(Value::Text(e.name.clone()))
        }
        Tx::EditExplosion { id, change } => {
            let edit = |field| edit(Item::ExplodedView, field, *id);
            match change {
                ExplosionChange::Rename(name) => edit(Field::Name).value(Value::Text(name.clone())),
                ExplosionChange::SetSteps(_) => edit(Field::ExplodeSteps),
                ExplosionChange::SetTrails(set) => edit(Field::Trails).value(flag(*set)),
            }
        }
        Tx::SetParameter(p) => parameter_write(assembly.parameters(), p)?,
        Tx::RenameParameter { from, to } => {
            edit(Item::Parameter, Field::Name, parameter(from)?).value(Value::Text(to.clone()))
        }
        Tx::DeleteParameter { name, .. } => {
            write(Action::Remove, Item::Parameter, parameter(name)?)
        }
        Tx::AddPattern(p) => write(Action::Create, Item::Pattern, p.id),
        Tx::EditPattern { id, change } => pattern_write(*id, change),
        Tx::RemovePattern(id) => write(Action::Remove, Item::Pattern, *id),
        Tx::RenameInlinePart { data, name } => {
            edit(Item::InlinePart, Field::Name, data.uuid()).value(Value::Text(name.clone()))
        }
        Tx::AddInlinePart(part) => write(Action::Create, Item::InlinePart, part.data.uuid())
            .value(Value::Text(part.name.clone())),
        // No command deletes a part modeled inside the Assembly or an
        // exploded view, or touches the units and files.
        Tx::RemoveInlinePart(_)
        | Tx::SetLengthUnit(_)
        | Tx::SetAngleUnit(_)
        | Tx::RemoveExplosion(_)
        | Tx::AddFile(_)
        | Tx::ReplaceFile(_) => return None,
    })
}

fn pattern_write(id: Uuid, change: &InstancePatternChange) -> Write {
    use InstancePatternChange as P;
    let edit = |field| edit(Item::Pattern, field, id);
    match change {
        P::Rename(name) => edit(Field::Name).value(Value::Text(name.clone())),
        P::SetParts(_) => edit(Field::CopiedParts),
        P::SetKind(_) | P::SetJoint(_) => edit(Field::Shape),
        P::SetAxis(_) => edit(Field::Axis),
        P::SetCount(_) | P::SetSpacing(_) | P::SetAngle(_) => edit(Field::PatternNumbers),
        P::SetSkipped(_, out) => edit(Field::LeftOut).value(flag(*out)),
        // A plain number is stored in place of its text.
        P::SetExpression(_, Some(typed)) if typed.is_plain() => edit(Field::PatternNumbers),
        P::SetExpression(_, formula) => edit(Field::Formula).value(flag(formula.is_some())),
    }
}

const fn view_field(change: &ViewChange) -> Field {
    match change {
        ViewChange::SetSource(_) => Field::Source,
        ViewChange::SetDirection(_) => Field::Direction,
        ViewChange::SetPlace(_) => Field::Place,
        ViewChange::SetSide(_) => Field::Side,
        ViewChange::SetGap(_) => Field::Gap,
        ViewChange::SetScale(_) => Field::Scale,
        ViewChange::SetHidden(_) => Field::HiddenLines,
        ViewChange::SetSmooth(_) => Field::TangentEdges,
        ViewChange::SetCenters(_) => Field::CenterMarks,
        ViewChange::SetAxes(_) => Field::CenterLines,
        ViewChange::SetExplosion(_) => Field::Explosion,
        ViewChange::SetPartShown { .. } => Field::HiddenParts,
        ViewChange::SetCutLine(_) => Field::CutLine,
        ViewChange::SetFlipped(_) => Field::Flip,
        ViewChange::SetPartWhole { .. } => Field::Whole,
    }
}

#[allow(clippy::too_many_lines, reason = "one arm per change")]
fn drawing_write(drawing: &Drawing, tx: &DrawingTransaction) -> Option<Write> {
    use DrawingTransaction as Tx;
    let view_page = |id| drawing.view(id).map(|(sheet, _)| sheet.id);
    Some(match tx {
        Tx::SetAngle(_) => edit(Item::Drawing, Field::ProjectionAngle, Uuid::nil()),
        Tx::SetLength(_) => edit(Item::Drawing, Field::LengthUnit, Uuid::nil()),
        // A new sheet comes empty, and every view on it is a write of its own.
        Tx::AddSheet(sheet)
            if sheet.views().is_empty()
                && sheet.notes().is_empty()
                && sheet.dimensions().is_empty()
                && sheet.parts_tables().is_empty() =>
        {
            write(Action::Create, Item::Sheet, sheet.id)
        }
        Tx::EditSheet { id, change } => {
            let edit = |field| edit(Item::Sheet, field, *id);
            match change {
                SheetChange::SetPaper(_) => edit(Field::Paper),
                SheetChange::SetLandscape(_) => edit(Field::Landscape),
                SheetChange::SetScale(_) => edit(Field::Scale),
                SheetChange::SetTitle { field, text } => {
                    edit(Field::Title(*field)).value(Value::Text(text.clone()))
                }
                SheetChange::Rename(name) => edit(Field::Name).value(Value::Text(name.clone())),
            }
        }
        Tx::MoveSheet { id, before } => {
            write(Action::Reorder, Item::Sheet, *id).value(Value::Order {
                before: *before,
                folder: None,
            })
        }
        Tx::AddView { sheet, view } => write(Action::Create, Item::View, view.id)
            .within(Some(*sheet))
            .value(match &view.shows {
                Shows::Model { source, .. } => Value::Source(*source),
                Shows::Side { of, .. } => Value::Beside(*of),
                Shows::Section {
                    of, cut, letter, ..
                } => Value::Section {
                    of: *of,
                    cut: cut.clone(),
                    letter: letter.clone(),
                },
            }),
        Tx::EditView { id, change } => {
            let mut write = edit(Item::View, view_field(change), *id).within(view_page(*id));
            write.value = match change {
                ViewChange::SetExplosion(explosion) => Some(Value::Explosion(*explosion)),
                ViewChange::SetPartShown { part, shown } => Some(Value::PartShown {
                    part: *part,
                    shown: *shown,
                }),
                ViewChange::SetPartWhole { part, whole } => Some(Value::PartWhole {
                    part: *part,
                    whole: *whole,
                }),
                ViewChange::SetCutLine(line) => Some(Value::CutLine(*line)),
                ViewChange::SetFlipped(flipped) => Some(flag(*flipped)),
                _ => None,
            };
            write
        }
        Tx::RemoveView(id) => write(Action::Remove, Item::View, *id).within(view_page(*id)),
        // A tolerance of something else than it measures would not show.
        Tx::AddDimension(d) if d.applied_tolerance() == d.tolerance.as_ref().map(|t| &t.off) => {
            write(Action::Create, Item::Dimension, d.id)
                .within(view_page(d.view))
                .value(Value::Dimension {
                    view: d.view,
                    tolerance: d.applied_tolerance().cloned(),
                    text: d.text.clone(),
                })
        }
        Tx::EditDimension { id, change } => {
            let edit =
                |field| edit(Item::Dimension, field, *id).within(dimension_page(drawing, *id));
            match change {
                DimensionChange::SetMeasures(_) => edit(Field::Measures),
                DimensionChange::SetPlace(_) => edit(Field::Place),
                DimensionChange::SetDecimals(_) => edit(Field::Decimals),
                DimensionChange::SetTolerance(given) => {
                    edit(Field::Tolerance).value(Value::Tolerance(given.clone()))
                }
                DimensionChange::SetText(text) => {
                    edit(Field::Text).value(Value::OwnText(text.clone()))
                }
            }
        }
        Tx::RemoveDimension(id) => {
            write(Action::Remove, Item::Dimension, *id).within(dimension_page(drawing, *id))
        }
        Tx::AddNote { sheet, note } => write(Action::Create, Item::Note, note.id)
            .within(Some(*sheet))
            .value(Value::Text(note.text.clone())),
        Tx::EditNote { id, change } => {
            let edit = |field| edit(Item::Note, field, *id).within(note_page(drawing, *id));
            match change {
                NoteChange::SetText(text) => edit(Field::Text).value(Value::Text(text.clone())),
                NoteChange::SetPlace(_) => edit(Field::Place),
            }
        }
        Tx::RemoveNote(id) => {
            write(Action::Remove, Item::Note, *id).within(note_page(drawing, *id))
        }
        // A new one has only the numbers of its parts, and those circles find their own place.
        Tx::AddPartsTable(list) if list.placed.is_empty() => {
            write(Action::Create, Item::PartsList, list.id)
                .within(view_page(list.view))
                .value(Value::PartsList {
                    view: list.view,
                    balloons: list.balloons,
                })
        }
        Tx::EditPartsTable { id, change } => {
            let edit = |field| edit(Item::PartsList, field, *id).within(list_page(drawing, *id));
            match change {
                PartsTableChange::SetPlace(_) => edit(Field::Place),
                PartsTableChange::GiveNumbers(_) => edit(Field::Numbers),
                PartsTableChange::SetBalloons(on) => edit(Field::Balloons).value(flag(*on)),
                PartsTableChange::PlaceBalloon { number, at } => {
                    edit(Field::BalloonPlace).value(Value::Balloon {
                        number: *number,
                        free: at.is_none(),
                    })
                }
            }
        }
        Tx::RemovePartsTable(id) => {
            write(Action::Remove, Item::PartsList, *id).within(list_page(drawing, *id))
        }
        // No command deletes a sheet or adds one that is not empty.
        Tx::AddSheet(_) | Tx::RemoveSheet(_) | Tx::AddDimension(_) | Tx::AddPartsTable(_) => {
            return None
        }
    })
}
