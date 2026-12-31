//! A datum plane, axis or point made from picks and from steps and sketches named by ID.
use super::{
    create_feature, id, json, problem, step, Edit, Error, PersistentData, Tx, Value, ORDER,
};
use crate::input;
use crate::inspection::same_name;
use crate::sketch_edit::base as origin_plane;
use design_commands::{
    datum::{Datum, DatumInput, DatumKind as Kind},
    part_edit::Axis as OriginAxis,
    Selection, SelectionKind,
};
use modeling_module::{
    number::{Input, Number},
    operation::{
        datum::{DatumKind, DatumPlane},
        datum_axis::DatumAxis,
        datum_point::DatumPoint,
        pattern::{Axis, AxisRef, WorldAxis},
        point::PointRef,
        sketch::{PlaneFrame, SketchPlane},
        ModelingOperation,
    },
    persistent_data::{BuiltModel, Step},
    session_data::SessionData,
    tool::{datum, StepDialog, StepTool},
    topo::name::{GeometryKey, SubshapeKind, TopoRef},
};
use module::{tool::Write, DataSection};
use nalgebra::{Point3, Vector3};
use texts::untranslated;
use uuid::Uuid;

/// Finds the face, edge or vertex of a selection.
pub(super) type Pick<'a> = &'a dyn Fn(&Selection, SubshapeKind) -> Result<TopoRef, Error>;

/// Where a pick lies. How far a face or edge reaches there says nothing about a datum on it.
#[derive(Clone, Copy)]
enum Place {
    Plane {
        origin: Point3<f64>,
        normal: Vector3<f64>,
    },
    /// The axis of a face or the line of an edge, with the radius of a cylinder.
    Line {
        origin: Point3<f64>,
        direction: Vector3<f64>,
        radius: f64,
    },
    Point(Point3<f64>),
}

impl Place {
    /// How far apart two places may lie that are the same, in mm and as a sine.
    const SAME: f64 = 1e-6;

    fn plane(model: &BuiltModel, face: &TopoRef) -> Option<Self> {
        let hint = frame_hint(face);
        let frame = model.face_frame(face, &hint)?;
        Some(Self::Plane {
            origin: frame.origin,
            normal: frame.normal,
        })
    }

    fn line(model: &BuiltModel, reference: AxisRef) -> Option<Self> {
        let radius = match &reference {
            AxisRef::Face(face) => match face.fingerprint.geometry {
                GeometryKey::Cylinder { radius, .. } => radius,
                _ => 0.,
            },
            _ => 0.,
        };
        let (origin, direction) = model.axis_line(&Axis::picked(reference))?;
        Some(Self::Line {
            origin: origin.into(),
            direction: direction.into(),
            radius,
        })
    }

    fn is(self, other: Self) -> bool {
        match (self, other) {
            (
                Self::Plane { origin, normal },
                Self::Plane {
                    origin: at,
                    normal: way,
                },
            ) => {
                normal.dot(&way) > 0.
                    && normal.cross(&way).norm() < Self::SAME
                    && normal.dot(&(at - origin)).abs() < Self::SAME
            }
            (
                Self::Line {
                    origin,
                    direction,
                    radius,
                },
                Self::Line {
                    origin: at,
                    direction: way,
                    radius: other,
                },
            ) => {
                direction.cross(&way).norm() < Self::SAME
                    && direction.cross(&(at - origin)).norm() < Self::SAME
                    && (radius - other).abs() < Self::SAME
            }
            (Self::Point(point), Self::Point(at)) => (at - point).norm() < Self::SAME,
            _ => false,
        }
    }
}

const fn frame_hint(face: &TopoRef) -> PlaneFrame {
    PlaneFrame::new(face.fingerprint.centroid, [1.0, 0.0, 0.0])
}

/// What a datum is made from.
pub(super) struct Inputs<'a> {
    /// The model the datum is read from: the Part before the steps after it.
    pub(super) model: &'a BuiltModel,
    /// The finished model, which the picks are of.
    pub(super) shown: &'a BuiltModel,
    pub(super) pick: Pick<'a>,
}

impl<'a> Inputs<'a> {
    /// The inputs of a command that names none by a pick.
    pub(super) fn without_picks(model: &'a BuiltModel) -> Self {
        Self {
            model,
            shown: model,
            pick: &|_, _| Err(Error::Invalid),
        }
    }

    /// The pick as the datum finds it, whose place is read by `place`. A later step can have made
    /// it or moved it, and then the datum would not lie where the pick was seen.
    fn picked(
        &self,
        pick: &Selection,
        kind: SubshapeKind,
        place: impl Fn(&BuiltModel, &TopoRef) -> Option<Place>,
    ) -> Result<TopoRef, Error> {
        let picked = (self.pick)(pick, kind)?;
        if std::ptr::eq(self.model, self.shown) {
            return Ok(picked);
        }
        let found = same_name(self.model, &picked).ok_or_else(|| {
            problem(untranslated("A later step makes one of the picks, so it is not there yet at this datum. Pick geometry from before the datum, reorder the datum behind that step or make a new datum."))
        })?;
        match (place(self.shown, &picked), place(self.model, &found)) {
            (Some(seen), Some(there)) if seen.is(there) => Ok(found),
            // It is no input of this kind, which the caller explains.
            (None, None) => Ok(found),
            _ => Err(problem(untranslated("A later step moves or changes one of the picks, so it lies elsewhere at this datum. Pick geometry that stays in place, reorder the datum behind that step or make a new datum."))),
        }
    }

    fn face(&self, pick: &Selection) -> Result<TopoRef, Error> {
        self.picked(pick, SubshapeKind::Face, |model, face| {
            Place::line(model, AxisRef::Face(Box::new(face.clone())))
        })
    }

    fn corner(
        &self,
        pick: &Selection,
        kind: SubshapeKind,
        point: fn(Box<TopoRef>) -> PointRef,
    ) -> Result<PointRef, Error> {
        let picked = self.picked(pick, kind, |model, picked| {
            let at = model.point_at(&point(Box::new(picked.clone())))?;
            Some(Place::Point(at))
        })?;
        Ok(point(Box::new(picked)))
    }

    fn has_plane(&self, step: Uuid) -> bool {
        self.model.datum_frames.iter().any(|(id, _)| *id == step)
    }

    fn plane(&self, input: &DatumInput) -> Result<SketchPlane, Error> {
        Ok(match input {
            DatumInput::Plane { plane } => origin_plane(*plane),
            DatumInput::Datum { step } => {
                let step = id(step)?;
                if !self.has_plane(step) {
                    return Err(problem(untranslated("This step makes no datum plane.")));
                }
                SketchPlane::Datum(step)
            }
            DatumInput::Pick { pick } => {
                let reference = self.picked(pick, SubshapeKind::Face, Place::plane)?;
                let frame_hint = frame_hint(&reference);
                if self.model.face_frame(&reference, &frame_hint).is_none() {
                    return Err(problem(untranslated("Pick a flat face as the plane.")));
                }
                SketchPlane::Face {
                    reference: Box::new(reference),
                    frame_hint,
                }
            }
            DatumInput::Axis { .. } | DatumInput::SketchItem { .. } => return Err(unfit()),
        })
    }

    /// The line picked into a field that holds `held`.
    fn line(&self, held: Option<&Axis>, input: &DatumInput) -> Result<Axis, Error> {
        let reference = match input {
            DatumInput::Axis { axis } => AxisRef::World(match axis {
                OriginAxis::X => WorldAxis::X,
                OriginAxis::Y => WorldAxis::Y,
                OriginAxis::Z => WorldAxis::Z,
            }),
            DatumInput::Datum { step } => {
                let step = id(step)?;
                if self.has_plane(step) {
                    AxisRef::Datum(step)
                } else {
                    AxisRef::DatumAxis(step)
                }
            }
            DatumInput::SketchItem { sketch, item } => AxisRef::SketchLine {
                sketch: id(sketch)?,
                entity: id(item)?,
            },
            DatumInput::Pick { pick } if pick.kind == SelectionKind::Edge => {
                let edge = self.picked(pick, SubshapeKind::Edge, |model, edge| {
                    Place::line(model, AxisRef::Edge(Box::new(edge.clone())))
                })?;
                AxisRef::Edge(Box::new(edge))
            }
            DatumInput::Pick { pick } => AxisRef::Face(Box::new(self.face(pick)?)),
            DatumInput::Plane { .. } => return Err(unfit()),
        };
        let picked = Axis::picked(reference.clone());
        if self.model.axis_line(&picked).is_none() {
            return Err(problem(untranslated(
                "Pick a straight or circular edge, a flat or round face, a line of a sketch or a datum axis or plane.",
            )));
        }
        Ok(held.map_or(picked, |held| self.model.repicked_axis(held, reference)))
    }

    fn point(&self, input: &DatumInput) -> Result<PointRef, Error> {
        let picked = match input {
            DatumInput::Pick { pick } if pick.kind == SelectionKind::Edge => {
                self.corner(pick, SubshapeKind::Edge, PointRef::CircleCenter)?
            }
            DatumInput::Pick { pick } => {
                self.corner(pick, SubshapeKind::Vertex, PointRef::Vertex)?
            }
            DatumInput::SketchItem { sketch, item } => PointRef::SketchPoint {
                sketch: id(sketch)?,
                point: id(item)?,
            },
            DatumInput::Datum { step } => PointRef::Datum(id(step)?),
            DatumInput::Plane { .. } | DatumInput::Axis { .. } => return Err(unfit()),
        };
        if self.model.point_at(&picked).is_none() {
            return Err(problem(untranslated(
                "Pick a corner, a circular edge, a point of a sketch or a datum point.",
            )));
        }
        Ok(self.model.with_neighbors(&picked))
    }

    fn points(&self, inputs: &[DatumInput]) -> Result<Vec<PointRef>, Error> {
        inputs.iter().map(|input| self.point(input)).collect()
    }

    /// The base plane and kind `asked` for, with the picks as they are and with the angle and the
    /// flips of `held` where that is a datum of the same kind.
    #[allow(clippy::too_many_lines, reason = "one arm per kind")]
    fn made(&self, asked: &Datum<'_>, held: &DatumPlane) -> Result<DatumPlane, Error> {
        let mut made = held.clone();
        let kept = kind_of(&held.kind) == asked.kind;
        let fresh = |kind| if kept { held.kind.clone() } else { kind };
        made.kind = match (asked.kind, asked.inputs) {
            (Kind::OffsetPlane, [base]) => {
                made.base = self.plane(base)?;
                DatumKind::Offset
            }
            (Kind::AnglePlane, [base, line]) => {
                made.base = self.plane(base)?;
                let angle = match held.kind {
                    DatumKind::Angle { angle, .. } => angle,
                    _ => 0.,
                };
                let axis = Some(self.line(held_line(kept, held), line)?);
                DatumKind::Angle { axis, angle }
            }
            (Kind::MidwayPlane, [first, second]) => {
                made.base = self.plane(first)?;
                let second = Some(self.plane(second)?);
                DatumKind::Midway { second }
            }
            (Kind::PointsPlane, picked) => {
                let points = self.points(picked)?;
                let flip = matches!(held.kind, DatumKind::Points { flip: true, .. });
                DatumKind::Points { points, flip }
            }
            (Kind::LineAndPointPlane, [line, point]) => {
                let along = match held.kind {
                    DatumKind::LineAndPoint { along, .. } => along,
                    _ => None,
                };
                DatumKind::LineAndPoint {
                    line: Some(self.line(held_line(kept, held), line)?),
                    point: Some(self.point(point)?),
                    along,
                }
            }
            (Kind::TangentPlane, [cylinder, base @ ..]) => {
                let DatumInput::Pick { pick } = cylinder else {
                    return Err(unfit());
                };
                let picked = self.face(pick)?;
                if !datum::is_cylinder(self.model, &picked) {
                    return Err(problem(untranslated("Pick a cylindrical face.")));
                }
                match base {
                    [base] => made.base = self.plane(base)?,
                    _ if kept => {}
                    _ => made.base = SketchPlane::default(),
                }
                let mut kind = fresh(DatumKind::Tangent {
                    face: None,
                    angle: 0.,
                    flip: false,
                    along: None,
                });
                if let DatumKind::Tangent { face, .. } = &mut kind {
                    *face = Some(Box::new(picked));
                }
                kind
            }
            (Kind::LineAxis, [line]) => {
                let along = match held.kind {
                    DatumKind::Axis(DatumAxis::Line { along, .. }) => along,
                    _ => None,
                };
                let line = Some(self.line(held_line(kept, held), line)?);
                DatumKind::Axis(DatumAxis::Line { line, along })
            }
            (Kind::PointsAxis, picked) => {
                let points = self.points(picked)?;
                let flip = matches!(
                    held.kind,
                    DatumKind::Axis(DatumAxis::Points { flip: true, .. })
                );
                DatumKind::Axis(DatumAxis::Points { points, flip })
            }
            (Kind::PlanesAxis, [first, second]) => {
                made.base = self.plane(first)?;
                let picked = Some(self.plane(second)?);
                let mut kind = fresh(DatumKind::Axis(DatumAxis::Planes {
                    second: None,
                    along: None,
                    flip: false,
                }));
                if let DatumKind::Axis(DatumAxis::Planes { second, .. }) = &mut kind {
                    *second = picked;
                }
                kind
            }
            (Kind::Point, [point]) => {
                let point = Some(self.point(point)?);
                DatumKind::Point(DatumPoint::At { point })
            }
            (Kind::LinesPoint, [first, second]) => DatumKind::Point(DatumPoint::Lines {
                first: Some(self.line(None, first)?),
                second: Some(self.line(None, second)?),
            }),
            (Kind::LineAndPlanePoint, [line, plane]) => {
                made.base = self.plane(plane)?;
                let line = Some(self.line(None, line)?);
                DatumKind::Point(DatumPoint::LineAndPlane { line })
            }
            _ => return Err(unfit()),
        };
        Ok(made)
    }
}

fn unfit() -> Error {
    input(untranslated("An input does not fit its place in this kind of datum. The guide lists what each kind takes, in order."))
}

/// The line a datum of a kind that is `kept` has in its first line field.
fn held_line(kept: bool, held: &DatumPlane) -> Option<&Axis> {
    held.kind.line().filter(|_| kept)
}

/// The kind a command calls a datum.
const fn kind_of(kind: &DatumKind) -> Kind {
    match kind {
        DatumKind::Offset => Kind::OffsetPlane,
        DatumKind::Angle { .. } => Kind::AnglePlane,
        DatumKind::Midway { .. } => Kind::MidwayPlane,
        DatumKind::Points { .. } => Kind::PointsPlane,
        DatumKind::LineAndPoint { .. } => Kind::LineAndPointPlane,
        DatumKind::Tangent { .. } => Kind::TangentPlane,
        DatumKind::Axis(DatumAxis::Line { .. }) => Kind::LineAxis,
        DatumKind::Axis(DatumAxis::Points { .. }) => Kind::PointsAxis,
        DatumKind::Axis(DatumAxis::Planes { .. }) => Kind::PlanesAxis,
        DatumKind::Point(DatumPoint::At { .. }) => Kind::Point,
        DatumKind::Point(DatumPoint::Lines { .. }) => Kind::LinesPoint,
        DatumKind::Point(DatumPoint::LineAndPlane { .. }) => Kind::LineAndPlanePoint,
    }
}

/// Turns `made` around.
const fn turn(made: &mut DatumPlane) {
    match &mut made.kind {
        DatumKind::Points { flip, .. }
        | DatumKind::Tangent { flip, .. }
        | DatumKind::LineAndPoint {
            line: Some(Axis { flip, .. }),
            ..
        }
        | DatumKind::Axis(
            DatumAxis::Points { flip, .. }
            | DatumAxis::Planes { flip, .. }
            | DatumAxis::Line {
                line: Some(Axis { flip, .. }),
                ..
            },
        ) => *flip = !*flip,
        _ => {}
    }
}

/// The offset or angle of a datum, which none has more than one of.
fn own_number(datum: &ModelingOperation) -> Option<Number> {
    Number::of(datum).first().copied()
}

/// The datum `asked` for in place of `held`, as the dialog settles its picks. A new one has no
/// `saved` step.
fn datum_of(
    asked: &Datum<'_>,
    held: &DatumPlane,
    saved: Option<&DatumPlane>,
    inputs: &Inputs<'_>,
) -> Result<ModelingOperation, Error> {
    let mut made = inputs.made(asked, held)?;
    let base = made.base.clone();
    datum::settle(&mut made, held, saved, inputs.model);
    // The command names this plane itself, where the dialog goes by what the datum was.
    if asked.kind == Kind::TangentPlane && asked.inputs.len() > 1 {
        made.base = base;
    }
    if asked.flip {
        turn(&mut made);
    }
    if datum::missing(&made).is_some() {
        return Err(Error::Invalid);
    }
    let mut operation = ModelingOperation::Datum(made);
    if let Some(value) = asked.value() {
        let number = own_number(&operation).ok_or(Error::Invalid)?;
        number.set(&mut operation, value);
    }
    Ok(operation)
}

/// What a command reports of the datum it made.
fn report(step: Uuid, operation: &ModelingOperation) -> Value {
    let ModelingOperation::Datum(made) = operation else {
        return json!({ "object": step });
    };
    let makes = match made.kind {
        DatumKind::Axis(_) => "axis",
        DatumKind::Point(_) => "point",
        _ => "plane",
    };
    json!({"object":step,"datum":makes})
}

/// Changes the datum `s` to `asked` like its dialog.
fn change(
    part: &PersistentData,
    s: &Step,
    asked: &Datum<'_>,
    inputs: &Inputs<'_>,
) -> Result<(Vec<Tx>, ModelingOperation), Error> {
    let ModelingOperation::Datum(held) = &s.operation else {
        return Err(problem(untranslated("This step is no datum.")));
    };
    if s.suppressed {
        return Err(input(untranslated(
            "This step is suppressed. Turn it on with suppress before changing it.",
        )));
    }
    let place = |id| part.steps().iter().position(|s| s.id == id);
    let own = place(s.id);
    for input in asked.inputs {
        let (DatumInput::Datum { step } | DatumInput::SketchItem { sketch: step, .. }) = input
        else {
            continue;
        };
        if place(id(step)?) >= own {
            return Err(problem(ORDER));
        }
    }
    let mut session = SessionData::default();
    for write in StepTool::open(StepTool::edit_draft(s.clone())) {
        let Write::Session(change) = write else {
            return Err(Error::Failed);
        };
        session.apply(change);
    }
    let tool = StepTool::new(part, &session);
    let operation = datum_of(asked, held, Some(held), inputs)?;
    let mut dropped = vec![];
    if let Some(number) = own_number(&operation) {
        let kept = kind_of(&held.kind) == asked.kind;
        match asked.value() {
            None if !kept => {
                return Err(problem(untranslated(
                    "Another kind of datum needs its offset or angle.",
                )));
            }
            Some(_) if kept && s.formula(&Input::Number(number)).is_some() => {
                return Err(problem(untranslated(
                    "Replace the formula explicitly or edit its parameter.",
                )));
            }
            Some(value) if number.refusal(&operation, value).is_some() => {
                return Err(problem(untranslated(
                    "This feature has an out of range input.",
                )));
            }
            // A formula from when it was of this kind before would come back in place of the value.
            Some(_) => dropped = tool.dropped_expressions(&[number]),
            None => {}
        }
    }
    let mut edits = tool.edits(&operation);
    if edits.is_empty() {
        return Err(problem(untranslated(
            "The datum is made like this already.",
        )));
    }
    edits.extend(dropped);
    let mut dialog = StepDialog::default();
    for write in StepTool::edit(&mut dialog.batch, None, edits, false) {
        let Write::Session(change) = write else {
            return Err(Error::Failed);
        };
        session.apply(change);
    }
    let tool = StepTool::new(part, &session);
    if let Some(refusal) = tool.refusal(&dialog) {
        return Err(Error::Input(refusal.into_owned()));
    }
    Ok((tool.accept().into_persistent(), operation))
}

/// Makes or changes the datum of `edit`.
pub(super) fn plan(
    part: &PersistentData,
    inputs: &Inputs<'_>,
    edit: &Edit,
    seed: Uuid,
) -> Result<(Uuid, Vec<Tx>, Value), Error> {
    let asked = edit.datum().ok_or(Error::Invalid)?;
    match edit {
        Edit::Datum { name, .. } => {
            let operation = datum_of(&asked, &DatumPlane::default(), None, inputs)?;
            let result = report(seed, &operation);
            Ok((seed, create_feature(part, seed, name, operation)?, result))
        }
        Edit::EditDatum { step: held, .. } => {
            let s = step(part, id(held)?)?;
            let (writes, operation) = change(part, s, &asked, inputs)?;
            Ok((s.id, writes, report(s.id, &operation)))
        }
        _ => Err(Error::Invalid),
    }
}
