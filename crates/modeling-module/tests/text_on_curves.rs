//! Texts along an arc or a spline: where the letters stand, which way they read and what copies do.

// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;

use modeling_module::inputs::NoProject;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Point2D, Sketch, SketchChange, SketchEntity, SketchPoint, X_AXIS, Y_AXIS,
};
use modeling_module::operation::sketch_pattern::{copy_id, PatternKind, SketchPattern};
use modeling_module::operation::sketch_spline::SplinePoint;
use modeling_module::operation::sketch_text::{
    PlacedLetter, PlacedSide, PlacedText, SketchFont, SketchText, TextAlign, TextChange, TextPlace,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::profile::profile_with_texts;
use module::DataSection;
use uuid::Uuid;

const CURVE: Uuid = Uuid::from_u128(0x11);
const TEXT: Uuid = Uuid::from_u128(0x7e);
const HEIGHT: f64 = 4.0;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

/// `content` in the middle of `curve`, whose points `1`, `2` and so on lie at `points`.
fn sketch_of(points: &[(f64, f64)], curve: SketchEntity, content: &str, turned: bool) -> Sketch {
    let mut sketch = Sketch::default();
    for (n, (x, y)) in (1..).zip(points) {
        sketch.apply_change(SketchChange::AddPoint {
            id: id(n),
            point: SketchPoint {
                pos: Point2D::new(*x, *y),
                fixed: false,
            },
        });
    }
    sketch.apply_change(SketchChange::AddEntity {
        id: CURVE,
        entity: curve,
    });
    sketch.apply_change(SketchChange::AddEntity {
        id: TEXT,
        entity: SketchEntity::Text(Box::new(SketchText {
            on: CURVE,
            content: content.to_owned(),
            font: SketchFont::default(),
            height: HEIGHT,
            align: TextAlign::Center,
            stands: TextPlace::OnLine,
            mirrored: false,
            turned,
        })),
    });
    sketch
}

/// A half circle of radius 20 around the origin from the right over the top to the left.
fn arch(content: &str, turned: bool) -> Sketch {
    let arc = SketchEntity::Arc {
        center: id(1),
        start: id(2),
        end: id(3),
    };
    sketch_of(
        &[(0.0, 0.0), (20.0, 0.0), (-20.0, 0.0)],
        arc,
        content,
        turned,
    )
}

fn spline(points: &[(f64, f64)], closed: bool, content: &str) -> Sketch {
    let through = (1..=points.len() as u128).map(|n| SplinePoint {
        point: id(n),
        handle: None,
        back: None,
    });
    let curve = SketchEntity::Spline {
        through: through.collect(),
        closed,
    };
    sketch_of(points, curve, content, false)
}

fn placed(sketch: &Sketch, text: Uuid) -> PlacedText {
    sketch
        .placed_text(text, &NoProject)
        .expect("the letters stand")
}

/// Every corner of the letter.
fn corners(letter: &PlacedLetter) -> Vec<Point2D> {
    let sides = letter.areas.iter().flatten().flatten();
    sides
        .map(|(_, side)| match side {
            PlacedSide::Line(from, _) => *from,
            PlacedSide::Curve(pieces) => pieces[0].control[0],
        })
        .collect()
}

fn middle(letter: &PlacedLetter) -> Point2D {
    let corners = corners(letter);
    let count = corners.len() as f64;
    let sum = corners
        .iter()
        .fold((0.0, 0.0), |(x, y), p| (x + p.x, y + p.y));
    Point2D::new(sum.0 / count, sum.1 / count)
}

const ORIGIN: Point2D = Point2D { x: 0.0, y: 0.0 };

#[test]
fn letters_over_an_arch_stand_outside_and_read_left_to_right() {
    let text = placed(&arch("HHHHH", true), TEXT);
    let middles: Vec<Point2D> = text.letters.iter().map(middle).collect();
    assert!(middles.windows(2).all(|w| w[0].x < w[1].x), "{middles:?}");
    for letter in &text.letters {
        // Both feet of an H are as far from the center, and its top a capital's height further out.
        let mut from_center: Vec<f64> =
            corners(letter).iter().map(|p| p.distance(ORIGIN)).collect();
        from_center.sort_by(f64::total_cmp);
        let foot = from_center[0];
        assert!((20.0..20.2).contains(&foot), "{foot}");
        assert!(from_center
            .last()
            .is_some_and(|top| *top > 23.99 && *top < 24.2));
    }
    // The middle letter of a centered text stands upright on the top.
    assert!(middles[2].x.abs() < 0.2, "{:?}", middles[2]);
}

#[test]
fn the_other_side_of_an_arch_is_its_inside() {
    let mut sketch = arch("HHHHH", true);
    sketch.apply_change(SketchChange::SetText {
        entity: TEXT,
        change: TextChange::Turned(false),
    });
    let text = placed(&sketch, TEXT);
    let middles: Vec<Point2D> = text.letters.iter().map(middle).collect();
    assert!(middles.windows(2).all(|w| w[0].x > w[1].x));
    assert!(middles.iter().all(|m| m.distance(ORIGIN) < 20.0));
}

#[test]
fn a_text_stays_on_its_side_all_the_way_round() {
    for turned in [true, false] {
        let mut sketch = arch("OK", turned);
        for degrees in (0..=360).step_by(10) {
            let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
            for (point, way) in [(2, 20.0), (3, -20.0)] {
                sketch.apply_change(SketchChange::MovePoint {
                    id: id(point),
                    pos: Point2D::new(way * cos, way * sin),
                });
            }
            let text = placed(&sketch, TEXT);
            let outside = text
                .letters
                .iter()
                .all(|letter| middle(letter).distance(ORIGIN) > 20.0);
            assert_eq!(outside, turned, "at {degrees} degrees");
        }
    }
}

#[test]
fn a_turned_text_on_a_line_runs_back_on_its_other_side() {
    let line = SketchEntity::Line {
        start: id(1),
        end: id(2),
    };
    let sketch = sketch_of(&[(0.0, 0.0), (50.0, 0.0)], line, "HI", true);
    let middles: Vec<Point2D> = placed(&sketch, TEXT).letters.iter().map(middle).collect();
    assert!(middles[0].x > middles[1].x);
    assert!(middles.iter().all(|m| m.y < 0.0));
}

#[test]
fn a_letter_keeps_its_shape_on_every_curve() {
    let flat = placed(&spline(&[(0.0, 0.0), (50.0, 0.0)], false, "Rg5"), TEXT);
    let bent = [
        arch("Rg5", true),
        spline(
            &[(0.0, 0.0), (15.0, 9.0), (30.0, -4.0), (50.0, 3.0)],
            false,
            "Rg5",
        ),
    ];
    for bent in &bent {
        let bent = placed(bent, TEXT);
        for (a, b) in flat.letters.iter().zip(&bent.letters) {
            let (a, b) = (corners(a), corners(b));
            for i in 0..a.len() {
                for j in 0..i {
                    let apart = a[i].distance(a[j]) - b[i].distance(b[j]);
                    assert!(apart.abs() < 1e-9, "{apart}");
                }
            }
        }
    }
}

#[test]
fn a_straight_spline_places_letters_like_a_line() {
    let line = SketchEntity::Line {
        start: id(1),
        end: id(2),
    };
    let on_line = sketch_of(&[(3.0, 1.0), (43.0, 31.0)], line, "Level 7", false);
    let points = [(3.0, 1.0), (7.0, 4.0), (31.0, 22.0), (43.0, 31.0)];
    let on_spline = spline(&points, false, "Level 7");
    let (line, spline) = (placed(&on_line, TEXT), placed(&on_spline, TEXT));
    assert_eq!(line.letters.len(), 6);
    for (a, b) in line.letters.iter().zip(&spline.letters) {
        for (a, b) in corners(a).iter().zip(corners(b)) {
            assert!(a.distance(b) < 1e-6, "{a:?} {b:?}");
        }
    }
}

#[test]
fn a_text_longer_than_its_curve_runs_on() {
    // Straight on past the ends of an open spline.
    let open = placed(&spline(&[(0.0, 0.0), (6.0, 0.0)], false, "HHHHHHHH"), TEXT);
    let middles: Vec<Point2D> = open.letters.iter().map(middle).collect();
    assert!(middles[0].x < 0.0 && middles[7].x > 6.0);
    for letter in &open.letters {
        let foot = corners(letter).iter().map(|p| p.y).fold(f64::MAX, f64::min);
        assert!(foot.abs() < 1e-6, "{foot}");
    }
    // On round a closed one.
    let ring = [(10.0, 0.0), (0.0, 10.0), (-10.0, 0.0), (0.0, -10.0)];
    let text = "ROUND AND ROUND AND ROUND";
    let ring = placed(&spline(&ring, true, text), TEXT);
    for letter in &ring.letters {
        let from_center = middle(letter).distance(ORIGIN);
        assert!((5.5..10.0).contains(&from_center), "{from_center}");
    }
}

#[test]
fn a_mirrored_text_on_a_curve_is_its_mirror_image() {
    let bow = [(4.0, 0.0), (15.0, 9.0), (30.0, 5.0)];
    let mut sketches = vec![
        arch("Rg5", true),
        arch("Rg5", false),
        spline(&bow, false, "Rg5"),
    ];
    // Off the axis, so the copy lies beside it.
    for sketch in &mut sketches[..2] {
        for n in 1..=3 {
            let at = sketch.point_position(id(n)).expect("a point of the arc");
            sketch.apply_change(SketchChange::MovePoint {
                id: id(n),
                pos: Point2D::new(at.x + 40.0, at.y),
            });
        }
    }
    for mut sketch in sketches {
        sketch.apply_change(SketchChange::SetPattern {
            id: id(500),
            pattern: SketchPattern {
                sources: vec![TEXT],
                kind: PatternKind::Mirror { axis: Y_AXIS },
                mixed_ids: false,
            },
        });
        let source = placed(&sketch, TEXT);
        let copy = placed(&sketch, copy_id(id(500), TEXT, 1));
        for (a, b) in source.letters.iter().zip(&copy.letters) {
            for (a, b) in corners(a).iter().zip(corners(b)) {
                let mirrored = Point2D::new(-a.x, a.y);
                assert!(mirrored.distance(b) < 1e-6, "{mirrored:?} {b:?}");
            }
        }
    }
}

#[test]
fn a_dragged_end_takes_the_letters_along() {
    let mut sketch = arch("OK", true);
    sketch.apply_change(SketchChange::MovePoint {
        id: id(3),
        pos: Point2D::new(0.0, 20.0),
    });
    let text = placed(&sketch, TEXT);
    for letter in &text.letters {
        let middle = middle(letter);
        assert!(middle.x > 5.0 && middle.y > 5.0, "{middle:?}");
    }
    sketch.apply_change(SketchChange::DeleteEntity { id: CURVE });
    assert!(sketch.text(TEXT).is_none(), "it goes with its curve");
}

#[test]
fn a_text_on_a_copy_goes_with_the_copy() {
    const MIRROR: Uuid = Uuid::from_u128(0x33);
    const SECOND: Uuid = Uuid::from_u128(0x34);
    let mut sketch = arch("", true);
    sketch.apply_change(SketchChange::DeleteEntity { id: TEXT });
    let mirror = |sources: Vec<Uuid>, axis| SketchPattern {
        sources,
        kind: PatternKind::Mirror { axis },
        mixed_ids: false,
    };
    let copy = copy_id(MIRROR, CURVE, 1);
    let text = SketchText {
        on: copy,
        content: "OK".to_owned(),
        font: SketchFont::default(),
        height: HEIGHT,
        align: TextAlign::Center,
        stands: TextPlace::OnLine,
        mirrored: false,
        turned: false,
    };
    for change in [
        SketchChange::SetPattern {
            id: MIRROR,
            pattern: mirror(vec![CURVE], X_AXIS),
        },
        SketchChange::AddEntity {
            id: TEXT,
            entity: SketchEntity::Text(Box::new(text)),
        },
    ] {
        sketch.apply_change(change);
    }
    let without_mirror = SketchChange::DeletePattern { id: MIRROR };

    // A Mirror of the text loses its copy with it.
    let mut twice = sketch.clone();
    twice.apply_change(SketchChange::SetPattern {
        id: SECOND,
        pattern: mirror(vec![TEXT], Y_AXIS),
    });
    let texts = |sketch: &Sketch| {
        let entities = sketch.entities.iter();
        entities
            .filter(|(id, _)| sketch.text(*id).is_some())
            .count()
    };
    assert_eq!(texts(&twice), 2);
    twice.apply_change(without_mirror.clone());
    assert_eq!(texts(&twice), 0);

    let profile = profile_with_texts(id(1), &sketch, &NoProject);
    let letters = &profile.texts[0].letters.regions[0];
    let picks = RegionSelection::Regions(vec![profile.pick(letters, letters.probe)]);
    let mut pd = PersistentData::default();
    common::add(&mut pd, 1, ModelingOperation::Sketch(sketch));
    let extrude = Extrude {
        sketch_id: id(1),
        extent: ExtrudeExtent::Blind { depth: 1.0 },
        picked_mode: Some(ExtrudeMode::Add),
        regions: picks,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    };
    common::add(&mut pd, 2, ModelingOperation::Extrude(extrude));
    assert!(pd.build().errors.is_empty());
    pd.apply(ModelingTransaction::Edit {
        step_id: id(1),
        change: ModelingChange::Sketch(without_mirror),
    });
    let built = pd.build();
    let said: Vec<String> = built.errors.iter().map(|e| e.error.to_string()).collect();
    assert_eq!(
        said,
        ["A picked text was deleted from its sketch. Undo that, or pick the regions again."]
    );
}

#[test]
fn letters_on_a_curve_are_areas_of_their_own() {
    let sketch = arch("OK", true);
    let profile = profile_with_texts(id(1), &sketch, &NoProject);
    assert_eq!(profile.texts.len(), 1);
    // The arc runs along under them and cuts none.
    assert!(profile.texts[0].letters.regions.len() >= 2);
}
