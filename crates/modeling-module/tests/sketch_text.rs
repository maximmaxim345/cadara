//! Texts in a sketch: where the letters stand, what is built from them and what a changed text keeps.

mod common;

use common::{add, rect_sketch};
use modeling_module::expression::{Expression, Units};
use modeling_module::inputs::NoProject;
use modeling_module::number::Input;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    DistanceAxis, Plane, Point2D, Sketch, SketchChange, SketchConstraint, SketchEntity,
    SketchPlane, SketchPoint, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, PatternRow, SketchPattern};
use modeling_module::operation::sketch_scale::first_dimension_scale;
use modeling_module::operation::sketch_text::{
    SketchFont, SketchText, TextAlign, TextChange, TextPlace,
};
use modeling_module::operation::sketch_transform::{
    copy_changes, move_changes, Transform, TransformError,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction, PersistentData};
use modeling_module::profile::{profile_with_texts, Profile, RegionRef};
use modeling_module::tool::sizes::only_region;
use modeling_module::topo::name::TopoName;
use module::DataSection;
use occara::shape::Shape;
use sketch_text::BuiltInFont;
use std::collections::HashSet;
use uuid::Uuid;

const PLATE_SKETCH: u128 = 100;
const PLATE: u128 = 200;
const SKETCH: u128 = 300;
const EXTRUDE: u128 = 400;
const PATTERN: u128 = 500;
const TEXT: Uuid = Uuid::from_u128(0x7e);
const LINE: Uuid = Uuid::from_u128(0x11);

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn text(content: &str) -> SketchText {
    SketchText {
        on: LINE,
        content: content.to_owned(),
        font: SketchFont::default(),
        height: 8.0,
        align: TextAlign::Left,
        stands: TextPlace::OnLine,
        mirrored: false,
        turned: false,
    }
}

/// `text` on a construction line from `from` to `to`.
fn sketch_of(text: SketchText, from: (f64, f64), to: (f64, f64)) -> Sketch {
    let mut sketch = Sketch::default();
    for (n, (x, y)) in [(1, from), (2, to)] {
        sketch.apply_change(SketchChange::AddPoint {
            id: id(n),
            point: SketchPoint {
                pos: Point2D::new(x, y),
                fixed: false,
            },
        });
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: LINE,
        entity: SketchEntity::Line {
            start: id(1),
            end: id(2),
        },
    });
    sketch.apply_change(SketchChange::SetConstruction {
        id: LINE,
        construction: true,
    });
    sketch.apply_change(SketchChange::AddEntity {
        id: TEXT,
        entity: SketchEntity::Text(Box::new(text)),
    });
    sketch
}

fn level(text: SketchText) -> Sketch {
    sketch_of(text, (0.0, 0.0), (40.0, 0.0))
}

fn profile(sketch: &Sketch) -> Profile {
    profile_with_texts(id(SKETCH), sketch, &NoProject)
}

/// The pick a click at the middle of the first letter of text `of` makes.
fn pick(sketch: &Sketch, of: Uuid) -> RegionRef {
    let profile = profile(sketch);
    let letters = profile
        .texts
        .iter()
        .find(|t| t.text == of)
        .expect("the text has letters");
    let probe = letters.letters.regions[0].probe;
    let region = profile
        .region_containing(probe)
        .expect("the letter is an area");
    profile.pick(region, probe)
}

/// The box around the letters of `of`.
fn letters_box(sketch: &Sketch, of: Uuid) -> [f64; 4] {
    let profile = profile(sketch);
    let mut around = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for text in profile.texts.iter().filter(|t| t.text == of) {
        for p in text
            .letters
            .fragments
            .iter()
            .flat_map(|f| f.curve.points(64))
        {
            around = [
                around[0].min(p.x),
                around[1].min(p.y),
                around[2].max(p.x),
                around[3].max(p.y),
            ];
        }
    }
    around
}

fn extrude(
    sketch: u128,
    depth: f64,
    mode: ExtrudeMode,
    regions: RegionSelection,
) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        regions,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

/// A 60 x 20 x 3 plate with `sketch` on its bottom cut 1 deep into it by the pick of its text.
fn engraved(sketch: Sketch) -> PersistentData {
    let mut pd = PersistentData::default();
    let plate = rect_sketch(
        SketchPlane::World(Plane::XY),
        1,
        (-10.0, -6.0),
        (60.0, 14.0),
    );
    add(&mut pd, PLATE_SKETCH, ModelingOperation::Sketch(plate));
    add(
        &mut pd,
        PLATE,
        extrude(PLATE_SKETCH, 3.0, ExtrudeMode::Add, RegionSelection::All),
    );
    let picks = RegionSelection::Regions(vec![pick(&sketch, TEXT)]);
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        extrude(SKETCH, 1.0, ExtrudeMode::Subtract, picks),
    );
    pd
}

fn build(pd: &PersistentData) -> BuiltModel {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
    built
}

fn edit(pd: &mut PersistentData, change: SketchChange) {
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SKETCH),
        change: ModelingChange::Sketch(change),
    });
}

fn set(change: TextChange) -> SketchChange {
    SketchChange::SetText {
        entity: TEXT,
        change,
    }
}

fn letters_area(sketch: &Sketch) -> f64 {
    let frame = modeling_module::operation::sketch::ResolvedFrame::world(Plane::XY);
    modeling_module::operation::sketch::compute_regions(id(SKETCH), sketch, &frame, &NoProject)
        .expect("the letters are areas")
        .iter()
        .filter(|r| r.text == Some(TEXT))
        .map(|r| {
            Shape::from_face(&r.face)
                .area()
                .expect("a flat face has an area")
        })
        .sum()
}

fn face_names(built: &BuiltModel) -> HashSet<TopoName> {
    built
        .shape
        .faces()
        .filter_map(|f| built.names.name_of(&Shape::from_face(&f)).cloned())
        .collect()
}

#[test]
fn a_capital_is_as_high_as_the_text_says() {
    let [left, low, right, high] = letters_box(&level(text("H")), TEXT);
    assert!(
        low.abs() < 1e-12 && (high - 8.0).abs() < 1e-12,
        "{low} {high}"
    );
    assert!(left > 0.0 && right < 10.0);
}

#[test]
fn a_text_sits_where_its_fields_say() {
    let at = |align, stands| {
        letters_box(
            &level(SketchText {
                align,
                stands,
                ..text("HEH")
            }),
            TEXT,
        )
    };
    let [left, low, right, high] = at(TextAlign::Left, TextPlace::Middle);
    assert!((low + 4.0).abs() < 1e-9 && (high - 4.0).abs() < 1e-9);
    let under = at(TextAlign::Left, TextPlace::Under);
    assert!((under[1] + 8.0).abs() < 1e-9 && under[3].abs() < 1e-9);
    let center = at(TextAlign::Center, TextPlace::OnLine);
    assert!(((center[0] + center[2]) / 2.0 - 20.0).abs() < 1e-9);
    let end = at(TextAlign::Right, TextPlace::OnLine);
    assert!(
        (40.0 - end[2] - left).abs() < 1e-9,
        "as far from the end as from the start"
    );
    assert!((right - left - (end[2] - end[0])).abs() < 1e-9);
}

#[test]
fn a_text_turns_with_its_line() {
    let [left, low, right, high] =
        letters_box(&sketch_of(text("H"), (5.0, 5.0), (5.0, 45.0)), TEXT);
    assert!((right - 5.0).abs() < 1e-9 && (left + 3.0).abs() < 1e-9);
    assert!(low > 5.0 && high < 15.0);
}

#[test]
fn an_engraved_text_takes_its_area_times_the_depth() {
    for font in BuiltInFont::ALL {
        let sketch = level(SketchText {
            font: SketchFont::BuiltIn(font),
            ..text("Screws M4")
        });
        let area = letters_area(&sketch);
        let built = build(&engraved(sketch));
        assert!(built.shape.is_valid());
        let taken = 70.0 * 20.0 * 3.0 - built.shape.volume();
        assert!(
            (taken / area - 1.0).abs() < 2e-3,
            "{font:?} took {taken} for an area of {area}"
        );
    }
}

#[test]
fn a_changed_letter_keeps_the_cut_and_the_names_of_the_others() {
    let mut pd = engraved(level(text("Screws M4")));
    let before = face_names(&build(&pd));
    edit(&mut pd, set(TextChange::Content("Screws M5".into())));
    let after = face_names(&build(&pd));
    let gone: Vec<_> = before.difference(&after).collect();
    let four = pd_sides("4");
    assert!(
        gone.len() <= four + 1,
        "only the 4 loses its {four} sides and floor, not {} faces",
        gone.len()
    );
    assert!(after.len() > before.len() / 2);
}

/// How many sides `letter` has.
fn pd_sides(letter: &str) -> usize {
    profile(&level(text(letter))).texts[0]
        .letters
        .fragments
        .len()
}

#[test]
fn one_click_on_any_letter_picks_the_whole_text() {
    let sketch = level(text("io"));
    let profile = profile(&sketch);
    let regions = &profile.texts[0].letters.regions;
    assert_eq!(regions.len(), 3, "the dot, the stem and the o");
    let picks: HashSet<RegionRef> = regions
        .iter()
        .map(|region| {
            let hit = profile
                .region_containing(region.probe)
                .expect("it is inside");
            profile.pick(hit, region.probe)
        })
        .collect();
    assert_eq!(picks.len(), 1);
    let picked = picks.into_iter().next().expect("there is one");
    assert_eq!(profile.covered_by(&picked).len(), 3);
}

#[test]
fn letters_cut_nothing_below_them() {
    let mut sketch = rect_sketch(
        SketchPlane::World(Plane::XY),
        50,
        (-10.0, -6.0),
        (50.0, 14.0),
    );
    let drawn = profile(&sketch).regions;
    let written = level(text("Screws M4"));
    sketch.points.extend(written.points);
    sketch.construction.extend(written.construction);
    sketch.entities.extend(written.entities);
    let profile = profile(&sketch);
    assert_eq!(profile.regions, drawn);
    assert_eq!(profile.drawn_filled_regions(&sketch).len(), 1);

    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        extrude(SKETCH, 2.0, ExtrudeMode::Add, RegionSelection::All),
    );
    assert!((build(&pd).shape.volume() - 60.0 * 20.0 * 2.0).abs() < 1e-6);
}

#[test]
fn a_letter_within_an_area_picked_with_it_builds_once() {
    let mut sketch = rect_sketch(
        SketchPlane::World(Plane::XY),
        50,
        (-10.0, -6.0),
        (50.0, 14.0),
    );
    let written = level(text("M4"));
    sketch.points.extend(written.points);
    sketch.construction.extend(written.construction);
    sketch.entities.extend(written.entities);
    let profile = profile(&sketch);
    let plate = &profile.regions[0];
    let picks = vec![profile.pick(plate, plate.probe), pick(&sketch, TEXT)];
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        extrude(
            SKETCH,
            2.0,
            ExtrudeMode::Add,
            RegionSelection::Regions(picks),
        ),
    );
    let built = build(&pd);
    assert!((built.shape.volume() - 60.0 * 20.0 * 2.0).abs() < 1e-6);
    assert_eq!(built.shape.faces().count(), 6);
}

#[test]
fn a_sketch_of_a_text_alone_fills_its_letters() {
    // The K of the sans font is drawn in two pieces.
    let sketch = level(text("OK"));
    let area = letters_area(&sketch);
    assert_eq!(profile(&sketch).drawn_filled_regions(&sketch).len(), 3);
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        extrude(SKETCH, 2.0, ExtrudeMode::Add, RegionSelection::All),
    );
    let volume = build(&pd).shape.volume();
    assert!(
        (volume / (2.0 * area) - 1.0).abs() < 2e-3,
        "{volume} {area}"
    );
}

#[test]
fn a_tool_opened_on_a_sketch_takes_its_only_text_while_no_curve_closes_an_area() {
    let mut sketch = level(text("AB"));
    let only = |sketch: &Sketch| only_region(id(SKETCH), sketch, &NoProject);
    assert_eq!(only(&sketch), Some(pick(&sketch, TEXT)));

    let mut two = sketch.clone();
    two.apply_change(SketchChange::AddEntity {
        id: id(9),
        entity: SketchEntity::Text(Box::new(SketchText {
            stands: TextPlace::Under,
            ..text("C")
        })),
    });
    assert_eq!(only(&two), None);

    let plate = rect_sketch(
        SketchPlane::World(Plane::XY),
        20,
        (-5.0, -5.0),
        (45.0, 15.0),
    );
    sketch.points.extend(plate.points);
    sketch.entities.extend(plate.entities);
    let taken = only(&sketch).expect("the plate is the only area");
    assert_eq!(taken.key.text(), None);
}

/// The bars of two letters side by side run into each other, and so do a letter and its cedilla.
#[test]
fn letters_that_overlap_build_one_solid() {
    // The bars of the two f share a sliver of a hundredth of a millimeter.
    for (font, content, at_most) in [
        (BuiltInFont::Sans, "ff", 1.0 + 1e-6),
        (BuiltInFont::Serif, "\u{c7}", 0.999),
    ] {
        let sketch = level(SketchText {
            font: SketchFont::BuiltIn(font),
            ..text(content)
        });
        assert_eq!(profile(&sketch).all_regions().count(), 2, "{content}");
        let sum = letters_area(&sketch);
        let mut pd = PersistentData::default();
        add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
        add(
            &mut pd,
            EXTRUDE,
            extrude(SKETCH, 2.0, ExtrudeMode::Add, RegionSelection::All),
        );
        let built = build(&pd);
        assert!(built.shape.is_valid(), "{content}");
        assert_eq!(built.shape.solids().len(), 1, "{content}");
        assert!(built.shape.volume() < 2.0 * sum * at_most, "{content}");
    }
}

#[test]
fn a_text_goes_with_its_line_and_stays_without_letters() {
    let mut sketch = level(text("OK"));
    sketch.apply_change(set(TextChange::Content(String::new())));
    assert!(sketch.text(TEXT).is_some());
    assert!(profile(&sketch).all_regions().next().is_none());
    let mut other = sketch.clone();
    sketch.apply_change(SketchChange::DeleteEntity { id: LINE });
    assert!(sketch.text(TEXT).is_none());
    other.apply_change(SketchChange::DeletePoint { id: id(2) });
    assert!(other.entities.is_empty());
}

#[test]
fn two_people_change_different_fields_of_one_text() {
    let changes = [
        set(TextChange::Content("M5".into())),
        set(TextChange::Height(5.0)),
        set(TextChange::Font(SketchFont::BuiltIn(BuiltInFont::Mono))),
        set(TextChange::Align(TextAlign::Center)),
        set(TextChange::Stands(TextPlace::Under)),
    ];
    let mut forward = level(text("M4"));
    let mut backward = forward.clone();
    for change in &changes {
        forward.apply_change(change.clone());
    }
    for change in changes.iter().rev() {
        backward.apply_change(change.clone());
    }
    assert_eq!(forward, backward);
    assert_eq!(
        forward.text(TEXT),
        Some(&SketchText {
            on: LINE,
            content: "M5".into(),
            font: SketchFont::BuiltIn(BuiltInFont::Mono),
            height: 5.0,
            align: TextAlign::Center,
            stands: TextPlace::Under,
            mirrored: false,
            turned: false,
        })
    );
}

#[test]
fn a_mirrored_text_reads_backwards_and_a_row_reads_on() {
    let source = level(text("LF"));
    let around = letters_box(&source, TEXT);
    let area = letters_area(&source);
    let kinds = [
        (
            PatternKind::Mirror { axis: Y_AXIS },
            [-around[2], around[1], -around[0], around[3]],
        ),
        (
            PatternKind::Linear {
                first: PatternRow {
                    direction: X_AXIS,
                    count: 2,
                    spacing: 60.0,
                },
                second: None,
            },
            [around[0] + 60.0, around[1], around[2] + 60.0, around[3]],
        ),
    ];
    for (kind, expected) in kinds {
        let mut sketch = source.clone();
        let mirrored = matches!(kind, PatternKind::Mirror { .. });
        sketch.apply_change(SketchChange::SetPattern {
            id: id(PATTERN),
            pattern: SketchPattern {
                sources: vec![TEXT],
                kind,
                mixed_ids: false,
            },
        });
        let copy = copy_id(id(PATTERN), TEXT, 1);
        let actual = letters_box(&sketch, copy);
        for (a, b) in actual.iter().zip(expected) {
            assert!((a - b).abs() < 1e-9, "{actual:?} {expected:?}");
        }
        // The upright of an L stands at the side it is read from.
        let first = &profile(&sketch).texts[1].letters.fragments;
        let foot = first
            .iter()
            .flat_map(|f| f.curve.points(8))
            .filter(|p| p.y > 7.9)
            .map(|p| p.x)
            .fold(f64::INFINITY, |a, x| if a.abs() < x.abs() { a } else { x });
        let edge = if mirrored { expected[2] } else { expected[0] };
        assert!((foot - edge).abs() < 1e-6, "{foot} {edge}");

        let mut pd = PersistentData::default();
        let picks = RegionSelection::Regions(vec![pick(&sketch, copy)]);
        add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch.clone()));
        add(
            &mut pd,
            EXTRUDE,
            extrude(SKETCH, 1.0, ExtrudeMode::Add, picks),
        );
        assert!((build(&pd).shape.volume() / area - 1.0).abs() < 2e-3);

        sketch.apply_change(SketchChange::DeleteEntity { id: LINE });
        assert!(sketch.entities.is_empty() && sketch.patterns.is_empty());
    }
}

#[test]
fn a_height_follows_its_parameter() {
    let mut pd = engraved(level(text("H")));
    let before = build(&pd).shape.volume();
    pd.apply(ModelingTransaction::SetExpression {
        step_id: id(SKETCH),
        input: Input::TextHeight(TEXT),
        expression: Some(Expression::new("2 * 5 mm", Units::default())),
        settled: None,
    });
    let after = build(&pd).shape.volume();
    let taken = |volume: f64| 70.0 * 20.0 * 3.0 - volume;
    assert!((taken(after) / taken(before) - (10.0f64 / 8.0).powi(2)).abs() < 1e-6);
    pd.apply(ModelingTransaction::SetExpression {
        step_id: id(SKETCH),
        input: Input::TextHeight(TEXT),
        expression: Some(Expression::new("0 mm", Units::default())),
        settled: None,
    });
    let errors = pd.build().errors;
    assert!(
        errors
            .iter()
            .any(|e| e.error.to_string().contains("above 0")),
        "{errors:?}"
    );
}

#[test]
fn a_letter_the_font_lacks_is_told() {
    assert_eq!(text("a\u{2603}").missing(&NoProject), ['\u{2603}']);
}

fn row(direction: Uuid, count: u32, spacing: f64) -> PatternRow {
    PatternRow {
        direction,
        count,
        spacing,
    }
}

/// Every copy is cut whole, so no two of their sides share a name.
#[test]
fn a_row_and_a_grid_of_a_text_build_every_letter() {
    let grid = Some(row(Y_AXIS, 2, 20.0));
    for (count, second, copies) in [
        (3, None, vec![1, 2]),
        (2, grid, vec![1, 1 << 16, 1 | 1 << 16]),
    ] {
        let mut sketch = level(text("Tor"));
        let area = letters_area(&sketch);
        sketch.apply_change(SketchChange::SetPattern {
            id: id(PATTERN),
            pattern: SketchPattern {
                sources: vec![TEXT],
                kind: PatternKind::Linear {
                    first: row(X_AXIS, count, 60.0),
                    second,
                },
                mixed_ids: false,
            },
        });
        let texts: Vec<Uuid> = std::iter::once(TEXT)
            .chain(
                copies
                    .iter()
                    .map(|index| copy_id(id(PATTERN), TEXT, *index)),
            )
            .collect();
        let sides: Vec<Uuid> = profile(&sketch)
            .texts
            .iter()
            .flat_map(|text| &text.letters.fragments)
            .map(|side| side.key.entity)
            .collect();
        let different: HashSet<Uuid> = sides.iter().copied().collect();
        assert_eq!(different.len(), sides.len());

        let picks = texts.iter().map(|of| pick(&sketch, *of)).collect();
        let mut pd = PersistentData::default();
        add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
        let picks = RegionSelection::Regions(picks);
        add(
            &mut pd,
            EXTRUDE,
            extrude(SKETCH, 1.0, ExtrudeMode::Add, picks),
        );
        #[allow(clippy::cast_precision_loss, reason = "four copies at most")]
        let expected = area * texts.len() as f64;
        let volume = build(&pd).shape.volume();
        assert!(
            (volume / expected - 1.0).abs() < 2e-3,
            "{volume} {expected}"
        );
    }
}

/// A circle of radius 10 about the middle of the text.
fn circle_around_text(content: &str) -> (Sketch, RegionRef, Sketch) {
    let center = SketchPoint {
        pos: Point2D::new(3.0, 4.0),
        fixed: false,
    };
    let mut circle = Sketch::default();
    circle.points.push((id(60), center));
    let entity = SketchEntity::Circle {
        center: id(60),
        radius: 10.0,
    };
    circle.entities.push((id(61), entity));
    let written = level(text(content));
    let at = letters_middle(&written);
    let mut with_text = circle.clone();
    with_text.points.extend(written.points);
    with_text.construction.extend(written.construction);
    with_text.entities.extend(written.entities);
    let area = profile(&circle);
    let picked = area.pick(&area.regions[0], at);
    (circle, picked, with_text)
}

/// A place inside the first letter.
fn letters_middle(sketch: &Sketch) -> Point2D {
    profile(sketch).texts[0].letters.regions[0].probe
}

/// Letters are picked by a click on them alone, never by a pick of what lies below them.
#[test]
fn a_text_over_a_picked_area_leaves_the_pick_when_a_line_cuts_the_area() {
    let (circle, picked, with_text) = circle_around_text("M");
    let volumes = [circle, with_text].map(|mut sketch| {
        for (n, x) in [(70, -20.0), (71, 20.0)] {
            let pos = Point2D::new(x, 9.0);
            sketch
                .points
                .push((id(n), SketchPoint { pos, fixed: false }));
        }
        let line = SketchEntity::Line {
            start: id(70),
            end: id(71),
        };
        sketch.entities.push((id(72), line));
        let mut pd = PersistentData::default();
        add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
        let picks = RegionSelection::Regions(vec![picked.clone()]);
        add(
            &mut pd,
            EXTRUDE,
            extrude(SKETCH, 1.0, ExtrudeMode::Add, picks),
        );
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        built.shape.volume()
    });
    let whole = std::f64::consts::PI * 100.0;
    assert!((volumes[0] / whole - 1.0).abs() < 1e-6, "{volumes:?}");
    assert!((volumes[1] / whole - 1.0).abs() < 1e-6, "{volumes:?}");
}

#[test]
fn a_pick_of_a_deleted_text_fails_and_takes_nothing_below() {
    let (_, _, sketch) = circle_around_text("M4");
    let picks = RegionSelection::Regions(vec![pick(&sketch, TEXT)]);
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        EXTRUDE,
        extrude(SKETCH, 1.0, ExtrudeMode::Add, picks),
    );
    let before = build(&pd).shape.volume();
    let undone = pd.clone();
    edit(&mut pd, SketchChange::DeleteEntity { id: TEXT });
    let built = pd.build();
    assert!(built.bodies.is_empty(), "nothing is built in its place");
    let [error] = &built.errors[..] else {
        panic!("one step fails: {:?}", built.errors);
    };
    assert_eq!(error.step, id(EXTRUDE));
    assert_eq!(
        error.error.to_string(),
        "A picked text was deleted from its sketch. Undo that, or pick the regions again."
    );
    assert!((build(&undone).shape.volume() - before).abs() < 1e-9);
}

fn side_ids(sketch: &Sketch) -> HashSet<Uuid> {
    let profile = profile(sketch);
    let sides = profile.texts[0].letters.fragments.iter();
    sides.map(|side| side.key.entity).collect()
}

/// The sides of two fonts have nothing to do with each other, so no face takes the name of another.
#[test]
fn another_font_names_every_side_anew() {
    let of = |font| {
        side_ids(&level(SketchText {
            font: SketchFont::BuiltIn(font),
            ..text("Screws M4")
        }))
    };
    for (i, font) in BuiltInFont::ALL.into_iter().enumerate() {
        for other in &BuiltInFont::ALL[..i] {
            assert!(of(font).is_disjoint(&of(*other)), "{font:?} {other:?}");
        }
    }
}

/// Equal letters are told apart by their order alone.
#[test]
fn an_equal_letter_in_front_takes_the_names_and_another_one_none() {
    let of = |content: &str| {
        let sketch = level(text(content));
        let profile = profile(&sketch);
        let first = profile.texts[0].letters.regions[0].key.clone();
        (side_ids(&sketch), first)
    };
    let (one, letter) = of("M4");
    let (other, _) = of("AM4");
    assert!(one.is_subset(&other));
    let (two, in_front) = of("MM4");
    assert!(one.is_subset(&two));
    assert_eq!(in_front, letter);
}

/// All corners of the I lie on the plate, but its stem crosses the slot.
#[test]
fn a_letter_across_a_slot_of_the_picked_area_bridges_it() {
    let mut sketch = rect_sketch(
        SketchPlane::World(Plane::XY),
        50,
        (-10.0, -6.0),
        (50.0, 14.0),
    );
    let slot = rect_sketch(SketchPlane::World(Plane::XY), 80, (-5.0, 3.0), (45.0, 5.0));
    let written = level(text("I"));
    let stem = letters_area(&written) / 8.0;
    for part in [slot, written] {
        sketch.points.extend(part.points);
        sketch.construction.extend(part.construction);
        sketch.entities.extend(part.entities);
    }
    let profile = profile(&sketch);
    let plate = profile
        .regions
        .iter()
        .find(|region| !region.holes.is_empty())
        .expect("the slot is a hole of the plate");
    let picks = vec![profile.pick(plate, plate.probe), pick(&sketch, TEXT)];
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(sketch));
    let picks = RegionSelection::Regions(picks);
    add(
        &mut pd,
        EXTRUDE,
        extrude(SKETCH, 2.0, ExtrudeMode::Add, picks),
    );
    let expected = (60.0 * 20.0 - 50.0 * 2.0 + stem * 2.0) * 2.0;
    let volume = build(&pd).shape.volume();
    assert!((volume - expected).abs() < 1e-6, "{volume} {expected}");
}

#[test]
fn a_picked_text_moves_and_scales_with_its_line() {
    let sketch = level(text("Hi"));
    let before = letters_box(&sketch, TEXT);
    let after = |changes: Vec<SketchChange>| {
        let mut after = sketch.clone();
        for change in changes {
            after.apply_change(change);
        }
        after
    };
    let transform = Transform {
        center: Point2D::default(),
        shift: Point2D::new(5.0, 3.0),
        angle: 0.0,
        factor: 2.0,
    };
    let place = |[left, low, right, high]: [f64; 4]| {
        let to = |x: f64, y: f64| transform.place(Point2D::new(x, y));
        let (a, b) = (to(left, low), to(right, high));
        [a.x, a.y, b.x, b.y]
    };
    let assert_box = |now: [f64; 4], expected: [f64; 4]| {
        for (now, expected) in now.into_iter().zip(expected) {
            assert!((now - expected).abs() < 1e-6, "{now} is not {expected}");
        }
    };

    let moved = move_changes(&sketch, &[TEXT], transform, &[], id(9000)).expect("it moves");
    let moved = after(moved.changes);
    assert_box(letters_box(&moved, TEXT), place(before));
    assert_eq!(moved.text(TEXT).unwrap().height, 16.0);

    let copied = copy_changes(&sketch, &[TEXT], transform, id(9000)).expect("it copies");
    let copied = after(copied.changes);
    assert_box(letters_box(&copied, TEXT), before);
    let copy = copy_id(id(9000), TEXT, 1);
    assert_box(letters_box(&copied, copy), place(before));

    let refused = move_changes(&sketch, &[TEXT], transform, &[TEXT], id(9000));
    assert_eq!(refused, Err(TransformError::Expression(TEXT)));
}

#[test]
fn a_first_length_scales_the_height_with_the_line() {
    let sketch = sketch_of(text("AB"), (0.0, 0.0), (20.0, 0.0));
    let width = SketchConstraint::Distance {
        a: id(1),
        b: id(2),
        value: 60.0,
        axis: DistanceAxis::Aligned,
    };
    let (factor, changes) = first_dimension_scale(&sketch, &width).expect("nothing holds a size");
    let mut after = sketch.clone();
    for change in changes {
        after.apply_change(change);
    }
    assert!((factor - 3.0).abs() < 1e-12);
    let height = |sketch: &Sketch| sketch.text(TEXT).expect("the text stays").height;
    assert!((height(&after) - 3.0 * height(&sketch)).abs() < 1e-9);
}
