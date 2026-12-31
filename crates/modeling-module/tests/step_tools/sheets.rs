//! The steps that make and bend sheets, and the Rib, which also grows from an open curve.

use super::common::fillets::cube;
use super::common::hollow::{boxed, edge_at, face_to, reference, DOWN, FRONT, T, UP};
use super::common::Stopped;
use modeling_module::operation::contour_flange::ContourFlange;
use modeling_module::operation::convert_to_sheet::ConvertToSheet;
use modeling_module::operation::flange::Flange;
use modeling_module::operation::rib::Rib;
use modeling_module::operation::sweep::CurveChain;
use modeling_module::operation::ModelingOperation as Op;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::tool::contour_flange::{self, Sheet};
use modeling_module::tool::inputs::{size_to_first_pick, start};
use modeling_module::tool::kind::{FirstPick, NewStep};
use modeling_module::tool::last_sizes::{LastSizes, StartSizes};
use modeling_module::tool::sizes::Rounding;
use modeling_module::tool::{convert_to_sheet, rib};
use occara::shape::Shape;
use uuid::Uuid;

/// A sheet bent before the new step.
const BEFORE: Sheet = Sheet {
    thickness: Some(1.5),
    bend_radius: 3.0,
};

/// The new step `operation` on `part` after `sheet`, holding what `pick` puts into it.
fn new_step(
    part: &PersistentData,
    sheet: Option<Sheet>,
    mut operation: Op,
    pick: impl FnOnce(&mut Op, &BuiltModel),
) -> Op {
    let model = part.build();
    let last = LastSizes::default();
    let rounding = Rounding::Millimeters;
    let last = last.of(rounding);
    let inputs = Stopped(web_time::Instant::now());
    let from = NewStep {
        steps: part.steps(),
        inputs: &inputs,
        model: Some(&model),
        sizes: StartSizes {
            last,
            side: None,
            rounding,
        },
        sheet,
    };
    start(&mut operation, &from);
    pick(&mut operation, &model);
    let first = FirstPick {
        model: &model,
        shown: &model,
        steps: part.steps(),
        inputs: &inputs,
        last,
        sheet,
        rounding,
    };
    size_to_first_pick(&mut operation, &first);
    operation
}

/// The side of the cube's sketch that is 10 long.
fn side(line: u128) -> CurveChain {
    CurveChain {
        sketch: Uuid::from_u128(1),
        curves: vec![Uuid::from_u128(110 + line)],
    }
}

#[test]
fn a_rib_is_a_tenth_as_thick_as_its_curve_is_long() {
    let new = new_step(&cube(), None, Op::Rib(Rib::default()), |new, _| {
        if let Op::Rib(rib) = new {
            rib.curve = side(0);
        }
    });
    let expected = Rib {
        curve: side(0),
        thickness: 1.0,
        ..Rib::default()
    };
    assert_eq!(new, Op::Rib(expected));
}

#[test]
fn a_rib_keeps_its_side_while_its_curve_stays() {
    let model = cube().build();
    let mut held = Rib {
        curve: side(0),
        flipped: true,
        ..Rib::default()
    };
    for flipped in [true, false] {
        held.flipped = flipped;
        let before = held.clone();
        rib::take_curve(&mut held, Some(&before), &model);
        assert_eq!(held, before);
    }
}

#[test]
fn a_contour_flange_takes_the_sheet_before_it_and_half_its_curve() {
    let bent = |sheet| {
        let new = Op::ContourFlange(ContourFlange::default());
        let new = new_step(&cube(), sheet, new, |new, _| {
            if let Op::ContourFlange(flange) = new {
                flange.curve = side(0);
            }
        });
        let Op::ContourFlange(flange) = new else {
            panic!("a contour flange");
        };
        (flange.width, flange.thickness, flange.bend_radius)
    };
    assert_eq!(bent(Some(BEFORE)), (5.0, 1.5, 3.0));
    // Alone it is thin enough for a curve of 10 mm.
    assert_eq!(bent(None), (5.0, 0.5, 0.5));
}

#[test]
fn a_contour_flange_stays_on_its_side_of_a_curve_it_still_holds() {
    let model = cube().build();
    let mut held = ContourFlange {
        curve: side(0),
        ..ContourFlange::default()
    };
    held.flip();
    let before = held.clone();
    held.curve.curves.push(Uuid::from_u128(111));
    contour_flange::settle(&mut held, Some(&before), &model);
    assert!(held.lies_right());
    assert_eq!(held.right_of.len(), 2, "all of the curve on one side");
}

#[test]
fn a_flange_fits_the_sheet_at_its_edge() {
    let part = boxed(&[UP]);
    let bent = |sheet| {
        let new = new_step(&part, sheet, Op::Flange(Flange::default()), |new, model| {
            if let Op::Flange(flange) = new {
                flange.edges = vec![edge_at(model, [50.0, 0.0, 40.0])];
            }
        });
        let Op::Flange(flange) = new else {
            panic!("a flange");
        };
        assert_eq!((flange.relief_width, flange.relief_depth), (T, T));
        (flange.length, flange.bend_radius, flange.gap)
    };
    assert_eq!(bent(None), (20.0, T, 0.5));
    assert_eq!(bent(Some(BEFORE)), (20.0, 3.0, 0.5));
}

#[test]
fn a_conversion_fits_its_walls_and_another_face_brings_its_own_edges() {
    let part = boxed(&[UP]);
    let model = part.build();
    let face = |out| reference(&model, &Shape::from_face(&face_to(&model, out)));
    let new = Op::ConvertToSheet(ConvertToSheet::default());
    let new = new_step(&part, None, new, |new, _| {
        if let Op::ConvertToSheet(convert) = new {
            convert_to_sheet::take_face(convert, face(DOWN));
        }
    });
    let Op::ConvertToSheet(mut convert) = new else {
        panic!("a conversion");
    };
    assert_eq!(
        (convert.bend_radius, convert.relief, convert.gap),
        (T, T, 0.5)
    );
    assert!(convert.bends.is_empty());

    let settle = |convert: &mut ConvertToSheet, before: Option<&ConvertToSheet>| {
        let face = convert.face.clone().expect("it holds a face");
        let sheet = model.hollow_sheet(&face).expect("the box is hollow");
        convert_to_sheet::settle(convert, before, &sheet)
    };
    assert!(!settle(&mut convert, None));
    assert_eq!(convert.bends.len(), 4, "the walls around the bottom");
    let bottom = convert.clone();

    // The same face again keeps the edges, and an edge at the rim is none to bend.
    convert_to_sheet::take_face(&mut convert, face(DOWN));
    assert!(!settle(&mut convert, Some(&bottom)));
    assert_eq!(convert, bottom);
    convert.bends.push(edge_at(&model, [50.0, 0.0, 40.0]));
    assert!(settle(&mut convert, Some(&bottom)));
    assert_eq!(convert, bottom);

    convert_to_sheet::take_face(&mut convert, face(FRONT));
    assert!(!settle(&mut convert, Some(&bottom)));
    assert_eq!(convert.face, Some(face(FRONT)));
    assert_ne!(convert.bends, bottom.bends);
}
