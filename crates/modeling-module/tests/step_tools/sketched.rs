//! The steps that sweep sketches along something: Sweep, Loft and Coil.

use super::common::dialog::Dialog;
use super::common::fillets::cube;
use super::{face_at, started};
use modeling_module::operation::coil::{Coil, CoilSize};
use modeling_module::operation::extrude::RegionSelection;
use modeling_module::operation::loft::{Loft, LoftEnd, LoftPoint};
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::operation::sweep::{PartLength, RoundProfile, Sweep};
use modeling_module::operation::ModelingOperation;
use modeling_module::tool::coil::{self, SizeKind};
use modeling_module::tool::inputs::StepInput;
use modeling_module::tool::sizes::Rounding;
use modeling_module::tool::sweep::{self, BuiltPath, ExtentKind};
use modeling_module::tool::{loft, sweep::SweepInput};
use modeling_module::topo::name::CapSide;
use uuid::Uuid;

#[test]
fn a_new_sweep_waits_on_the_newest_sketch_and_a_round_one_needs_only_its_path() {
    let part = cube();
    let mut new = Sweep::default();
    sweep::start(&mut new, part.steps());
    assert_eq!(new.profile_sketch, Uuid::from_u128(1));
    assert_eq!(sweep::missing(&new), Some(SweepInput::Profiles));
    sweep::take_regions(&mut new, Uuid::from_u128(1), RegionSelection::All);
    assert_eq!(sweep::missing(&new), Some(SweepInput::Path));

    let start = started(None, Some(40.0), sweep::round_profile);
    assert_eq!(start.diameter, 2.0, "a tenth, rounded down to 1, 2 or 5");
    sweep::set_round(&mut new, true, start);
    assert_eq!(sweep::inputs(&new), [SweepInput::Path]);
    let typed = RoundProfile {
        diameter: 7.0,
        ..start
    };
    new.round = Some(typed);
    sweep::set_round(&mut new, true, start);
    assert_eq!(new.round, Some(typed), "it keeps the one it has");
    sweep::toggle_hollow(&mut new, Some(0.5));
    assert_eq!(new.round.and_then(|round| round.wall), Some(0.5));
    sweep::toggle_hollow(&mut new, None);
    assert_eq!(new.round, Some(typed));
}

#[test]
fn a_part_of_the_path_ends_where_it_did_as_a_share() {
    let part = cube();
    let mut dialog = Dialog::open(&part, ModelingOperation::Sweep(Sweep::default()));
    let path = BuiltPath {
        length: Some(80.0),
        start: None,
    };
    let switch = |dialog: &mut Dialog, kind| {
        let ModelingOperation::Sweep(mut swept) = dialog.operation() else {
            panic!("a sweep");
        };
        let millimeters = Rounding::Millimeters;
        swept.part = dialog.tool().sweep_part(&swept, kind, path, millimeters);
        dialog.edit(|operation| *operation = ModelingOperation::Sweep(swept.clone()));
        assert_eq!(ExtentKind::of(&swept), kind);
        swept.part.map(|part| part.length)
    };
    let distance = Some(PartLength::Distance(20.0));
    assert_eq!(switch(&mut dialog, ExtentKind::Distance), distance);
    let share = Some(PartLength::Share(25.0));
    assert_eq!(switch(&mut dialog, ExtentKind::Share), share);
    assert_eq!(switch(&mut dialog, ExtentKind::WholePath), None);
    assert_eq!(switch(&mut dialog, ExtentKind::Distance), distance);
}

#[test]
fn a_loft_keeps_its_order_and_puts_a_region_between_two_points() {
    let [a, b, c] = [1, 2, 3].map(Uuid::from_u128);
    let mut lofted = Loft::new();
    loft::take_sections(&mut lofted, &[a, b], Vec::new());
    loft::take_sections(&mut lofted, &[c, b, a], Vec::new());
    assert_eq!(lofted.sections, [a, b, c]);
    let at = |sketch| LoftPoint {
        sketch,
        point: Uuid::from_u128(9),
    };
    loft::take_sections(&mut lofted, &[a], vec![at(b), at(c)]);
    assert_eq!(lofted.sections, [b, a, c]);

    loft::set_tangent(&mut lofted, CapSide::End, true);
    let tangent = LoftEnd::Tangent {
        weight: LoftEnd::WEIGHT,
    };
    assert_eq!((lofted.start, lofted.end), (LoftEnd::Free, tangent));
    let typed = LoftEnd::Tangent { weight: 3.0 };
    lofted.end = typed;
    loft::set_tangent(&mut lofted, CapSide::End, true);
    assert_eq!(lofted.end, typed);
    loft::set_tangent(&mut lofted, CapSide::End, false);
    assert_eq!(lofted.end, LoftEnd::Free);
}

#[test]
fn a_coil_keeps_its_rise_as_its_size_is_given_another_way() {
    let part = cube();
    let mut inches = Coil::default();
    coil::start(&mut inches, Rounding::Inches);
    assert_eq!(inches.diameter, 25.4);
    let mut wound = Coil::default();
    coil::start(&mut wound, Rounding::Millimeters);
    assert_eq!(wound, Coil::default());

    let height = wound.height();
    coil::set_size_kind(&mut wound, SizeKind::Height);
    assert_eq!(wound.size, CoilSize::Height { height });
    coil::set_size_kind(&mut wound, SizeKind::Pitch);
    assert_eq!(wound.height(), height);

    let mut operation = ModelingOperation::Coil(wound);
    let axis = StepInput::of(&operation, false)[0];
    let model = part.build();
    axis.take_axis(&mut operation, AxisRef::World(WorldAxis::Z), &model);
    let ModelingOperation::Coil(wound) = &mut operation else {
        panic!("a coil");
    };
    let before = wound.clone();
    coil::size_to_picks(
        wound,
        &model,
        &model,
        &super::common::Stopped(web_time::Instant::now()),
    );
    assert_eq!(*wound, before, "an origin axis has no size");
    let side = AxisRef::Face(Box::new(face_at(&part, [5.0, 0.0, 5.0])));
    coil::take_axis(wound, side, &model);
    assert_ne!(wound.axis, before.axis);
}
