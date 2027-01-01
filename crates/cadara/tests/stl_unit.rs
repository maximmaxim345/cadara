//! The Export dialog names the unit of an STL file, which the file can't, and every format holds
//! millimeters.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::WorkspaceHarness;

fn export(part: &mut WorkspaceHarness, format: &str) -> Vec<u8> {
    let path = std::env::temp_dir().join(format!("{}.{format}", uuid::Uuid::new_v4()));
    part.msg(&format!("export:{format}:{}", path.display()));
    part.finish_export();
    let file = std::fs::read(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    file
}

fn assert_plate(format: &str, points: impl IntoIterator<Item = [f64; 3]>) {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for point in points {
        for axis in 0..2 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    for (axis, expected) in [50.8, 25.4].into_iter().enumerate() {
        let span = max[axis] - min[axis];
        assert!(
            (span - expected).abs() < 1e-3,
            "{format} axis {axis}: {span} mm"
        );
    }
}

/// A Part in inches with a plate of 2 by 1 inch.
fn plate_in_inches() -> WorkspaceHarness {
    let mut part = WorkspaceHarness::part();
    part.msg("units:in");
    part.msg("add:sketch");
    part.msg("plane:xy");
    part.msg("tool:rect");
    part.click_sketch(0.0, 0.0);
    part.click_sketch(50.8, 25.4);
    part.msg("finish");
    part.msg("add:extrude");
    part.msg("accept");
    part
}

#[test]
fn the_dialog_says_millimeters_only_while_stl_is_chosen_whatever_unit_the_part_shows() {
    let mut part = plate_in_inches();
    part.msg("export");

    let note = "STL has no unit. The numbers are millimeters.";
    for (format, shown) in [("STEP", false), ("STL", true), ("3MF", false)] {
        part.msg("exportformats");
        let button = part.ui_text(format).expect("the dialog offers the format");
        part.ui_click(button.center());
        assert_eq!(part.ui_text(note).is_some(), shown, "{format}");
    }
}

#[test]
fn every_format_exports_a_part_in_inches_at_its_size_in_millimeters() {
    let mut part = plate_in_inches();
    let stl = export(&mut part, "stl");
    let count = u32::from_le_bytes(stl[80..84].try_into().unwrap()) as usize;
    assert_eq!(stl.len(), 84 + 50 * count);
    let vertices = stl[84..].as_chunks::<50>().0.iter().flat_map(|triangle| {
        [12, 24, 36].map(|start| {
            std::array::from_fn(|axis| {
                let at = start + 4 * axis;
                f64::from(f32::from_le_bytes(triangle[at..at + 4].try_into().unwrap()))
            })
        })
    });
    assert_plate("STL", vertices);

    let obj = String::from_utf8(export(&mut part, "obj")).unwrap();
    let vertices = obj
        .lines()
        .filter_map(|line| line.strip_prefix("v "))
        .map(|line| {
            let mut values = line.split_whitespace();
            std::array::from_fn(|_| values.next().unwrap().parse().unwrap())
        });
    assert_plate("OBJ", vertices);

    let objects = common::three_mf::read(&export(&mut part, "3mf"));
    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0].bodies.len(), 1);
    assert_plate("3MF", objects[0].bodies[0].1);

    let step = export(&mut part, "step");
    let text = std::str::from_utf8(&step).unwrap();
    assert!(text
        .split_whitespace()
        .collect::<String>()
        .contains("SI_UNIT(.MILLI.,.METRE.)"));
    let solids = occara::step::read(&step).unwrap().solids;
    assert_eq!(solids.len(), 1);
    let (low, high) = solids[0].shape.bounding_box().unwrap();
    assert_plate("STEP", [low, high]);
}
