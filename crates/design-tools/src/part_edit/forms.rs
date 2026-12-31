//! The steps with a form of their own: Split, Rib, Coil, Thread, Gear and Lid.
use super::super::wire::part_edit::{
    CoilRise, CoilSection, GearCenter, GearForm, PlanePick, RibSide, ThreadForm, ThreadRun,
};
use super::{
    dialog::{unknown_size, New, NewDraft},
    id, mode, profile, solids, Edit, Error, ModelingOperation, Tx,
};
use modeling_module::{
    number::Number,
    operation::{
        coil::{self, Coil},
        extrude::{ExtrudeMode, RegionSelection},
        gear::{self, Gear, GearType},
        hole_size::HoleStandard,
        lid::Lid,
        rib::{self, Rib},
        sketch::SketchPlane,
        split::Split,
        thread_step::{ByHand, ThreadKind, ThreadSize, ThreadStep},
    },
    tool::{
        coil::{set_section, take_regions, CoilInput, CoilSwitch, SizeKind},
        gear::{take_center, GearSwitch},
        inputs::{self, StepInput, StepSwitch},
        kind::Only,
        last_sizes::Sizes,
        lid::LidSwitch,
        rib::{take_curve, RibSwitch},
        split,
        thread::{self, ThreadSwitch},
    },
};

/// Refuses like a dialog without the pick of `input` does.
fn missing(input: StepInput, operation: &ModelingOperation) -> Error {
    Error::Design(input.hint(operation).into_owned())
}

fn split(new: New, name: &str, bodies: &[super::Target], by: &PlanePick) -> Result<Vec<Tx>, Error> {
    let operation = ModelingOperation::Split(Split::default());
    let bodies = bodies
        .iter()
        .map(|target| solids::body(new.part, new.model, target))
        .collect::<Result<Vec<_>, _>>()?;
    let draft = new.open(name, operation, |operation| {
        // Every face cuts, also a round one, which gives no plane.
        let plane = match by {
            PlanePick::Face { face } => Some(SketchPlane::on_face(new.picks.shape(face)?)),
            PlanePick::Origin { .. } | PlanePick::Datum { .. } => new.plane(by)?,
        };
        if let ModelingOperation::Split(split) = operation {
            split.bodies = bodies;
            if let Some(plane) = plane {
                split::take_plane(split, plane);
            }
        }
        Ok(())
    })?;
    draft.accept()
}

fn rib(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::Rib {
        name,
        sketch,
        curve,
        thickness_mm,
        side,
        flip,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let curve = new.chain(sketch, curve)?;
    let operation = ModelingOperation::Rib(Rib::default());
    let mut draft = new.open(name, operation, |operation| {
        if let ModelingOperation::Rib(rib) = operation {
            rib.curve = curve;
            take_curve(rib, None, new.model);
        }
        Ok(())
    })?;
    draft.switch(StepSwitch::Rib(RibSwitch::Side(match side {
        RibSide::Both => rib::RibSide::Both,
        RibSide::One => rib::RibSide::One,
        RibSide::Other => rib::RibSide::Other,
    })))?;
    draft.numbers([(Number::Thickness, *thickness_mm)])?;
    if *flip {
        let flipped = matches!(draft.operation()?, ModelingOperation::Rib(rib) if rib.flipped);
        draft.switch(StepSwitch::Rib(RibSwitch::Flipped(!flipped)))?;
    }
    draft.accept()
}

fn coil(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::Coil {
        name,
        mode: choice,
        axis,
        section,
        revolutions,
        rise,
        flip,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let (kind, sketch, sizes) = match section {
        CoilSection::Circle {
            diameter_mm,
            coil_diameter_mm,
        } => (
            coil::CoilSection::Circle,
            None,
            [Some(*diameter_mm), *coil_diameter_mm],
        ),
        CoilSection::Square {
            side_mm,
            coil_diameter_mm,
        } => (
            coil::CoilSection::Square,
            None,
            [Some(*side_mm), *coil_diameter_mm],
        ),
        CoilSection::Sketch { sketch } => {
            let (sketch, _) = profile(new.part, new.model, sketch)?;
            (coil::CoilSection::Sketch, Some(*sketch), [None, None])
        }
    };
    let operation = ModelingOperation::Coil(Coil::default());
    let mut draft = new.open(name, operation, |operation| {
        if let ModelingOperation::Coil(coil) = operation {
            set_section(coil, kind, None);
            if let Some(sketch) = sketch {
                take_regions(coil, sketch, RegionSelection::All);
            }
        }
        inputs::set_mode(operation, mode(*choice), false);
        new.take_axis(operation, StepInput::Coil(CoilInput::Axis), axis)
    })?;
    let [size, diameter] = sizes;
    draft.numbers([
        (Number::Diameter, diameter),
        (Number::SectionSize, size),
        (Number::Revolutions, Some(*revolutions)),
    ])?;
    let (by, number, value) = match rise {
        CoilRise::Pitch { pitch_mm } => (SizeKind::Pitch, Number::Pitch, *pitch_mm),
        CoilRise::Height { height_mm } => (SizeKind::Height, Number::Height, *height_mm),
    };
    draft.switch(StepSwitch::Coil(CoilSwitch::SizeBy(by)))?;
    draft.number(number, value)?;
    if *flip {
        draft.switch(StepSwitch::Coil(CoilSwitch::Flipped(true)))?;
    }
    draft.accept()
}

fn screw(name: &str) -> Result<ThreadSize, Error> {
    let size = ThreadSize::metric(name);
    if size.row().is_none() {
        return Err(unknown_size(HoleStandard::IsoMetric));
    }
    Ok(size)
}

fn form(draft: &mut NewDraft, new: New, form: &ThreadForm) -> Result<(), Error> {
    let (kind, size) = match form {
        ThreadForm::Screw { size } => (ThreadKind::Screw, Some(screw(size)?)),
        ThreadForm::Custom { .. } => (ThreadKind::Screw, None),
        ThreadForm::JarLid {} => (ThreadKind::JarLid, None),
    };
    draft.change(|operation| {
        let ModelingOperation::Thread(thread) = operation else {
            return;
        };
        if thread.kind != kind {
            let wall = thread.faces.first();
            let wall = wall.and_then(|face| new.model.round_wall(face));
            let last = Sizes::default();
            thread::set_kind(thread, kind, wall, &mut ByHand::default(), &last);
        }
        if kind == ThreadKind::Screw {
            thread.pick_size(size);
        }
    })?;
    if let ThreadForm::Custom {
        diameter_mm,
        pitch_mm,
    } = form
    {
        draft.number(Number::Diameter, *diameter_mm)?;
        draft.number(Number::Pitch, *pitch_mm)?;
    }
    Ok(())
}

fn thread(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::Thread {
        name,
        faces,
        form: chosen,
        run,
        play_mm,
        left_handed,
        flip,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let input = StepInput::Thread(Only);
    let operation = ModelingOperation::Thread(ThreadStep::default());
    let mut draft = new.open(name, operation, |operation| {
        new.take(operation, input, faces)?;
        let round = |face| new.model.round_wall(face).is_some();
        if !input.held(operation).iter().all(round) {
            return Err(missing(input, operation));
        }
        Ok(())
    })?;
    if let Some(chosen) = chosen {
        form(&mut draft, new, chosen)?;
    }
    if let Some(run) = run {
        let whole = matches!(run, ThreadRun::WholeFace {});
        draft.change(|operation| {
            if let ModelingOperation::Thread(thread) = operation {
                thread::set_whole_face(thread, whole, None);
            }
        })?;
        if let ThreadRun::Distance { length_mm } = run {
            draft.number(Number::ThreadLength, *length_mm)?;
        }
    }
    draft.numbers([(Number::Play, *play_mm)])?;
    for (on, switch) in [
        (*left_handed, ThreadSwitch::LeftHanded(true)),
        (*flip, ThreadSwitch::Flipped(true)),
    ] {
        if on {
            draft.switch(StepSwitch::Thread(switch))?;
        }
    }
    draft.accept()
}

fn center(new: New, center: &GearCenter) -> Result<gear::GearCenter, Error> {
    Ok(match center {
        GearCenter::Origin {} => gear::GearCenter::Origin,
        GearCenter::Face { face } => gear::GearCenter::Face(new.picks.shape(face)?),
        GearCenter::Edge { edge } => gear::GearCenter::Edge(new.picks.shape(edge)?),
        GearCenter::Point { sketch, point } => {
            let (sketch, drawn) = profile(new.part, new.model, sketch)?;
            let point = id(point)?;
            if !drawn.points.iter().any(|(drawn, _)| *drawn == point) {
                return Err(Error::Stale);
            }
            gear::GearCenter::Point {
                sketch: *sketch,
                point,
            }
        }
    })
}

fn gear(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::Gear {
        name,
        new_body,
        center: at,
        form,
        teeth,
        module_mm,
        width_mm,
        play_mm,
        turn_deg,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let at = center(new, at)?;
    let operation = ModelingOperation::Gear(Gear::default());
    let mut draft = new.open(name, operation, |operation| {
        if let ModelingOperation::Gear(gear) = operation {
            take_center(gear, at);
        }
        let mode = [ExtrudeMode::Add, ExtrudeMode::NewBody][usize::from(*new_body)];
        inputs::set_mode(operation, mode, false);
        Ok(())
    })?;
    let (kind, back) = match form {
        GearForm::Outside {} => (GearType::Outside, None),
        GearForm::Ring { rim_mm } => (GearType::Ring, *rim_mm),
        GearForm::Rack { back_mm } => (GearType::Rack, *back_mm),
    };
    draft.switch(StepSwitch::Gear(GearSwitch::Type(kind)))?;
    draft.numbers([
        (Number::Teeth, Some(f64::from(*teeth))),
        (Number::Module, Some(*module_mm)),
        (Number::Width, Some(*width_mm)),
        (Number::Back, back),
        (Number::Play, *play_mm),
        (Number::Turn, Some(*turn_deg)),
    ])?;
    draft.accept()
}

fn lid(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::Lid {
        name,
        rim,
        thickness_mm,
        lip_height_mm,
        lip_thickness_mm,
        gap_mm,
        snap_mm,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let rim = new.picks.shape(rim)?;
    let operation = ModelingOperation::Lid(Lid::default());
    let mut draft = new.open(name, operation, |operation| {
        if let ModelingOperation::Lid(lid) = operation {
            lid.rim = Some(rim);
        }
        Ok(())
    })?;
    if snap_mm.is_some() {
        draft.switch(StepSwitch::Lid(LidSwitch::Snap(true)))?;
    }
    draft.numbers([
        (Number::Thickness, *thickness_mm),
        (Number::LipHeight, *lip_height_mm),
        (Number::LipThickness, *lip_thickness_mm),
        (Number::Gap, *gap_mm),
        (Number::SnapSize, *snap_mm),
    ])?;
    draft.accept()
}

pub(super) fn create(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    match edit {
        Edit::Split {
            name,
            body_steps,
            by,
        } => split(new, name, body_steps, by),
        Edit::Rib { .. } => rib(new, edit),
        Edit::Coil { .. } => coil(new, edit),
        Edit::Thread { .. } => thread(new, edit),
        Edit::Gear { .. } => gear(new, edit),
        Edit::Lid { .. } => lid(new, edit),
        _ => Err(Error::Invalid),
    }
}
