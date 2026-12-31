//! What the Flange dialog starts a new flange with and which numbers it shows.

use modeling_module::number::Number;
use modeling_module::operation::contour_flange::ContourFlange;
use modeling_module::operation::convert_to_sheet::ConvertToSheet;
use modeling_module::operation::flange::{Flange, Relief};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::PersistentData;
use modeling_module::session_data::SessionData;
use modeling_module::tool::contour_flange::{self, Sheet};
use modeling_module::tool::flange::{size_to_sheet, start};
use modeling_module::tool::sizes::Rounding;
use modeling_module::tool::StepTool;
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use uuid::Uuid;

mod common;
use common::add;

const fn sheet(thickness: Option<f64>, bend_radius: f64) -> Sheet {
    Sheet {
        thickness,
        bend_radius,
    }
}

fn last_sheet(steps: Vec<ModelingOperation>) -> Option<Sheet> {
    let mut pd = PersistentData::default();
    for (id, step) in (1..).zip(steps) {
        add(&mut pd, id, step);
    }
    StepTool::new(&pd, &SessionData::default()).last_sheet(None, &[])
}

fn contour(thickness: f64, bend_radius: f64) -> ModelingOperation {
    ModelingOperation::ContourFlange(ContourFlange {
        thickness,
        bend_radius,
        ..ContourFlange::default()
    })
}

fn bent(bend_radius: f64) -> ModelingOperation {
    ModelingOperation::Flange(Flange {
        bend_radius,
        ..Flange::default()
    })
}

#[test]
fn a_new_flange_bends_like_the_newest_sheet_or_flange() {
    let radius = |steps| {
        let mut flange = Flange::default();
        start(&mut flange, last_sheet(steps));
        flange.bend_radius
    };
    assert_eq!(radius(vec![]), Flange::default().bend_radius);
    assert_eq!(radius(vec![contour(1.0, 1.5)]), 1.5);
    assert_eq!(radius(vec![contour(1.0, 1.5), bent(4.0)]), 4.0);
    assert_eq!(radius(vec![bent(4.0), contour(1.0, 1.5)]), 1.5);
}

#[test]
fn a_new_contour_flange_takes_the_radius_of_a_flange_and_keeps_its_own_thickness() {
    let last = last_sheet(vec![bent(4.0)]);
    let mut flange = ContourFlange::default();
    contour_flange::start(&mut flange, last);
    assert_eq!(flange.bend_radius, 4.0);
    assert_eq!(flange.thickness, ContourFlange::default().thickness);
}

#[test]
fn a_new_contour_flange_is_as_thick_as_the_newest_one_whatever_bends_the_sheet_since() {
    let convert = ModelingOperation::ConvertToSheet(ConvertToSheet {
        bend_radius: 4.0,
        ..ConvertToSheet::default()
    });
    for since in [bent(4.0), convert] {
        let last = last_sheet(vec![contour(3.0, 3.0), contour(1.0, 1.5), since]);
        let mut flange = ContourFlange::default();
        contour_flange::start(&mut flange, last);
        assert_eq!((flange.thickness, flange.bend_radius), (1.0, 4.0));
    }
}

#[test]
fn the_first_edge_sizes_a_new_flange_to_its_sheet() {
    for (thickness, length, gap) in [(0.5, 5.0, 0.1), (2.0, 20.0, 0.5), (3.0, 20.0, 0.5)] {
        let mut flange = Flange::default();
        size_to_sheet(&mut flange, thickness, None, Rounding::Millimeters);
        assert_eq!(flange.length, length);
        assert_eq!(flange.bend_radius, thickness);
        assert_eq!(flange.relief_width, thickness);
        assert_eq!(flange.relief_depth, thickness);
        assert_eq!(flange.gap, gap);
        size_to_sheet(
            &mut flange,
            thickness,
            Some(sheet(None, 7.0)),
            Rounding::Millimeters,
        );
        assert_eq!(flange.bend_radius, 7.0);
    }
}

fn edge(index: u32) -> TopoRef {
    TopoRef {
        name: TopoName {
            step: Uuid::from_u128(1),
            kind: SubshapeKind::Edge,
            tag: NameTag::Imported { body: 0, index },
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.0; 3],
            size: 1.0,
            geometry: GeometryKey::OtherSurface,
        },
        adjacency: vec![],
    }
}

#[test]
fn reliefs_and_the_gap_have_numbers_only_where_they_apply() {
    use Number::{
        BendAngle, BendRadius, CornerGap, EndInset, Length, ReliefDepth, ReliefWidth, StartInset,
    };
    let numbers = |inset, relief, edges| {
        let edges = (0..edges).map(edge).collect();
        Number::of(&ModelingOperation::Flange(Flange {
            inset,
            relief,
            edges,
            ..Flange::default()
        }))
    };
    let always = [Length, BendAngle, BendRadius, StartInset, EndInset];
    let with = |more: &[Number]| [&always, more].concat();
    let whole = [0.0; 2];
    assert_eq!(numbers(whole, Relief::Square, 1), always);
    assert_eq!(numbers(whole, Relief::Square, 2), with(&[CornerGap]));
    assert_eq!(numbers([0.0, 3.0], Relief::None, 1), always);
    assert_eq!(
        numbers([0.0, 3.0], Relief::Round, 1),
        with(&[ReliefWidth, ReliefDepth])
    );
    assert_eq!(
        numbers([3.0, 0.0], Relief::Square, 2),
        with(&[ReliefWidth, ReliefDepth, CornerGap])
    );
}

#[test]
fn every_number_of_a_flange_reads_back_what_was_entered() {
    let mut operation = ModelingOperation::Flange(Flange {
        edges: vec![edge(0), edge(1)],
        inset: [1.0, 1.0],
        relief: Relief::Square,
        ..Flange::default()
    });
    let fields = [
        (Number::Length, 30.0),
        (Number::BendAngle, 45.0),
        (Number::BendRadius, 1.5),
        (Number::StartInset, 6.0),
        (Number::EndInset, 7.0),
        (Number::ReliefWidth, 2.5),
        (Number::ReliefDepth, 3.0),
        (Number::CornerGap, 0.4),
    ];
    let offered = Number::of(&operation);
    assert_eq!(offered.len(), fields.len(), "{offered:?}");
    assert!(fields.iter().all(|(number, _)| offered.contains(number)));
    for (number, value) in fields {
        number.set(&mut operation, value);
    }
    let ModelingOperation::Flange(flange) = &operation else {
        panic!("still a flange");
    };
    assert_eq!(flange.length, 30.0);
    assert!((flange.angle - std::f64::consts::FRAC_PI_4).abs() < 1e-9);
    assert_eq!(flange.bend_radius, 1.5);
    assert_eq!(flange.inset, [6.0, 7.0]);
    assert_eq!(flange.relief_width, 2.5);
    assert_eq!(flange.relief_depth, 3.0);
    assert_eq!(flange.gap, 0.4);
    for (number, value) in fields {
        let read = number.get(&operation).expect("the flange has the number");
        assert!((read - value).abs() < 1e-9, "{number:?} {read}");
    }
}

#[test]
fn the_angle_of_a_flange_runs_from_2_to_170_degrees() {
    let accepts = |angle| Number::BendAngle.accepts(angle);
    assert!(accepts(2.0) && accepts(90.0) && accepts(170.0));
    assert!(!accepts(1.0) && !accepts(0.0) && !accepts(171.0) && !accepts(-90.0));
}
