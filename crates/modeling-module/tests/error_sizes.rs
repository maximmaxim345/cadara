//! The sizes an error names read in the unit of the document that shows it.

use modeling_module::body::BodyId;
use modeling_module::expression::{LengthUnit, Units};
use modeling_module::step_error::{
    ChamferError, CombineError, ConvertError, Distances, FilletError, Length, PickedEdge,
    StepError, ThickenError, WalkError,
};
use uuid::Uuid;

const EDGE: PickedEdge = PickedEdge(Some(0));
const OTHER: PickedEdge = PickedEdge(Some(1));

fn text(error: impl Into<WalkError>, length: LengthUnit) -> String {
    let error = StepError {
        step: Uuid::nil(),
        error: error.into(),
        suppressed: None,
    };
    let units = Units {
        length,
        ..Units::default()
    };
    if length == LengthUnit::Millimeter {
        assert_eq!(error.text(units), error.to_string());
    }
    error.text(units)
}

#[test]
fn every_text_with_a_size_names_it_in_the_unit_of_the_document() {
    let builds = Length::mm(0.8);
    let lower = Distances::Only;
    let texts: [(WalkError, [&str; 2]); 8] = [
        (
            FilletError::TooLarge { edge: EDGE, builds }.into(),
            ["a radius of 0.8 mm or less", "a radius of 0.031 in or less"],
        ),
        (
            FilletError::Meets {
                edge: EDGE,
                other: OTHER,
                builds,
            }
            .into(),
            ["a radius of 0.8 mm or less", "a radius of 0.031 in or less"],
        ),
        (
            FilletError::Smaller { builds }.into(),
            ["a radius of 0.8 mm or less", "a radius of 0.031 in or less"],
        ),
        (
            FilletError::NarrowFace {
                edge: EDGE,
                width: Length::mm(0.05),
            }
            .into(),
            [
                "only 0.05 mm wide, too narrow to round",
                "only 0.0019 in wide, too narrow to round",
            ],
        ),
        (
            ChamferError::TooLarge {
                edge: EDGE,
                lower,
                builds,
            }
            .into(),
            ["a distance of 0.8 mm or", "a distance of 0.031 in or"],
        ),
        (
            ChamferError::Meets {
                edge: EDGE,
                other: OTHER,
                lower,
                builds,
            }
            .into(),
            ["a distance of 0.8 mm or", "a distance of 0.031 in or"],
        ),
        (
            ChamferError::Smaller { lower, builds }.into(),
            ["a distance of 0.8 mm or", "a distance of 0.031 in or"],
        ),
        (
            ChamferError::NarrowFace {
                edge: EDGE,
                width: Length::mm(0.05),
            }
            .into(),
            [
                "only 0.05 mm wide, too narrow to cut",
                "only 0.0019 in wide, too narrow to cut",
            ],
        ),
    ];
    for (error, [millimeters, inches]) in texts {
        let shown = text(error.clone(), LengthUnit::Millimeter);
        assert!(shown.contains(millimeters), "{shown}");
        let shown = text(error, LengthUnit::Inch);
        assert!(shown.contains(inches), "{shown}");
        assert!(!shown.contains("mm"), "{shown}");
    }
}

#[test]
fn a_size_in_any_step_is_named_in_the_unit_of_the_document() {
    let inch = Length::mm(25.4);
    let errors: [WalkError; 6] = [
        WalkError::FilletSet {
            set: 1,
            error: FilletError::Smaller { builds: inch },
        },
        CombineError::GapTooLarge {
            tool: Box::new(BodyId {
                step: Uuid::nil(),
                seed: None,
                index: 0,
            }),
            works: inch,
        }
        .into(),
        ThickenError::TooTight(inch).into(),
        ConvertError::TooThick(inch).into(),
        ConvertError::OtherThickness {
            wall: inch,
            sheet: inch,
        }
        .into(),
        ConvertError::Thinner {
            left: inch,
            sheet: inch,
        }
        .into(),
    ];
    for error in errors {
        let shown = text(error.clone(), LengthUnit::Millimeter);
        assert!(shown.contains("25 mm"), "{shown}");
        let shown = text(error, LengthUnit::Inch);
        assert!(shown.contains(" 1 in"), "{shown}");
        assert!(!shown.contains(" mm"), "{shown}");
    }
}

#[test]
fn a_size_rounds_down_so_the_one_shown_still_builds() {
    for size in [
        0.0123, 0.05, 0.3, 0.8, 1.2, 2.9, 7.1, 14.0, 25.4, 99.0, 120.0, 1300.0,
    ] {
        for unit in LengthUnit::ALL {
            let builds = Length::mm(size);
            let shown = text(FilletError::Smaller { builds }, unit);
            let value: f64 = shown
                .split("a radius of ")
                .nth(1)
                .and_then(|rest| rest.split(' ').next())
                .and_then(|value| value.parse().ok())
                .unwrap_or_else(|| panic!("no size in {shown}"));
            let millimeters = value * unit.millimeters();
            assert!(millimeters <= size * (1.0 + 1e-9), "{size} mm: {shown}");
            assert!(millimeters > size * 0.9, "{size} mm: {shown}");
        }
    }
}

#[test]
fn an_error_without_a_size_and_one_on_a_suppressed_step_read_the_same_in_every_unit() {
    let plain = text(FilletError::Kernel, LengthUnit::Inch);
    assert_eq!(plain, FilletError::Kernel.to_string());
    let suppressed = StepError {
        step: Uuid::nil(),
        error: FilletError::Smaller {
            builds: Length::mm(0.8),
        }
        .into(),
        suppressed: Some("Extrude 2".into()),
    };
    assert_eq!(
        suppressed.text(Units::default()),
        "Extrude 2 is suppressed."
    );
}
