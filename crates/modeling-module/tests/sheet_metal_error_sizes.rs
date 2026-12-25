//! The sizes an error of a sheet metal step names read in the unit of the document that shows it.

use modeling_module::expression::{LengthUnit, Units};
use modeling_module::step_error::{
    ContourFlangeError, EdgeRefusal, FlangeError, Length, MeetRefusal, PickedEdge, StepError,
    WalkError,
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

/// Every error with a size, each with a size of `size`.
fn sized(size: Length) -> Vec<WalkError> {
    let edges = [
        EdgeRefusal::TooThick,
        EdgeRefusal::RunsOn,
        EdgeRefusal::FlushCorner,
        EdgeRefusal::Narrows,
        EdgeRefusal::CutCorner,
        EdgeRefusal::FlushTooDeep,
        EdgeRefusal::ThickerBend,
    ];
    let edges = edges.map(|why| FlangeError::Edge {
        edge: EDGE,
        why: why(size),
    });
    let corners = [
        MeetRefusal::SlantedCorner,
        MeetRefusal::Corner,
        MeetRefusal::SquareCorner,
    ];
    let corners = corners.map(|why| FlangeError::Meet {
        edge: EDGE,
        other: OTHER,
        why: why(size),
    });
    let whole = [FlangeError::TooShort, FlangeError::ShallowRelief].map(|why| why(size));
    let contour = [
        ContourFlangeError::LineTooShort,
        ContourFlangeError::LineTooShortForThickness,
        ContourFlangeError::ArcTooTight,
    ];
    let flanges = edges.into_iter().chain(corners).chain(whole);
    let flanges = flanges.map(WalkError::from);
    let contour = contour.map(|why| WalkError::from(why(size)));
    flanges.chain(contour).collect()
}

#[test]
fn every_text_with_a_size_names_it_in_the_unit_of_the_document() {
    for error in sized(Length::mm(8.0)) {
        let shown = text(error.clone(), LengthUnit::Millimeter);
        assert!(shown.contains(" 8 mm"), "{shown}");
        let inches = if matches!(
            error,
            WalkError::Flange(FlangeError::Edge {
                why: EdgeRefusal::TooThick(_),
                ..
            })
        ) {
            " 0.31 in"
        } else {
            " 0.32 in"
        };
        let shown = text(error, LengthUnit::Inch);
        assert!(shown.contains(inches), "{shown}");
        assert!(!shown.contains("mm"), "{shown}");
    }
}

#[test]
fn a_least_size_rounds_up_so_the_one_shown_is_enough() {
    // In millimeters the walk gives sizes of two digits.
    for size in [0.012, 0.5, 0.8, 1.2, 2.9, 7.1, 14.0, 25.0, 99.0, 120.0] {
        for unit in LengthUnit::ALL {
            let shown = text(FlangeError::TooShort(Length::mm(size)), unit);
            let value: f64 = shown
                .split("which needs ")
                .nth(1)
                .and_then(|rest| rest.split(' ').next())
                .and_then(|value| value.parse().ok())
                .unwrap_or_else(|| panic!("no size in {shown}"));
            let millimeters = value * unit.millimeters();
            assert!(millimeters >= size * (1.0 - 1e-9), "{size} mm: {shown}");
            assert!(millimeters < size * 1.1, "{size} mm: {shown}");
        }
    }
}

#[test]
fn an_error_without_a_size_and_one_on_a_suppressed_step_read_the_same_in_every_unit() {
    for error in [
        WalkError::from(FlangeError::Kernel),
        ContourFlangeError::Gap.into(),
    ] {
        assert_eq!(text(error.clone(), LengthUnit::Inch), error.to_string());
    }
    let suppressed = StepError {
        step: Uuid::nil(),
        error: FlangeError::TooShort(Length::mm(8.0)).into(),
        suppressed: Some("Extrude 2".into()),
    };
    assert_eq!(
        suppressed.text(Units::default()),
        "Extrude 2 is suppressed."
    );
}
