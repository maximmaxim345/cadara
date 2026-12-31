//! Drawings saved by version 3 of the Drawing module, before tolerances, own text, parts left out
//! and center lines, open and look as they did.
//!
//! `data/assistant-drawing` holds the projects: a block with two views, two dimensions and a note,
//! and a plate from above with center marks and three dimensions. `data/drawing-saved-before` has
//! their sheets as DXF files, exported before the first of these additions was written.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::ShellHarness;
use common::drawing::{drawing, open, serial, Written};
use drawing_module::DrawingModule;
use module::Module;
use serde_json::Value;

/// Asserts that two DXF files say the same, their numbers within a millionth.
fn assert_same(name: &str, now: &str, before: &str) {
    let lines = |file: &str| file.lines().count();
    assert_eq!(lines(now), lines(before), "{name}: {now}");
    for (at, (now, before)) in now.lines().zip(before.lines()).enumerate() {
        let near = match (now.trim().parse::<f64>(), before.trim().parse::<f64>()) {
            (Ok(now), Ok(before)) => (now - before).abs() < 1e-6,
            _ => now == before,
        };
        assert!(near, "{name}, line {}: {now} was {before}", at + 1);
    }
}

#[test]
fn drawings_of_version_3_open_and_look_as_before() {
    let _serial = serial();
    let saved: [(&str, &[u8], &str); 2] = [
        (
            "block",
            include_bytes!("data/assistant-drawing/box"),
            include_str!("data/drawing-saved-before/box.dxf"),
        ),
        (
            "plate",
            include_bytes!("data/assistant-drawing/plate"),
            include_str!("data/drawing-saved-before/plate.dxf"),
        ),
    ];
    for (name, project, before) in saved {
        let body = project::format::decode(project).expect("a project file");
        let body: Value = serde_json::from_slice(&body).expect("the body is JSON");
        assert_eq!(body["modules"][DrawingModule::uuid().to_string()], 3);

        let archive = storage::files::archive_project(project, []).expect("it packs");
        let mut shell = ShellHarness::new();
        shell.add_project("Drawing", &archive);
        shell.resize(1400.0, 900.0);
        shell.msg("openproject:0");
        open(&mut shell, "Untitled 1 drawing");
        let shown = drawing(&shell);
        let sheet = &shown.sheets()[0];
        for view in sheet.views() {
            assert!(!view.axes && shown.left_out(view.id).is_empty(), "{name}");
        }
        for dimension in sheet.dimensions() {
            assert!(dimension.tolerance.is_none() && dimension.text.is_none());
        }
        let dxf = Written::new("dxf");
        dxf.export(&mut shell);
        assert_same(name, &dxf.read(), before);
    }
}
