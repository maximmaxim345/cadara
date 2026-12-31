//! A new step filled like its dialog fills it: the values it starts with, the picks, the switches
//! and the numbers, each through the tool the dialog calls.
use super::super::inspection::{GeometryKey, Inspection};
use super::super::wire::{
    part_edit::{AxisPick, PlanePick},
    sketch_edit::Target,
    Selection, SelectionKind,
};
use super::{
    id, input, patterns, problem, profile, step, BuiltModel, Error, ModelingOperation,
    PersistentData, Tx,
};
use modeling_module::{
    expression::Parameter,
    inputs::{NoProject, ProjectInputs},
    number::Number,
    operation::{
        hole_size::HoleStandard,
        pattern::{Axis, AxisRef},
        sketch::SketchPlane,
        sweep::CurveChain,
    },
    session_data::SessionData,
    tool::{
        inputs::{self, StepInput, StepSwitch},
        kind::{FirstPick, NewStep},
        last_sizes::{Sizes, StartSizes},
        sizes::Rounding,
        StepDialog, StepTool, Writes,
    },
    topo::name::{SubshapeKind, TopoRef},
};
use module::{tool::Write, DataSection};
use std::collections::BTreeMap;
use texts::untranslated;
use uuid::Uuid;

/// Commands are in mm, so what a step starts with is round there.
pub(super) const ROUNDING: Rounding = Rounding::Millimeters;

/// Refuses a size `standard` doesn't have, with those it has.
pub(super) fn unknown_size(standard: HoleStandard) -> Error {
    let sizes = standard.designations().join(", ");
    Error::Design(format!(
        "{} {sizes}.",
        untranslated("There is no such size. The sizes are")
    ))
}

/// What the selections of a command stand for in the part it edits.
#[derive(Clone, Copy, Default)]
pub(super) struct Picks<'a> {
    from: Option<(&'a Inspection<'a>, &'a BTreeMap<Uuid, GeometryKey>)>,
}

impl<'a> Picks<'a> {
    pub(super) const fn new(
        inspection: &'a Inspection<'a>,
        keys: &'a BTreeMap<Uuid, GeometryKey>,
    ) -> Self {
        Self {
            from: Some((inspection, keys)),
        }
    }

    /// The face or edge `pick` selects, as a step stores it.
    pub(super) fn shape(self, pick: &Selection) -> Result<TopoRef, Error> {
        let (inspection, keys) = self.from.ok_or_else(|| {
            input(untranslated(
                "This field takes a face or an edge picked with geometry.",
            ))
        })?;
        let kind = match pick.kind {
            SelectionKind::Face => SubshapeKind::Face,
            SelectionKind::Edge => SubshapeKind::Edge,
            _ => {
                return Err(input(untranslated("This field takes a face or an edge, and the pick is of another kind. Pick one with the geometry queries faces or edges.")))
            }
        };
        let key = keys.get(&pick.id).ok_or(Error::Stale)?;
        let placed = inspection.placed_subshape(key, kind);
        placed.map_err(|_| Error::Stale)
    }
}

/// What a command that adds a step starts from.
#[derive(Clone, Copy)]
pub(super) struct New<'a> {
    pub(super) part: &'a PersistentData,
    pub(super) model: &'a BuiltModel,
    /// The new step.
    pub(super) id: Uuid,
    pub(super) picks: Picks<'a>,
    /// What building the part reads of its project.
    pub(super) inputs: &'a dyn ProjectInputs,
    /// The parameters of the assembly around it, which its formulas read too.
    pub(super) outer: &'a [Parameter],
}

impl<'a> New<'a> {
    /// Opens the dialog of `operation` with its start values and what `take` picks for it, sized to
    /// those picks.
    pub(super) fn open(
        self,
        name: &str,
        mut operation: ModelingOperation,
        take: impl FnOnce(&mut ModelingOperation) -> Result<(), Error>,
    ) -> Result<NewDraft<'a>, Error> {
        let session = SessionData::default();
        let last = Sizes::default();
        let sheet = StepTool::new(self.part, &session).last_sheet(None, self.outer);
        let bounds = self.model.bounds();
        let sides = bounds.map(|(min, max)| [0, 1, 2].map(|i| max[i] - min[i]));
        let sides = sides.into_iter().flatten().filter(|side| *side > 0.0);
        let start = NewStep {
            steps: self.part.steps(),
            inputs: &NoProject,
            model: Some(self.model),
            sizes: StartSizes {
                last: &last,
                side: sides.reduce(f64::min),
                rounding: ROUNDING,
            },
            sheet,
        };
        inputs::start(&mut operation, &start);
        take(&mut operation)?;
        operation.place_new_picks(None, self.model.placing());
        let first = FirstPick {
            model: self.model,
            shown: self.model,
            steps: self.part.steps(),
            inputs: &NoProject,
            last: &last,
            sheet,
            rounding: ROUNDING,
        };
        inputs::size_to_first_pick(&mut operation, &first);
        NewDraft::open(self, name, operation)
    }

    /// Puts what `picks` select into `input` of `operation`, where a face or edge can't be twice.
    pub(super) fn take(
        self,
        operation: &mut ModelingOperation,
        input: StepInput,
        picks: &[Selection],
    ) -> Result<(), Error> {
        let mut refs: Vec<TopoRef> = Vec::with_capacity(picks.len());
        for pick in picks {
            let shape = self.picks.shape(pick)?;
            if refs.iter().any(|held| self.model.picks_same(held, &shape)) {
                return Err(super::input(untranslated("The same face or edge is picked twice, or two picks run together into one. Name each once.")));
            }
            refs.push(shape);
        }
        input.take(operation, refs);
        Ok(())
    }

    /// The open chain of sketch curves a click on `curve` picks.
    pub(super) fn chain(self, sketch: &Target, curve: &Target) -> Result<CurveChain, Error> {
        let (sketch, walked) = profile(self.part, self.model, sketch)?;
        let ModelingOperation::Sketch(stored) = &step(self.part, *sketch)?.operation else {
            return Err(Error::Invalid);
        };
        let curve = id(curve)?;
        if stored.entity(curve).is_none() {
            return Err(Error::Stale);
        }
        Ok(CurveChain {
            sketch: *sketch,
            curves: walked.drawn_chain(stored, curve),
        })
    }

    /// Picks `pick` into the axis or direction `input` of a step not opened yet.
    pub(super) fn take_axis(
        self,
        operation: &mut ModelingOperation,
        input: StepInput,
        pick: &AxisPick,
    ) -> Result<(), Error> {
        if let Some(reference) = self.axis(pick)? {
            input.take_axis(operation, reference, self.model);
        }
        Ok(())
    }

    /// What `pick` gives an axis input, `None` when it has no direction, which a click leaves
    /// without effect.
    pub(super) fn axis(self, pick: &AxisPick) -> Result<Option<AxisRef>, Error> {
        let reference = match pick {
            AxisPick::Origin { axis } => AxisRef::World(patterns::axis(*axis)),
            AxisPick::Edge { edge } => AxisRef::Edge(Box::new(self.picks.shape(edge)?)),
            AxisPick::Face { face } => AxisRef::Face(Box::new(self.picks.shape(face)?)),
            AxisPick::Line { sketch, line } => {
                let (sketch, _) = profile(self.part, self.model, sketch)?;
                AxisRef::SketchLine {
                    sketch: *sketch,
                    entity: id(line)?,
                }
            }
            AxisPick::Datum { step: datum } => {
                let datum = id(datum)?;
                step(self.part, datum)?;
                self.model.datum_axis(datum)
            }
        };
        let runs = self.model.axis_line(&Axis::picked(reference.clone()));
        Ok(runs.map(|_| reference))
    }

    /// The plane `pick` names, `None` for a face that is not flat, which a click leaves without
    /// effect.
    pub(super) fn plane(self, pick: &PlanePick) -> Result<Option<SketchPlane>, Error> {
        Ok(match pick {
            PlanePick::Origin { plane } => Some(super::super::sketch_edit::base(*plane)),
            PlanePick::Datum { step } => Some(self.datum(id(step)?)?),
            PlanePick::Face { face } => {
                let plane = SketchPlane::on_face(self.picks.shape(face)?);
                self.model.plane_frame(&plane).map(|_| plane)
            }
        })
    }

    /// The plane of the datum step `target`.
    pub(super) fn datum(self, target: Uuid) -> Result<SketchPlane, Error> {
        datum_plane(self.part, self.model, target)
    }
}

/// The plane of the datum step `target`.
pub fn datum_plane(
    part: &PersistentData,
    model: &BuiltModel,
    target: Uuid,
) -> Result<SketchPlane, Error> {
    let datum = step(part, target)?;
    let mut frames = model.datum_frames.iter();
    if datum.suppressed || !frames.any(|(id, _)| *id == target) {
        return Err(problem(untranslated(
            "Use a datum plane step of this Part.",
        )));
    }
    Ok(SketchPlane::Datum(target))
}

/// A new step in its open dialog.
pub(super) struct NewDraft<'a> {
    part: &'a PersistentData,
    model: &'a BuiltModel,
    id: Uuid,
    session: SessionData,
    dialog: StepDialog,
}

impl<'a> NewDraft<'a> {
    fn open(new: New<'a>, name: &str, mut operation: ModelingOperation) -> Result<Self, Error> {
        let New {
            part, model, id, ..
        } = new;
        let taken = |s: &super::Step| s.id == id || s.part_number == Some(u32::MAX);
        if part.steps().iter().any(taken) {
            return Err(Error::Invalid);
        }
        operation.place_new_picks(None, model.placing());
        let mut draft = Self {
            part,
            model,
            id,
            session: SessionData::default(),
            dialog: StepDialog::default(),
        };
        let numbers = part.steps().iter().filter_map(|s| s.part_number);
        let number = draft.tool().part_number(&operation, None, numbers);
        let mut new = StepTool::new_draft(id, name.to_owned(), operation, None, number);
        let marks = new.item.operation.bodies();
        new.item.piece_marks = marks.iter().filter_map(|b| model.piece_mark(b)).collect();
        draft.apply(StepTool::open(new))?;
        Ok(draft)
    }

    pub(super) const fn tool(&self) -> StepTool<'_> {
        StepTool::new(self.part, &self.session)
    }

    pub(super) fn operation(&self) -> Result<&ModelingOperation, Error> {
        let draft = self.tool().draft().ok_or(Error::Failed)?;
        Ok(&draft.item.operation)
    }

    fn apply(&mut self, writes: Writes) -> Result<(), Error> {
        for write in writes {
            let Write::Session(change) = write else {
                return Err(Error::Failed);
            };
            self.session.apply(change);
        }
        Ok(())
    }

    /// Makes `edits` as one undo step of the dialog, and lines up the pocket they leave.
    pub(super) fn edit(&mut self, mut edits: Vec<Tx>) -> Result<(), Error> {
        let model = self.model;
        edits.extend(self.tool().pocket_edit(&edits, || model));
        let writes = StepTool::edit(&mut self.dialog.batch, None, edits, false);
        self.apply(writes)
    }

    /// Changes the step like a pick or a switch of its dialog does.
    pub(super) fn change(
        &mut self,
        change: impl FnOnce(&mut ModelingOperation),
    ) -> Result<(), Error> {
        let mut operation = self.operation()?.clone();
        change(&mut operation);
        operation.place_new_picks(Some(self.operation()?), self.model.placing());
        self.settle(&operation)
    }

    /// Changes the step to `operation`, whose new picks the dialog brought by itself.
    pub(super) fn settle(&mut self, operation: &ModelingOperation) -> Result<(), Error> {
        self.edit(self.tool().edits(operation))
    }

    /// Picks `pick` into the axis or direction `input`.
    pub(super) fn axis(
        &mut self,
        new: New,
        input: StepInput,
        pick: &AxisPick,
    ) -> Result<(), Error> {
        let reference = new.axis(pick)?;
        self.change(|operation| match reference {
            Some(reference) => input.take_axis(operation, reference, new.model),
            None => input.clear(operation),
        })
    }

    /// Picks `pick` into the plane `input`.
    pub(super) fn plane(
        &mut self,
        new: New,
        input: StepInput,
        pick: &PlanePick,
    ) -> Result<(), Error> {
        let plane = new.plane(pick)?;
        self.change(|operation| match plane {
            Some(plane) => input.take_plane(operation, plane, new.model),
            None => input.clear(operation),
        })
    }

    pub(super) fn switch(&mut self, switch: StepSwitch) -> Result<(), Error> {
        self.change(|operation| switch.set(operation))
    }

    /// Types `value` into the field of `number`, in the unit the field shows.
    pub(super) fn number(&mut self, number: Number, value: f64) -> Result<(), Error> {
        let operation = self.operation()?;
        if !Number::of(operation).contains(&number) {
            return Err(Error::Design(format!(
                "{} {}.",
                untranslated("With these inputs the step has no"),
                number.label_in(operation)
            )));
        }
        if let Some(refusal) = number.refusal(operation, value) {
            return Err(problem(refusal));
        }
        let typed = self.tool().with_number(number, value);
        let edits = self.tool().edits(&typed.ok_or(Error::Failed)?);
        self.edit(edits)
    }

    /// Types those of `numbers` the command gives.
    pub(super) fn numbers<const N: usize>(
        &mut self,
        numbers: [(Number, Option<f64>); N],
    ) -> Result<(), Error> {
        for (number, value) in numbers {
            if let Some(value) = value {
                self.number(number, value)?;
            }
        }
        Ok(())
    }

    /// Accepts the step, refused like by its dialog while it misses a pick.
    pub(super) fn accept(self) -> Result<Vec<Tx>, Error> {
        if let Some(refusal) = self.tool().refusal(&self.dialog) {
            return Err(Error::Design(refusal.into_owned()));
        }
        let writes = self.tool().accept().into_persistent();
        if !matches!(&writes[..], [Tx::Create(created)] if created.id == self.id) {
            return Err(Error::Failed);
        }
        Ok(writes)
    }
}
