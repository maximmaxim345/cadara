//! A dialog field shows its value rounded, so leaving it, Esc and refused text keep the value
//! itself and not what the shown text reads as (`docs/specs/assembly.md`).
#![cfg(debug_driver)]

use assembly_module::assembly::Assembly;
use assembly_module::session::DraftItem;
use assembly_module::AssemblyModule;
use cadara_lib::harness::WorkspaceHarness;

/// Units with a length their fields round.
const ROUNDED: [(&str, f64); 2] = [("mm", 10.123_45), ("in", 10.0)];

fn saved(assembly: &WorkspaceHarness) -> Assembly {
    let view = assembly.view();
    let data = view.open_data_by_id::<AssemblyModule>(assembly.data());
    data.unwrap().persistent.clone()
}

fn drafted(assembly: &WorkspaceHarness) -> DraftItem {
    let view = assembly.view();
    let data = view.open_data_by_id::<AssemblyModule>(assembly.data());
    let draft = data.unwrap().session_data.draft.as_ref();
    draft.expect("a dialog is open").draft.item.clone()
}

/// Three boxes, the second and the third on sliders `size` along the first.
fn sliders(size: f64) -> WorkspaceHarness {
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/recovery/four-drafts"
    );
    let data = serde_json::from_value(serde_json::json!("f8b3a074-f46e-4b7b-b138-817cc65131fd"))
        .expect("a data id");
    let mut assembly = WorkspaceHarness::load(std::path::Path::new(folder), data);
    assembly.msg("cancel");
    while saved(&assembly).instances().len() < 4 {
        assembly.msg("insertsrc:0");
        assembly.msg("accept");
    }
    let ids: Vec<_> = saved(&assembly).instances().iter().map(|i| i.id).collect();
    while !saved(&assembly).joints().is_empty() {
        assembly.msg("deljoint:0");
    }
    for moved in [1, 2] {
        assembly.select_parts(&[ids[moved], ids[0]]);
        assembly.msg("joint");
        assembly.msg("jtype:slider");
        assembly.msg(&format!("value:offset={size}"));
        assembly.msg("accept");
    }
    assert_eq!(saved(&assembly).joints().len(), 2);
    assembly
}

/// Types into the field `id` in the ways that end at the value it had, `held`.
#[track_caller]
fn field_keeps(assembly: &mut WorkspaceHarness, id: &str, held: impl Fn(&DraftItem) -> f64) {
    let size = held(&drafted(assembly));
    let texts = assembly.ui_field_texts();
    let field = assembly.ui_field(id).expect("the dialog shows the field");
    let index = assembly.ui_fields().iter().position(|f| *f == field);
    let shown = texts[index.unwrap()].clone();
    let keeps = |assembly: &WorkspaceHarness, when: &str| {
        let now = held(&drafted(assembly));
        assert!((now - size).abs() < 1e-9, "{now} from {size} {when}");
    };

    assembly.ui_click(field.center());
    assembly.ui_type("7");
    assert!((held(&drafted(assembly)) - size).abs() > 1e-3);
    assembly.ui_key("Escape");
    keeps(assembly, "after Esc");

    assembly.ui_click(field.center());
    assembly.ui_type("1 +");
    keeps(assembly, "while the text is refused");
    assembly.ui_key("Escape");
    keeps(assembly, "after Esc in a refused text");

    assembly.ui_click(field.center());
    assembly.ui_type(&shown);
    keeps(assembly, "with the shown text typed again");
    assembly.ui_key("Enter");
    keeps(assembly, "after Enter");
}

#[test]
fn the_offset_box_opened_and_left_keeps_the_offset() {
    for (unit, size) in ROUNDED {
        for key in ["Escape", "Enter"] {
            for typed in ["", "7"] {
                if (key, typed) == ("Enter", "7") {
                    continue;
                }
                let mut assembly = sliders(size);
                assembly.msg(&format!("units:{unit}"));
                assembly.msg("editjoint:0");
                assembly.ui_msg("offsetbox");
                assert!(assembly.ui_field("joint-offset-box").is_some());
                assembly.ui_type(typed);
                assembly.ui_key(key);
                assert!(assembly.ui_field("joint-offset-box").is_none());
                assembly.msg("accept");
                let offset = saved(&assembly).joints()[0].offset[2];
                assert!((offset - size).abs() < 1e-9, "{offset} {unit} {key}");
            }
        }
    }
}

#[test]
fn a_joint_field_left_keeps_the_offset() {
    for (unit, size) in ROUNDED {
        let mut assembly = sliders(size);
        assembly.msg(&format!("units:{unit}"));
        assembly.msg("editjoint:0");
        field_keeps(&mut assembly, "assembly-number-Offset", |item| match item {
            DraftItem::Joint(joint) => joint.offset[2],
            item => panic!("no joint is open but {item:?}"),
        });
    }
}

#[test]
fn a_placement_field_left_keeps_the_position() {
    for (unit, size) in ROUNDED {
        let mut assembly = sliders(size);
        assembly.msg("move:3");
        assembly.msg(&format!("value:x={size}"));
        assembly.msg("accept");
        assembly.msg(&format!("units:{unit}"));
        assembly.msg("move:3");
        field_keeps(
            &mut assembly,
            "assembly-number-Position(0)",
            |item| match item {
                DraftItem::Instance(instance) => instance.placement.translation[0],
                item => panic!("no instance is open but {item:?}"),
            },
        );
    }
}

#[test]
fn a_motion_link_field_left_keeps_how_far_a_joint_slides() {
    for (unit, size) in ROUNDED {
        let mut assembly = sliders(0.0);
        assembly.msg("motionlink");
        assembly.msg("selectjoint:0");
        assembly.msg("selectjoint:1");
        assembly.msg(&format!("value:Joint_1_slides={size}"));
        assembly.msg("accept");
        assembly.msg(&format!("units:{unit}"));
        assembly.msg("editlink:0");
        field_keeps(
            &mut assembly,
            "assembly-number-PerOffset(First)",
            |item| match item {
                DraftItem::MotionLink(link) => link.motion.sides[0].as_ref().unwrap().per,
                item => panic!("no motion link is open but {item:?}"),
            },
        );
    }
}

#[test]
fn a_field_left_open_during_a_switch_keeps_its_size() {
    let mut assembly = sliders(10.0);
    assembly.msg("units:in");
    assembly.msg("editjoint:0");
    assembly.ui_msg("offsetbox");
    assembly.msg("units:mm");
    assembly.ui_key("Enter");
    assembly.msg("accept");
    let offset = saved(&assembly).joints()[0].offset[2];
    assert!((offset - 10.0).abs() < 1e-9, "{offset}");
}
