//! The sheet metal steps: Contour flange, Flange and Convert to sheet.
use super::super::wire::part_edit::{FlangePosition, Relief, WidthSide};
use super::{dialog::New, mode, Edit, Error, ModelingOperation, Tx};
use modeling_module::{
    number::Number,
    operation::{
        contour_flange::{self, ContourFlange},
        convert_to_sheet::ConvertToSheet,
        flange::{self, Flange},
    },
    tool::{
        contour_flange::{settle, ContourFlangeSwitch},
        convert_to_sheet::{self, ConvertInput},
        flange::FlangeSwitch,
        inputs::{self, StepInput, StepSwitch},
        kind::Only,
    },
};

fn contour(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::ContourFlange {
        name,
        mode: choice,
        sketch,
        curve,
        width_mm,
        side,
        thickness_mm,
        bend_radius_mm,
        flip,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let curve = new.chain(sketch, curve)?;
    let operation = ModelingOperation::ContourFlange(ContourFlange::default());
    let mut draft = new.open(name, operation, |operation| {
        if let ModelingOperation::ContourFlange(flange) = operation {
            flange.curve = curve;
            settle(flange, None, new.model);
        }
        inputs::set_mode(operation, mode(*choice), false);
        Ok(())
    })?;
    let side = ContourFlangeSwitch::Side(match side {
        WidthSide::One => contour_flange::WidthSide::One,
        WidthSide::Symmetric => contour_flange::WidthSide::Symmetric,
        WidthSide::Other => contour_flange::WidthSide::Other,
    });
    draft.switch(StepSwitch::ContourFlange(side))?;
    draft.numbers([
        (Number::Width, Some(*width_mm)),
        (Number::Thickness, *thickness_mm),
        (Number::BendRadius, *bend_radius_mm),
    ])?;
    if *flip {
        let right =
            matches!(draft.operation()?, ModelingOperation::ContourFlange(f) if f.lies_right());
        let turned = ContourFlangeSwitch::LiesRight(!right);
        draft.switch(StepSwitch::ContourFlange(turned))?;
    }
    draft.accept()
}

fn flange(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::Flange {
        name,
        edges,
        length_mm,
        angle_deg,
        bend_radius_mm,
        position,
        start_inset_mm,
        end_inset_mm,
        relief,
        corner_gap_mm,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let operation = ModelingOperation::Flange(Flange::default());
    let mut draft = new.open(name, operation, |operation| {
        new.take(operation, StepInput::Flange(Only), edges)
    })?;
    let position = FlangeSwitch::Position(match position {
        FlangePosition::Beyond => flange::FlangePosition::Beyond,
        FlangePosition::Flush => flange::FlangePosition::Flush,
    });
    draft.switch(StepSwitch::Flange(position))?;
    draft.numbers([
        (Number::Length, Some(*length_mm)),
        (Number::BendAngle, *angle_deg),
        (Number::BendRadius, *bend_radius_mm),
        (Number::StartInset, *start_inset_mm),
        (Number::EndInset, *end_inset_mm),
        (Number::CornerGap, *corner_gap_mm),
    ])?;
    if let Some(relief) = relief {
        let (kind, sizes) = match relief {
            Relief::None {} => (flange::Relief::None, [None, None]),
            Relief::Square { width_mm, depth_mm } => {
                (flange::Relief::Square, [*width_mm, *depth_mm])
            }
            Relief::Round { width_mm, depth_mm } => (flange::Relief::Round, [*width_mm, *depth_mm]),
        };
        draft.switch(StepSwitch::Flange(FlangeSwitch::Relief(kind)))?;
        let [width, depth] = sizes;
        draft.numbers([(Number::ReliefWidth, width), (Number::ReliefDepth, depth)])?;
    }
    draft.accept()
}

fn convert(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    let Edit::ConvertToSheet {
        name,
        face,
        bends,
        bend_radius_mm,
        corner_gap_mm,
        relief_mm,
    } = edit
    else {
        return Err(Error::Invalid);
    };
    let face = new.picks.shape(face)?;
    let picked = bends.as_deref().unwrap_or_default();
    let operation = ModelingOperation::ConvertToSheet(ConvertToSheet::default());
    let mut draft = new.open(name, operation, |operation| {
        let ModelingOperation::ConvertToSheet(convert) = operation else {
            return Err(Error::Failed);
        };
        convert_to_sheet::take_face(convert, face.clone());
        Ok(())
    })?;
    let mut settled = draft.operation()?.clone();
    let edges = StepInput::ConvertToSheet(ConvertInput::Edges);
    new.take(&mut settled, edges, picked)?;
    if let ModelingOperation::ConvertToSheet(convert) = &mut settled {
        let asked = convert.bends.clone();
        if let Some(sheet) = new.model.hollow_sheet(&face) {
            convert_to_sheet::settle(convert, None, &sheet);
        }
        // A click on an edge that can't bend leaves it out.
        let bends = |edge| {
            let mut held = convert.bends.iter();
            held.any(|bend| new.model.picks_same(bend, edge))
        };
        if !asked.iter().all(bends) {
            return Err(Error::Design(ConvertInput::Edges.hint().to_owned()));
        }
    }
    draft.settle(&settled)?;
    draft.numbers([
        (Number::BendRadius, *bend_radius_mm),
        (Number::CornerGap, *corner_gap_mm),
        (Number::Relief, *relief_mm),
    ])?;
    draft.accept()
}

pub(super) fn create(new: New, edit: &Edit) -> Result<Vec<Tx>, Error> {
    match edit {
        Edit::ContourFlange { .. } => contour(new, edit),
        Edit::Flange { .. } => flange(new, edit),
        Edit::ConvertToSheet { .. } => convert(new, edit),
        _ => Err(Error::Invalid),
    }
}
