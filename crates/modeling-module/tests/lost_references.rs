//! Which failures of a step say that something it picked is gone, which a merge review and the
//! dialogs tell apart from a step that can't build.

use modeling_module::step_error::{
    AxisError, ChamferError, CoilError, CombineError, ContourFlangeError, ConvertError, DatumError,
    DeleteFaceError, DraftFacesError, ExtentError, FilletError, FlangeError, GearError, HoleError,
    LidError, MoveError, MoveFaceError, OffsetFaceError, PatternError, PlaneError, PointError,
    ProfileError, ProfileFeature, ScaleError, ShellError, SketchError, SplitError, ThickenError,
    ThreadError, WalkError,
};
use uuid::Uuid;

#[test]
fn every_failure_of_a_pick_that_is_gone_is_a_lost_reference() {
    let entity = Uuid::from_u128(1);
    let extrude = ProfileFeature::Extrude;
    let gone: Vec<WalkError> = vec![
        SketchError::MissingProjection { entity }.into(),
        SketchError::Plane(PlaneError::MissingFace).into(),
        PlaneError::MissingDatum.into(),
        PlaneError::MissingFace.into(),
        ProfileError::MissingSketch(extrude).into(),
        ProfileError::MissingRegion(extrude).into(),
        ProfileError::MissingText(extrude).into(),
        ProfileError::MissingFace.into(),
        ProfileError::MissingPathSketch.into(),
        ProfileError::MissingPath.into(),
        ProfileError::MissingPathEdges { lost: 1, of: 2 }.into(),
        ProfileError::MissingGuide.into(),
        ProfileError::MissingLoftPoint.into(),
        ProfileError::MissingCenterline.into(),
        ProfileError::MissingRibCurve.into(),
        ProfileError::MissingFlangeCurve.into(),
        ProfileError::Extent(ExtentError::MissingEndFace).into(),
        ProfileError::Extent(ExtentError::MissingEndDatum).into(),
        ProfileError::Axis(AxisError::MissingDatumAxis).into(),
        ProfileError::Point(PointError::MissingVertex).into(),
        FilletError::MissingTarget.into(),
        WalkError::FilletSet {
            set: 1,
            error: FilletError::MissingTarget,
        },
        ChamferError::MissingTarget.into(),
        ShellError::MissingFace.into(),
        LidError::MissingRim.into(),
        HoleError::MissingSketch.into(),
        HoleError::MissingPoint.into(),
        HoleError::MissingEdge.into(),
        HoleError::MissingEndFace.into(),
        HoleError::MissingEndDatum.into(),
        HoleError::MissingRound.into(),
        HoleError::MissingAlong.into(),
        HoleError::MissingCylinder.into(),
        PatternError::MissingSource.into(),
        PatternError::DeletedSource.into(),
        PatternError::MissingBody.into(),
        PatternError::Axis(AxisError::MissingEdge).into(),
        DatumError::SecondPlane(PlaneError::MissingDatum).into(),
        DatumError::Axis(AxisError::MissingLine).into(),
        DatumError::Line(AxisError::MissingEdge).into(),
        DatumError::SecondLine(AxisError::MissingSketch).into(),
        DatumError::Point(PointError::MissingPoint).into(),
        DatumError::MissingCylinder.into(),
        MoveError::MissingBody.into(),
        MoveError::MissingFrom.into(),
        MoveError::MissingTo.into(),
        MoveError::MissingToPlane.into(),
        CombineError::MissingTarget.into(),
        CombineError::MissingTool.into(),
        CoilError::Axis(AxisError::MissingFace).into(),
        SplitError::MissingBody.into(),
        SplitError::Tool(PlaneError::MissingFace).into(),
        ScaleError::MissingBody.into(),
        ScaleError::MissingVertex.into(),
        GearError::MissingFace.into(),
        GearError::MissingEdge.into(),
        GearError::MissingPoint.into(),
        DeleteFaceError::MissingFace.into(),
        OffsetFaceError::MissingFace.into(),
        MoveFaceError::MissingFace.into(),
        MoveFaceError::Axis(AxisError::MissingDatum).into(),
        ThickenError::MissingFace.into(),
        ThreadError::MissingFace.into(),
        ContourFlangeError::MissingEdge.into(),
        FlangeError::MissingEdge.into(),
        ConvertError::MissingFace.into(),
        ConvertError::MissingEdge.into(),
        DraftFacesError::MissingFace.into(),
        DraftFacesError::Neutral(PlaneError::MissingFace).into(),
    ];
    let missed: Vec<_> = gone.iter().filter(|e| !e.lost_reference()).collect();
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn a_step_that_can_not_build_from_what_it_has_lost_nothing() {
    let failed = WalkError::InputFailed {
        input: "Sketch 1".into(),
        step: "Extrude 1".into(),
        missing: ProfileError::MissingSketch(ProfileFeature::Extrude),
    };
    let feature = WalkError::FeatureFailed {
        feature: "Hole 1".into(),
        step: "Pattern 1".into(),
    };
    let kept: Vec<WalkError> = vec![
        failed,
        feature,
        ProfileError::NoRegions(ProfileFeature::Extrude).into(),
        ProfileError::LoftPointsOnly.into(),
    ];
    let wrong: Vec<_> = kept.iter().filter(|e| e.lost_reference()).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}
