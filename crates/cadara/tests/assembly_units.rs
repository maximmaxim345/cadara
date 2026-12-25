//! The units of an Assembly: every size it shows, its inline parts and the overrides of placed
//! parts follow them (`docs/specs/design-panel.md` section 9).
#![cfg(debug_driver)]

use assembly_module::assembly::Assembly;
use assembly_module::joint::Joint;
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;
use modeling_module::expression::{AngleUnit, LengthUnit, Units};
use modeling_module::persistent_data::PersistentData;
use modeling_module::ModelingModule;
use project::DataId;

const INCHES: Units = Units {
    length: LengthUnit::Inch,
    angle: AngleUnit::Degree,
};

fn saved(assembly: &WorkspaceHarness, data: DataId) -> Assembly {
    let view = assembly.view();
    let data = view.open_data_by_id::<AssemblyModule>(data).unwrap();
    data.persistent.clone()
}

fn part(assembly: &WorkspaceHarness, data: DataId) -> PersistentData {
    let view = assembly.view();
    let data = view.open_data_by_id::<ModelingModule>(data).unwrap();
    data.persistent.clone()
}

/// Two boxes with the Joint dialog open on them, and the parameter `gap` of 4.
fn joint() -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("addparam:gap=4");
    assembly.msg("boxselect");
    assembly.ui_drag(
        iced::Point::new(330.0, 90.0),
        iced::Point::new(1270.0, 790.0),
    );
    assembly.msg("joint");
    assembly
}

/// The joint whose dialog is open.
fn drafted(assembly: &WorkspaceHarness) -> Joint {
    let view = assembly.view();
    let data = view
        .open_data_by_id::<AssemblyModule>(assembly.data())
        .unwrap();
    match data.session_data.draft.as_ref().map(|d| &d.draft.item) {
        Some(assembly_module::session::DraftItem::Joint(joint)) => joint.clone(),
        draft => panic!("no joint is open but {draft:?}"),
    }
}

fn offset(assembly: &WorkspaceHarness) -> f64 {
    drafted(assembly).offset[2]
}

#[track_caller]
fn assert_shows(assembly: &mut WorkspaceHarness, shown: &[&str]) {
    let texts = assembly.ui_texts();
    let fields = assembly.ui_field_texts();
    for text in shown {
        assert!(
            texts.iter().any(|(t, _)| t == text) || fields.iter().any(|t| t == text),
            "{text} is not shown in {texts:?} {fields:?}"
        );
    }
}

/// The text in the field `id`.
#[track_caller]
fn field(assembly: &mut WorkspaceHarness, id: &str) -> String {
    let texts = assembly.ui_field_texts();
    let field = assembly.ui_field(id).expect("the field is shown");
    let index = assembly.ui_fields().iter().position(|f| *f == field);
    texts[index.expect("a field with a text")].clone()
}

/// An assembly whose inline part is a block of 20 x 10 mm as high as the assembly's `height` of 30,
/// the assembly on screen and the part's tab behind it.
fn with_an_inline_part() -> (WorkspaceHarness, DataId) {
    let mut assembly = WorkspaceHarness::assembly();
    let host = assembly.data();
    assembly.msg("addparam:height=30");
    assembly.msg("newpart");
    let inline = saved(&assembly, host).parts()[0].data;
    if assembly.data() != inline {
        assembly.open_tab(inline);
    }
    assembly.msg("add:sketch");
    assembly.msg("plane:xy");
    assembly.msg("tool:rect");
    assembly.click_sketch(-10.0, -5.0);
    assembly.click_sketch(10.0, 5.0);
    assembly.msg("finish");
    assembly.msg("add:extrude");
    assembly.msg("value:height");
    assembly.msg("accept");
    assembly.show_tab_of(host);
    (assembly, inline)
}

/// The height of the block `data`.
fn height(assembly: &WorkspaceHarness, data: DataId) -> f64 {
    let model = model_cache::ModelCache::new(modules::kinds())
        .built(assembly.view(), data)
        .expect("the part builds");
    assert!(model.errors.is_empty(), "{:?}", model.errors);
    model.bodies[0].shape.volume() / 200.0
}

#[track_caller]
fn assert_close(value: f64, expected: f64) {
    assert!(
        (value - expected).abs() < 1e-6,
        "{value} instead of {expected}"
    );
}

#[test]
fn a_unit_switch_saves_the_unit_alone_and_is_one_undo_step() {
    let mut assembly = WorkspaceHarness::assembly();
    let data = assembly.data();
    assembly.msg("addparam:gap=5");
    let before = saved(&assembly, data);
    let entries = assembly.project().log_len();

    assembly.msg("units:in");
    let after = saved(&assembly, data);
    assert_eq!(after.units(), INCHES);
    assert_eq!(after.parameters(), before.parameters());
    assert_eq!(assembly.project().log_len(), entries + 1);
    assembly.msg("units:in");
    assert_eq!(assembly.project().log_len(), entries + 1);
    let name = "length unit: Inches";
    assert_eq!(assembly.history_names().0.as_deref(), Some(name));

    assert_eq!(
        assembly.undo_notice(false).as_deref(),
        Some("Undid length unit: Inches")
    );
    assert_eq!(saved(&assembly, data), before);
    assembly.msg("redo");
    assert_eq!(saved(&assembly, data), after);
    assembly.msg("units:rad");
    assert_eq!(
        assembly.history_names().0.as_deref(),
        Some("angle unit: Radians")
    );
    let radians = Units {
        angle: AngleUnit::Radian,
        ..INCHES
    };
    assert_eq!(saved(&assembly, data).units(), radians);
    assembly.msg("undo");
    assert_eq!(saved(&assembly, data).units(), INCHES);
}

#[test]
fn a_joint_shows_and_takes_its_angle_in_the_unit_of_the_assembly() {
    let mut assembly = joint();
    assembly.msg("value:angle=90");
    assembly.msg("units:rad");
    assert_close(drafted(&assembly).angle_deg, 90.0);
    assert_eq!(field(&mut assembly, "assembly-number-Angle"), "1.5708");
    assembly.msg("value:angle=2");
    assert_close(drafted(&assembly).angle_deg, 360.0 / std::f64::consts::PI);
}

#[test]
fn a_parameter_read_as_an_offset_and_an_angle_says_how_a_number_is_read() {
    let mut assembly = joint();
    assembly.msg("value:offset=gap");
    assembly.msg("value:angle=gap");
    assembly.msg("accept");
    assembly.msg("units:in");
    assembly.show_side_panels();
    assembly.msg("openparams");
    assembly.msg("editparamvalue:gap");
    assembly.msg("paramexpr:1");
    assert_shows(
        &mut assembly,
        &["Without a unit older steps read this as 1 mm."],
    );
    assembly.msg("paramcommit");
    let joint = saved(&assembly, assembly.data())
        .joints()
        .last()
        .cloned()
        .unwrap();
    assert_close(joint.offset[2], 1.0);
    assert_close(joint.angle_deg, 1.0);
}

#[test]
fn a_joint_shows_and_takes_its_sizes_in_the_unit_of_the_assembly() {
    let mut assembly = joint();
    assembly.msg("value:offset=25.4");
    assembly.msg("units:in");
    assert_close(offset(&assembly), 25.4);
    assert_eq!(field(&mut assembly, "assembly-number-Offset"), "1");

    assembly.msg("value:offset=2");
    assert_close(offset(&assembly), 50.8);
    assembly.msg("value:offset=10 mm");
    assert_close(offset(&assembly), 10.0);
    assert_shows(&mut assembly, &["0.3937"]);

    assembly.msg("jtype:slider");
    assembly.msg("jlimit:maximum_offset");
    assembly.msg("value:maximum_offset=3");
    assembly.msg("jlimit:minimum_offset");
    assembly.msg("value:minimum_offset=4");
    assert_shows(
        &mut assembly,
        &["Minimum offset: Enter at most the maximum, 3 in."],
    );
    assert_close(drafted(&assembly).limits.offset.max.unwrap(), 76.2);
}

#[test]
fn a_pattern_shows_and_takes_its_numbers_in_the_unit_of_the_assembly() {
    use assembly_module::number::{Number, Numbered};
    let mut assembly = joint();
    assembly.msg("cancel");
    assembly.msg("part:0");
    assembly.msg("pattern");
    assembly.msg("value:spacing=25.4");
    assembly.msg("units:in");
    assert_eq!(field(&mut assembly, "assembly-number-Spacing"), "1");
    assembly.msg("value:spacing=2");
    assembly.msg("value:count=4");
    assembly.msg("accept");
    let pattern = saved(&assembly, assembly.data()).patterns()[0].clone();
    assert_close(pattern.value(Number::Spacing).unwrap(), 50.8);
    assert_close(pattern.value(Number::Count).unwrap(), 4.0);

    // A parameter without a unit reads in the unit the spacing's formula is typed in.
    assembly.msg("editpattern:0");
    assembly.msg("value:spacing=gap");
    assert_shows(&mut assembly, &["= 4 in"]);
}

#[test]
fn an_exploded_view_shows_and_takes_its_distance_in_the_unit_of_the_assembly() {
    let mut assembly = joint();
    assembly.msg("cancel");
    assembly.msg("units:in");
    assembly.msg("part:0");
    assembly.msg("explode");
    assembly.msg("along:z");
    assembly.msg("value:distance=2");
    assert_shows(&mut assembly, &["2 in"]);
    assembly.msg("accept");
    let explosion = saved(&assembly, assembly.data()).explosions()[0].clone();
    assert_close(explosion.steps[0].distance, 50.8);
}

#[test]
fn a_ball_joint_shows_and_takes_its_tilt_in_the_unit_of_the_assembly() {
    let mut assembly = joint();
    assembly.msg("jtype:ball");
    assembly.msg("value:tilt=45");
    assembly.msg("units:rad");
    assert_eq!(field(&mut assembly, "assembly-number-Tilt"), "0.7854");
    assembly.msg("value:tilt=1");
    assert_close(
        drafted(&assembly).swing.tilt_deg,
        180.0 / std::f64::consts::PI,
    );
}

#[test]
fn text_typed_before_a_switch_keeps_its_size() {
    let mut assembly = joint();
    assembly.msg("value:offset=7");
    assembly.msg("units:in");
    assert_close(offset(&assembly), 7.0);
    // Another number typed applies every text the dialog still holds.
    assembly.msg("value:angle=30");
    assert_close(offset(&assembly), 7.0);
    assembly.msg("accept");
    let joint = saved(&assembly, assembly.data())
        .joints()
        .last()
        .cloned()
        .unwrap();
    assert_close(joint.offset[2], 7.0);
}

#[test]
fn an_override_typed_before_a_switch_keeps_its_size() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/part-parameter");
    let data = serde_json::from_value(serde_json::json!("9d31cb1a-7cc2-4cbb-a73e-4f233e8ccd38"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.ui_msg("partparams:0");
    assembly.msg("override:knob_h=20");
    let overrides = |assembly: &WorkspaceHarness| {
        let view = assembly.view();
        let data = view.open_data_by_id::<AssemblyModule>(data).unwrap();
        match data.session_data.draft.as_ref().map(|d| &d.draft.item) {
            Some(assembly_module::session::DraftItem::Instance(part)) => part.overrides.clone(),
            draft => panic!("no part is open but {draft:?}"),
        }
    };
    let typed = overrides(&assembly);
    assembly.msg("units:in");
    assert_eq!(overrides(&assembly), typed);
    assert_shows(&mut assembly, &["20 mm"]);
    assembly.msg("accept");
    assert_eq!(saved(&assembly, data).instances()[0].overrides, typed);
}

#[test]
fn a_formula_keeps_its_size_and_shows_the_unit_it_was_typed_in() {
    let mut assembly = joint();
    assembly.msg("value:offset=gap + 5");
    let typed = drafted(&assembly).expressions;
    assembly.msg("units:in");
    assert_close(offset(&assembly), 9.0);
    assert_eq!(drafted(&assembly).expressions, typed);
    assert_shows(&mut assembly, &["(gap + 5) mm", "= 0.3543 in"]);
    assembly.show_side_panels();
    assembly.msg("openparams");
    assert_shows(&mut assembly, &["4 mm"]);

    assembly.msg("accept");
    // The joint reads a number in millimeters, so 1 typed now gets its inch.
    assembly.msg("editparamvalue:gap");
    assembly.msg("paramexpr:1");
    assert_shows(
        &mut assembly,
        &["Stored as 1 in, as older steps take a length here."],
    );
    assembly.msg("paramcommit");
    let joints = saved(&assembly, assembly.data()).joints().to_vec();
    assert_close(joints.last().unwrap().offset[2], 30.4);
}

#[test]
fn inline_parts_follow_the_assembly_and_switch_it_from_their_own_tab() {
    let (mut assembly, inline) = with_an_inline_part();
    let host = assembly.data();
    let before = part(&assembly, inline);
    assert_close(height(&assembly, inline), 30.0);

    assembly.msg("units:in");
    assert_eq!(part(&assembly, inline), before, "only the assembly changes");
    assert_close(height(&assembly, inline), 30.0);
    assembly.show_side_panels();
    assembly.msg("openparams");
    // The part reads the number in millimeters.
    assert_shows(&mut assembly, &["30 mm"]);

    assembly.show_tab_of(inline);
    assembly.msg("edit:1");
    assert_shows(&mut assembly, &["height mm", "= 1.1811 in"]);
    assembly.msg("value:2");
    assembly.msg("accept");
    assert_close(height(&assembly, inline), 50.8);

    assembly.msg("units:cm");
    assert_eq!(
        saved(&assembly, host).units().length,
        LengthUnit::Centimeter
    );
    assert_eq!(part(&assembly, inline).units(), Units::default());
    assert_eq!(
        assembly.history_names().0.as_deref(),
        Some("length unit: Centimeters")
    );
    assembly.msg("undo");
    assert_eq!(saved(&assembly, host).units(), INCHES);
}

#[test]
fn text_typed_in_an_inline_part_keeps_its_size_when_the_assembly_switches() {
    let (mut assembly, inline) = with_an_inline_part();
    let host = assembly.data();
    assembly.show_tab_of(inline);
    assembly.msg("edit:1");
    assembly.msg("value:12");
    assembly.show_tab_of(host);
    assembly.msg("units:in");
    assembly.show_tab_of(inline);
    assembly.msg("accept");
    assert_close(height(&assembly, inline), 12.0);
}

#[test]
fn a_value_typed_for_an_inline_part_is_in_the_unit_the_assembly_shows() {
    let (mut assembly, inline) = with_an_inline_part();
    assembly.msg("units:in");
    assembly.msg("editparamvalue:height");
    assembly.msg("paramexpr:1");
    assembly.msg("paramcommit");
    assert_close(height(&assembly, inline), 25.4);
}

#[test]
fn a_part_moved_to_its_own_document_keeps_the_units_it_showed() {
    let (mut assembly, inline) = with_an_inline_part();
    assembly.msg("units:in");
    assembly.msg("partowndoc:0");
    assert!(saved(&assembly, assembly.data()).parts().is_empty());
    assert_eq!(part(&assembly, inline).units(), INCHES);
    assert_close(height(&assembly, inline), 30.0);
}
