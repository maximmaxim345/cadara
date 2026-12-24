//! The starter designs of the Projects page: each builds as one or two whole bodies at the
//! smallest, usual and largest of its sizes, says what is wrong with a size that cannot be, and
//! shows a picture of itself.
//!
//! `CADARA_RECORD=1 cargo nextest run -p cadara --test starter_designs shipped_picture` plays the
//! debug driver lines of `data/starters/<design>.txt`, writes `assets/starters/<design>.log` and
//! `.png` from them, then fails so a recording run never passes as a check. A new log takes the
//! place of the shipped one only while no release holds it, since `tests/data/baselines` keeps
//! what each design built.
#![cfg(debug_driver)]

mod common;

use cadara_lib::harness::{Kinds, WorkspaceHarness};
use cadara_lib::starters::{Starter, PICTURE, STARTERS};
use cadara_lib::workspaces;
use modeling_module::expression::Parameter;
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::session_data::Rollback;
use modeling_module::ModelingModule;
use module::DataSection;
use occara::shape::Shape;
use std::f64::consts::PI;
use std::path::PathBuf;

/// The designs by file name, as [`STARTERS`] lists them.
const FILES: [&str; 4] = ["wall-bracket", "d-shaft-knob", "hinge", "box-with-lid"];

fn starter(file: &str) -> &'static Starter {
    &STARTERS[FILES.iter().position(|f| *f == file).expect("a design")]
}

fn asset(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets/starters")
        .join(name)
}

/// The Part of a design with its project, to build at any sizes.
struct Design {
    view: project::ProjectView,
    part: PersistentData,
}

impl Design {
    /// The shipped design.
    fn open(file: &str) -> Self {
        Self::read(file, starter(file).log)
    }

    fn read(file: &str, log: &[u8]) -> Self {
        let reg = modules::registry();
        let project = storage::files::deserialize_project(log, &reg).expect("the log reads");
        let view = project.create_view(&reg).expect("the log replays");
        let documents: Vec<_> = view.documents().collect();
        let [document] = documents.as_slice() else {
            panic!("{file} holds {} documents", documents.len());
        };
        assert_eq!(document.name(), starter(file).name);
        let part = view
            .open_data_by_id::<ModelingModule>(document.primary())
            .expect("the design is a Part")
            .persistent
            .clone();
        Self { view, part }
    }

    /// Builds the design with the parameters of `sizes`, like `width=15 mm, thickness=3 mm`.
    fn build(&self, sizes: &str) -> BuiltModel {
        let mut part = self.part.clone();
        for size in sizes.split(',').filter(|size| !size.is_empty()) {
            let (name, value) = size.split_once('=').expect("name=value");
            let name = name.trim();
            assert!(
                part.parameters().iter().any(|p| p.name == name),
                "no parameter {name}"
            );
            part.apply(ModelingTransaction::SetParameter(Parameter::new(
                name,
                value.trim(),
            )));
        }
        part.build_until_with(Rollback::End, &self.view)
    }

    /// The bodies at `sizes`, which build without an error or a warning.
    fn bodies(&self, sizes: &str) -> Vec<Shape> {
        let built = self.build(sizes);
        let errors: Vec<_> = built.errors.iter().map(ToString::to_string).collect();
        assert!(errors.is_empty(), "{sizes}: {errors:?}");
        let warnings: Vec<_> = built.warnings.iter().map(|w| &w.message).collect();
        assert!(warnings.is_empty(), "{sizes}: {warnings:?}");
        built.bodies.iter().map(|b| b.shape.clone()).collect()
    }
}

fn assert_gap(at: &str, bodies: &[Shape], expected: f64) {
    let gap = bodies[0]
        .distance(&bodies[1])
        .expect("the bodies are measurable")
        .value;
    assert!((gap - expected).abs() < 1e-6, "{at}: a gap of {gap}");
}

/// The value in millimeters of `name` in `sizes`, else `usual`.
fn size(sizes: &str, name: &str, usual: f64) -> f64 {
    sizes
        .split(',')
        .filter_map(|size| size.split_once('='))
        .find(|(n, _)| n.trim() == name)
        .map_or(usual, |(_, value)| {
            value
                .trim()
                .trim_end_matches(" mm")
                .parse()
                .expect("a length in mm")
        })
}

fn assert_volumes(at: &str, bodies: &[Shape], expected: &[f64]) {
    let built: Vec<f64> = bodies.iter().map(Shape::volume).collect();
    assert_eq!(built.len(), expected.len(), "{at}: {built:?}");
    for (built, expected) in built.iter().zip(expected) {
        assert!(
            (built - expected).abs() < 1e-5 * expected,
            "{at}: built {built}, expected {expected}"
        );
    }
}

/// The integral of `f` from `a` to `b`.
fn integral(a: f64, b: f64, f: impl Fn(f64) -> f64) -> f64 {
    const STEPS: u32 = 20_000;
    let step = (b - a) / f64::from(STEPS);
    (0..STEPS)
        .map(|i| f((f64::from(i) + 0.5).mul_add(step, a)))
        .sum::<f64>()
        * step
}

/// Area a rectangle keeps when its four corners are rounded by `radius`.
fn rounded(width: f64, depth: f64, radius: f64) -> f64 {
    width * depth - (4.0 - PI) * radius * radius
}

/// Area two circles of radius `a` and `b` share with their centers `apart`.
fn lens(a: f64, b: f64, apart: f64) -> f64 {
    let half_a = ((apart * apart + a * a - b * b) / (2.0 * apart * a)).acos();
    let half_b = ((apart * apart + b * b - a * a) / (2.0 * apart * b)).acos();
    (half_a - half_a.sin() * half_a.cos())
        .mul_add(a * a, (half_b - half_b.sin() * half_b.cos()) * b * b)
}

fn bracket_volume(sizes: &str) -> f64 {
    let (out, up) = (size(sizes, "arm_out", 60.0), size(sizes, "arm_up", 60.0));
    let (width, thickness) = (size(sizes, "width", 25.0), size(sizes, "thickness", 5.0));
    let hole = size(sizes, "screw_hole", 4.5) / 2.0;
    let (leg_out, leg_up) = (out * 0.8, up * 0.8);
    // What the rib adds beside the arms is a smaller triangle of the same shape.
    let beside = (1.0 - thickness / leg_out - thickness / leg_up).max(0.0);
    let rib = leg_out * leg_up / 2.0 * beside * beside * width / 5.0;
    thickness * (out + up - thickness) * width + rib - 4.0 * PI * hole * hole * thickness
}

fn knob_volume(sizes: &str) -> f64 {
    let (diameter, height) = (size(sizes, "diameter", 30.0), size(sizes, "height", 16.0));
    let shaft = size(sizes, "shaft", 6.0);
    let play = size(sizes, "play", 0.1);
    let flat = size(sizes, "shaft_flat", shaft * 0.75);
    let (radius, chamfer) = (diameter / 2.0, diameter / 30.0);
    let across = |r: f64| PI * r * r - 12.0 * lens(r, diameter / 16.0, radius);
    let (bore, to_flat) = (shaft / 2.0 + play, flat - shaft / 2.0 + play);
    let half = (to_flat / bore).acos();
    let bore = (PI - half + half.sin() * half.cos()) * bore * bore;
    across(radius) * (height - 2.0 * chamfer) + 2.0 * integral(radius - chamfer, radius, across)
        - bore * height * 0.8
}

/// The volumes of the leaf with the two inner knuckles and of the one with the outer three and
/// the pin.
fn hinge_volumes(sizes: &str) -> [f64; 2] {
    let (length, leaf) = (size(sizes, "length", 50.0), size(sizes, "leaf", 25.0));
    let (thickness, pin) = (size(sizes, "thickness", 4.0), size(sizes, "pin", 4.0));
    let play = size(sizes, "play", 0.3);
    let hole = size(sizes, "screw_hole", 4.0);
    let barrel = play.mul_add(2.0, pin + thickness * 1.5) / 2.0;
    let knuckle = (length + play) / 5.0 - play;
    let round = |diameter: f64| PI * diameter * diameter / 4.0;
    // A knuckle is its barrel and the tab under it, which ends at the plate of its leaf.
    let tab = integral(0.0, barrel, |x| {
        thickness.min(barrel - x.mul_add(-x, barrel * barrel).sqrt())
    });
    let across = round(2.0 * barrel) + tab + play * thickness;
    let screw =
        PI / 3.0 * (hole / 2.0) * (hole * hole * 1.75) + round(hole) * (thickness - hole / 2.0);
    let plate = leaf * length * thickness - 2.0 * screw;
    [
        2.0f64.mul_add(knuckle * (across - round(play.mul_add(2.0, pin))), plate),
        knuckle.mul_add(3.0 * across, plate) + (length - 3.0 * knuckle) * round(pin),
    ]
}

fn box_volumes(sizes: &str) -> [f64; 2] {
    let (width, depth) = (
        size(sizes, "inside_width", 60.0),
        size(sizes, "inside_depth", 40.0),
    );
    let height = size(sizes, "inside_height", 30.0);
    let (wall, play) = (size(sizes, "wall", 2.0), size(sizes, "lid_play", 0.2));
    let outside = rounded(
        wall.mul_add(2.0, width),
        wall.mul_add(2.0, depth),
        wall * 1.5,
    );
    let (lip_width, lip_depth) = (play.mul_add(-2.0, width), play.mul_add(-2.0, depth));
    let lip = rounded(lip_width, lip_depth, wall / 2.0)
        - wall.mul_add(-2.0, lip_width) * wall.mul_add(-2.0, lip_depth);
    [
        outside * (height + wall) - rounded(width, depth, wall / 2.0) * height,
        outside.mul_add(wall, lip * wall * 1.5),
    ]
}

#[test]
fn wall_bracket_builds_at_every_size() {
    let design = Design::open("wall-bracket");
    for sizes in [
        "",
        "arm_out=30 mm",
        "arm_out=200 mm",
        "arm_up=30 mm",
        "arm_up=200 mm",
        "width=15 mm",
        "width=60 mm",
        "thickness=3 mm",
        "thickness=10 mm",
        "screw_hole=3 mm",
        "screw_hole=6 mm",
        "arm_out=30 mm, arm_up=200 mm",
        "arm_out=200 mm, arm_up=30 mm",
        "arm_out=30 mm, arm_up=30 mm, width=15 mm, thickness=10 mm, screw_hole=6 mm",
        "arm_out=200 mm, arm_up=200 mm, width=60 mm, thickness=3 mm, screw_hole=3 mm",
    ] {
        assert_volumes(sizes, &design.bodies(sizes), &[bracket_volume(sizes)]);
    }
}

#[test]
fn knob_builds_at_every_size() {
    let design = Design::open("d-shaft-knob");
    for sizes in [
        "",
        "diameter=20 mm",
        "diameter=60 mm",
        "height=12 mm",
        "height=30 mm",
        "shaft=4 mm",
        "shaft=8 mm",
        "shaft_flat=3.1 mm",
        "shaft_flat=5.9 mm",
        "play=0.05 mm",
        "play=0.2 mm",
        "diameter=20 mm, height=12 mm, shaft=8 mm, play=0.2 mm",
        "diameter=60 mm, height=30 mm, shaft=4 mm, play=0.05 mm",
        "diameter=20 mm, height=30 mm, shaft=4 mm",
    ] {
        assert_volumes(sizes, &design.bodies(sizes), &[knob_volume(sizes)]);
    }
}

#[test]
fn hinge_builds_at_every_size_with_its_play_between_the_leaves() {
    let design = Design::open("hinge");
    for sizes in [
        "",
        "length=30 mm",
        "length=120 mm",
        "leaf=15 mm",
        "leaf=50 mm",
        "thickness=3 mm",
        "thickness=6 mm",
        "pin=3 mm",
        "pin=6 mm",
        "play=0.2 mm",
        "play=0.5 mm",
        "screw_hole=3 mm",
        "screw_hole=5 mm",
        "length=30 mm, leaf=15 mm, thickness=3 mm, pin=3 mm, play=0.2 mm, screw_hole=3 mm",
        "length=30 mm, leaf=15 mm, thickness=6 mm, pin=6 mm, play=0.5 mm, screw_hole=5 mm",
        "length=120 mm, leaf=50 mm, thickness=6 mm, pin=6 mm, play=0.5 mm, screw_hole=5 mm",
    ] {
        let bodies = design.bodies(sizes);
        assert_volumes(sizes, &bodies, &hinge_volumes(sizes));
        assert_gap(sizes, &bodies, size(sizes, "play", 0.3));
    }
}

#[test]
fn box_builds_at_every_size_with_its_lid_beside_it() {
    let design = Design::open("box-with-lid");
    for sizes in [
        "",
        "inside_width=20 mm",
        "inside_width=200 mm",
        "inside_depth=20 mm",
        "inside_depth=200 mm",
        "inside_height=10 mm",
        "inside_height=100 mm",
        "wall=1.2 mm",
        "wall=4 mm",
        "lid_play=0.1 mm",
        "lid_play=0.5 mm",
        "inside_width=20 mm, inside_depth=20 mm, inside_height=10 mm, wall=4 mm, lid_play=0.5 mm",
        "inside_width=200 mm, inside_depth=200 mm, inside_height=100 mm, wall=1.2 mm, lid_play=0.1 mm",
    ] {
        let bodies = design.bodies(sizes);
        assert_volumes(sizes, &bodies, &box_volumes(sizes));
        assert_gap(sizes, &bodies, 10.0);
    }
}

/// A size no design can have fails its steps by name with what is wrong, like in any Part.
#[test]
fn an_impossible_size_says_what_is_wrong() {
    for (file, sizes, step, says) in [
        (
            "wall-bracket",
            "arm_out=0 mm",
            "Arms outline",
            "Enter a value above 0.",
        ),
        (
            "wall-bracket",
            "screw_hole=0 mm",
            "Lower screw holes",
            "Enter a length above 0",
        ),
        (
            "d-shaft-knob",
            "shaft_flat=8 mm",
            "Shaft outline",
            "The constraints don't solve with these dimension values.",
        ),
        (
            "d-shaft-knob",
            "height=1 mm",
            "Softened edges",
            "The chamfer is larger than the face beside Edge 1 allows.",
        ),
        (
            "hinge",
            "play=20 mm",
            "Inner tab outline",
            "Enter a value above 0.",
        ),
        ("hinge", "thickness=0 mm", "Inner leaf", "Enter a length"),
        (
            "box-with-lid",
            "wall=0 mm",
            "Hollow",
            "Enter a length above 0",
        ),
        (
            "box-with-lid",
            "lid_play=20 mm",
            "Lip outline",
            "Enter a value above 0.",
        ),
    ] {
        let design = Design::open(file);
        let built = design.build(sizes);
        let said: Vec<(String, String)> = design
            .part
            .steps()
            .iter()
            .flat_map(|s| {
                let of_step = built.errors.iter().filter(|e| e.step == s.id);
                of_step.map(|e| (s.name.clone(), e.to_string()))
            })
            .collect();
        assert!(
            said.iter()
                .any(|(name, message)| name == step && message.contains(says)),
            "{file} at {sizes}: {said:?}"
        );
    }
}

/// Plays the driver lines of `data/starters/<file>.txt` in a new Part, returning its project log.
fn play(file: &str) -> Vec<u8> {
    let script = format!(
        "{}/tests/data/starters/{file}.txt",
        env!("CARGO_MANIFEST_DIR")
    );
    let script = std::fs::read_to_string(script).expect("the design has its driver lines");
    let name = format!("/{}", starter(file).name);
    let mut part = WorkspaceHarness::create(Kinds::default(), workspaces::PART, &name);
    for line in script.lines() {
        let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
        let numbers: Vec<f64> = rest
            .split_whitespace()
            .filter_map(|word| word.parse().ok())
            .collect();
        match (command, numbers.as_slice()) {
            ("" | "#", _) => {}
            ("msg", _) => part.msg(rest),
            ("click", [x, y]) => part.click_sketch(*x, *y),
            ("click", [x, y, z]) => part.click_world([*x, *y, *z]),
            _ => panic!("no driver line `{line}`"),
        }
        assert_eq!(part.take_notices(), [""; 0], "{line}");
    }
    let folder = std::env::temp_dir().join(format!("cadara-starter-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).expect("the temporary folder is writable");
    part.save(&folder);
    let log = std::fs::read(storage::layout::log_path(&folder)).expect("the log is saved");
    std::fs::remove_dir_all(&folder).expect("the temporary folder is writable");
    log
}

/// The picture of `design`, drawn as thumbnails are.
fn picture(design: &Design) -> Vec<u8> {
    let shape = design.build("").shape;
    let mesh = shape
        .mesh_mapped(modeling_module::VIEW_DEFLECTION)
        .expect("the design meshes");
    workspace_kit::ui::thumbnail::render(
        mesh.vertices(),
        mesh.indices(),
        |_| workspace_kit::ui::thumbnail::BASE,
        PICTURE.0,
        PICTURE.1,
    )
}

/// Checks the shipped picture of a design, or records the design with its picture.
fn check_picture(file: &str) {
    if common::recording() {
        let log = play(file);
        let pixels = picture(&Design::read(file, &log));
        std::fs::write(asset(&format!("{file}.log")), log).expect("the log is writable");
        image::save_buffer(
            asset(&format!("{file}.png")),
            &pixels,
            PICTURE.0,
            PICTURE.1,
            image::ExtendedColorType::Rgba8,
        )
        .expect("the picture is writable");
        common::written(&format!("{file}.log and {file}.png"));
    }
    let shipped = image::load_from_memory(starter(file).picture)
        .expect("the shipped picture is a PNG")
        .into_rgba8();
    assert_eq!(shipped.dimensions(), PICTURE);
    let now = picture(&Design::open(file));
    let differ = shipped
        .pixels()
        .zip(now.as_chunks::<4>().0)
        .filter(|(a, b)| a.0.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 24))
        .count();
    // Another platform rounds a few edge pixels differently.
    assert!(
        differ * 200 < now.len() / 4,
        "{differ} pixels of the picture of {file} differ from what it builds"
    );
}

#[test]
fn shipped_picture_shows_the_wall_bracket() {
    check_picture("wall-bracket");
}

#[test]
fn shipped_picture_shows_the_knob() {
    check_picture("d-shaft-knob");
}

#[test]
fn shipped_picture_shows_the_hinge() {
    check_picture("hinge");
}

#[test]
fn shipped_picture_shows_the_box() {
    check_picture("box-with-lid");
}
