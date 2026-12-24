// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;
use common::add;
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::import::Import;
use modeling_module::operation::lid::Lid;
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, HandleAnchor, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{LidError, WalkError};
use modeling_module::topo::name::{LidPart, NameTag, TopoRef};
use occara::geom::{Direction, Point, Transformation, Vector};
use occara::shape::{AddableToWire, Edge, Face, Shape, Wire};
use std::f64::consts::PI;
use std::sync::Arc;
use uuid::Uuid;

const LID: u128 = 2;
/// The plate over an 80 by 50 box and the lip in its 76 by 46 opening.
const BOX_LID: f64 = 80.0 * 50.0 * 2.0 + (75.6 * 45.6 - 72.4 * 42.4) * 4.0;

struct Files(Arc<project::Attachment>);

impl ProjectInputs for Files {
    fn attachment(&self, _id: project::AttachmentId) -> Option<Arc<project::Attachment>> {
        Some(Arc::clone(&self.0))
    }
}

/// A part holding only the import of `solid` written to a STEP file.
fn imported(solid: &Shape) -> (Files, PersistentData) {
    let product = occara::step::Product {
        name: "Box".into(),
        content: occara::step::Content::Part(solid.clone(), None),
    };
    let reg = project::ModuleRegistry::new();
    let mut project = project::Project::new();
    let mut cb = project::ChangeBuilder::from(&project);
    let attachment = cb.add_attachment(occara::step::write(&product).unwrap());
    project.apply_changes(cb, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let files = Files(Arc::clone(view.attachment(attachment).unwrap()));
    let mut pd = PersistentData::default();
    let import = Import {
        attachment,
        file_name: "box.step".into(),
    };
    add(&mut pd, 1, ModelingOperation::Import(import));
    (files, pd)
}

fn polygon(corners: &[[f64; 3]]) -> Face {
    let p = |i: usize| {
        let [x, y, z] = corners[i % corners.len()];
        Point::new(x, y, z)
    };
    let edges: Vec<Edge> = (0..corners.len())
        .map(|i| Edge::line(&p(i), &p(i + 1)).unwrap())
        .collect();
    let edges: Vec<&dyn AddableToWire> = edges.iter().map(|e| e as _).collect();
    Wire::new(&edges).unwrap().face().unwrap()
}

fn block(min: [f64; 3], max: [f64; 3]) -> Shape {
    let [z, up] = [min[2], max[2] - min[2]];
    polygon(&[
        [min[0], min[1], z],
        [max[0], min[1], z],
        [max[0], max[1], z],
        [min[0], max[1], z],
    ])
    .extrude(&Vector::new(0.0, 0.0, up))
    .unwrap()
}

fn rod(x: f64, y: f64, bottom: f64, radius: f64, top: f64) -> Shape {
    let axis = Point::new(x, y, bottom).plane_axis_with(&Direction::z());
    Shape::cylinder(&axis, radius, top - bottom).unwrap()
}

fn joined(a: &Shape, b: &Shape) -> Shape {
    let union = a.fuse(b).unwrap().unify_same_domain();
    union.shape().unwrap()
}

/// An 80 by 50 by 30 box with walls and a floor of 2, open at the top.
fn hollow() -> Shape {
    block([0.0; 3], [80.0, 50.0, 30.0])
        .subtract(&block([2.0, 2.0, 2.0], [78.0, 48.0, 40.0]))
        .unwrap()
}

fn middle(point: &Point) -> [f64; 3] {
    [point.x(), point.y(), point.z()]
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

/// The largest face at height `z`.
fn rim_at(built: &BuiltModel, z: f64) -> TopoRef {
    built
        .shape
        .faces()
        .filter(|f| f.surface().as_plane().is_some())
        .filter(|f| near(f.centroid().unwrap().z(), z))
        .max_by(|a, b| a.area().unwrap().total_cmp(&b.area().unwrap()))
        .map(|f| {
            built
                .names
                .reference(&Shape::from_face(&f), &built.shape)
                .unwrap()
        })
        .unwrap()
}

/// `solid` imported, with `lid` on the rim `pick` chooses.
fn with_lid(
    solid: &Shape,
    lid: Lid,
    pick: impl Fn(&BuiltModel) -> TopoRef,
) -> (Files, PersistentData) {
    let (files, mut pd) = imported(solid);
    let rim = Some(pick(&pd.build_with(&files)));
    add(&mut pd, LID, ModelingOperation::Lid(Lid { rim, ..lid }));
    (files, pd)
}

fn lidded(solid: &Shape, lid: Lid, pick: impl Fn(&BuiltModel) -> TopoRef) -> BuiltModel {
    let (files, pd) = with_lid(solid, lid, pick);
    pd.build_with(&files)
}

fn on_top(built: &BuiltModel) -> TopoRef {
    rim_at(built, 30.0)
}

/// The lid alone.
fn lid_of(built: &BuiltModel) -> Shape {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let step = Uuid::from_u128(LID);
    let mut lids = built.shape.solids().into_iter().filter(|solid| {
        solid.faces().all(|face| {
            let name = built.names.name_of(&Shape::from_face(&face));
            name.is_some_and(|name| name.step == step)
        })
    });
    let lid = lids.next().expect("a lid");
    assert!(lids.next().is_none());
    assert!(lid.is_valid() && lid.is_closed_solid());
    lid
}

/// Asserts that every face and edge of the lid has a name of its own.
fn assert_told_apart(built: &BuiltModel) {
    let lid = lid_of(built);
    let subshapes = lid.faces().map(|f| Shape::from_face(&f));
    let subshapes = subshapes.chain(lid.edges().map(|e| Shape::from_edge(&e)));
    let mut seen = std::collections::HashMap::new();
    for sub in subshapes {
        let name = built.names.name_of(&sub).expect("it is named").clone();
        if let Some(other) = seen.insert(name.clone(), sub.clone()) {
            assert!(other.is_same(&sub), "shared name: {name:#?}");
        }
    }
    common::assert_numbered_apart(built);
}

/// Asserts that the lip of the lid keeps `gap` from the body and the lid cuts into nothing.
fn assert_fits(built: &BuiltModel, solid: &Shape, gap: f64) {
    let lid = lid_of(built);
    let shared = solid.common(&lid).unwrap().volume();
    assert!(shared.abs() < 1e-6, "{shared}");
    let step = Uuid::from_u128(LID);
    let mut sides = 0;
    for face in lid.faces() {
        let face = Shape::from_face(&face);
        let name = built.names.name_of(&face).unwrap();
        assert_eq!(name.step, step);
        if name.untwined().tag
            == (NameTag::Lid {
                part: LidPart::LipOutside,
            })
        {
            let distance = solid.distance(&face).unwrap().value;
            assert!(distance > gap - 1e-3, "{distance}");
            sides += 1;
        }
    }
    assert!(sides > 0);
}

fn assert_volume(shape: &Shape, volume: f64) {
    let made = shape.volume();
    assert!((made - volume).abs() < volume * 1e-7, "{made} vs {volume}");
}

/// Asserts that the lid failed with `error` and left the body as it was.
fn assert_refused(solid: &Shape, lid: Lid, pick: impl Fn(&BuiltModel) -> TopoRef, error: LidError) {
    let built = lidded(solid, lid, pick);
    let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
    assert_eq!(errors, [&WalkError::Lid(error)]);
    assert_volume(&built.shape, solid.volume());
}

fn notes(built: &BuiltModel) -> Vec<&str> {
    built.notes.iter().map(|n| &*n.message).collect()
}

#[test]
fn a_box_gets_a_plate_with_a_lip_as_a_part_of_its_own() {
    let built = lidded(&hollow(), Lid::default(), on_top);
    assert_eq!(built.shape.solids().len(), 2);
    assert_eq!(built.bodies.len(), 2);
    assert_volume(&lid_of(&built), BOX_LID);
    assert_fits(&built, &hollow(), 0.2);
    assert!(built.notes.is_empty() && built.warnings.is_empty());
}

#[test]
fn an_edge_of_the_rim_picks_the_rim() {
    let edge = |[x, y, z]: [f64; 3]| {
        move |built: &BuiltModel| {
            let edge = built.shape.edges().find(|e| {
                let at = middle(&e.centroid().unwrap());
                near(at[0], x) && near(at[1], y) && near(at[2], z)
            });
            let edge = Shape::from_edge(&edge.expect("an edge lies there"));
            built.names.reference(&edge, &built.shape).unwrap()
        }
    };
    for at in [[40.0, 0.0, 30.0], [40.0, 2.0, 30.0], [80.0, 25.0, 30.0]] {
        assert_volume(
            &lid_of(&lidded(&hollow(), Lid::default(), edge(at))),
            BOX_LID,
        );
    }
    let below = edge([40.0, 0.0, 0.0]);
    assert_refused(&hollow(), Lid::default(), below, LidError::NotRim);
}

#[test]
fn a_rim_may_face_any_way() {
    let axis = Point::new(3.0, 4.0, 5.0).axis_with(&Direction::new(1.0, 2.0, 0.5).unwrap());
    let turned = hollow()
        .transform_op(&Transformation::rotation(&axis, 2.0))
        .shape()
        .unwrap();
    let ring = 80.0 * 50.0 - 76.0 * 46.0;
    let built = lidded(&turned, Lid::default(), |built| {
        let face = built.shape.faces().find(|f| near(f.area().unwrap(), ring));
        built
            .names
            .reference(&Shape::from_face(&face.unwrap()), &built.shape)
            .unwrap()
    });
    assert_volume(&lid_of(&built), BOX_LID);
    assert_fits(&built, &turned, 0.2);
}

#[test]
fn every_face_is_named_by_what_it_is() {
    let built = lidded(&hollow(), Lid::default(), on_top);
    let count = |part: LidPart| {
        lid_of(&built)
            .faces()
            .filter_map(|f| built.names.name_of(&Shape::from_face(&f)))
            .filter(|n| n.tag == NameTag::Lid { part })
            .count()
    };
    assert_eq!(count(LidPart::Top), 1);
    assert_eq!(count(LidPart::Underside), 1);
    assert_eq!(count(LidPart::LipEnd), 1);
    assert_eq!(count(LidPart::Ceiling), 1);
    assert_eq!(count(LidPart::Side), 4);
    assert_eq!(count(LidPart::LipOutside), 4);
    assert_eq!(count(LidPart::LipInside), 4);
    assert_eq!(lid_of(&built).faces().count(), 16);
    assert_told_apart(&built);
}

#[test]
fn picks_on_a_lid_survive_other_sizes() {
    let small = lidded(&hollow(), Lid::default(), on_top);
    let other = Lid {
        thickness: 3.0,
        lip_height: 9.0,
        lip_thickness: 2.5,
        gap: 0.4,
        ..Lid::default()
    };
    let large = lidded(&hollow(), other, on_top);
    let side = |shape: &Shape| {
        let at = middle(&shape.as_face().unwrap().centroid().unwrap());
        [at[0] - 40.0, at[1] - 25.0].map(|d| if d.abs() < 1.0 { 0.0 } else { d.signum() })
    };
    for face in lid_of(&small).faces() {
        let face = Shape::from_face(&face);
        let name = small.names.name_of(&face).unwrap();
        let [found] = large.names.resolve(name) else {
            panic!("{name:?} names one face");
        };
        assert_eq!(side(&found.shape), side(&face));
    }
}

#[test]
fn a_round_can_and_no_gap_work() {
    let can = rod(0.0, 0.0, 0.0, 25.0, 30.0)
        .subtract(&rod(0.0, 0.0, 2.0, 23.0, 31.0))
        .unwrap();
    for gap in [0.0, 0.1, 0.4] {
        let lid = Lid {
            gap,
            ..Lid::default()
        };
        let built = lidded(&can, lid, on_top);
        let outer = 23.0 - gap;
        let inner = outer - 1.6;
        let volume = PI * (625.0 * 2.0 + (outer * outer - inner * inner) * 4.0);
        assert_volume(&lid_of(&built), volume);
        assert_fits(&built, &can, gap);
    }
}

/// A flat cut at x = 15 through a ring around the z axis, which splines bound.
fn spline_outline() -> Face {
    let y = Direction::new(0.0, 1.0, 0.0).unwrap();
    let circle = Edge::circle(&Point::new(20.0, 0.0, 0.0), &y, 8.0).unwrap();
    let axis = Point::origin().axis_with(&Direction::z());
    let ring = Wire::new(&[&circle]).unwrap().face().unwrap();
    let ring = ring.revolve_op(&axis, 2.0 * PI).shape().unwrap();
    let cut = ring
        .subtract(&block([-60.0, -40.0, -20.0], [15.0, 40.0, 20.0]))
        .unwrap();
    let outline = cut.faces().find(|f| f.surface().as_plane().is_some());
    outline.unwrap()
}

#[test]
fn a_curved_outline_gets_an_even_gap() {
    let outline = spline_outline();
    let inner = outline.offset_outline_op(-1.5).shape().unwrap();
    let inner = inner.faces().next().unwrap();
    let along = |d: f64| Vector::new(d, 0.0, 0.0);
    let hollow = outline
        .extrude(&along(20.0))
        .unwrap()
        .subtract(&inner.extrude(&along(18.0)).unwrap())
        .unwrap();
    let built = lidded(&hollow, Lid::default(), open_rim);
    let lid = lid_of(&built);
    let mut least = f64::MAX;
    for face in lid.faces() {
        let name = built.names.name_of(&Shape::from_face(&face)).unwrap();
        if name.untwined().tag
            != (NameTag::Lid {
                part: LidPart::LipOutside,
            })
        {
            continue;
        }
        for edge in face.edges() {
            for p in edge.sample(9).unwrap() {
                let p = Shape::from_vertex(&occara::shape::Vertex::from_point(&p));
                least = least.min(hollow.distance(&p).unwrap().value);
            }
        }
    }
    assert!((least - 0.2).abs() < 2e-3, "{least}");
}

/// An 80 by 50 by 30 box with a 76 by 46 opening whose walls lean in by `degrees`.
fn leaning(degrees: f64) -> Shape {
    let mut loft = occara::shape::Loft::new_solid();
    let at = |z: f64, by: f64| {
        polygon(&[
            [2.0 + by, 2.0 + by, z],
            [78.0 - by, 2.0 + by, z],
            [78.0 - by, 48.0 - by, z],
            [2.0 + by, 48.0 - by, z],
        ])
        .outer_wire()
        .unwrap()
    };
    let by = 28.0 * degrees.to_radians().tan();
    let hole = loft
        .add_wires(&[&at(2.0, by), &at(30.0, 0.0)])
        .build()
        .unwrap();
    block([0.0; 3], [80.0, 50.0, 30.0]).subtract(&hole).unwrap()
}

#[test]
fn a_leaning_wall_keeps_the_whole_gap_at_the_tip_of_the_lip() {
    for degrees in [0.5, 1.0, 2.8, 4.0] {
        let boxed = leaning(degrees);
        for gap in [0.1, 0.2, 0.4] {
            let lid = Lid {
                gap,
                ..Lid::default()
            };
            let built = lidded(&boxed, lid, on_top);
            let by = 2.0 * (gap + 4.0 * degrees.to_radians().tan());
            let (x, y) = (76.0 - by, 46.0 - by);
            let ring = x * y - (x - 3.2) * (y - 3.2);
            assert_volume(&lid_of(&built), 8000.0 + ring * 4.0);
            // The gap is measured along the rim, so straight to the wall it is a little less.
            assert_fits(&built, &boxed, gap * degrees.to_radians().cos());
            assert_eq!(notes(&built), [""; 0]);
        }
    }
}

/// `hollow` with the corners of its opening rounded by `radius`.
fn rounded(radius: f64) -> Shape {
    let hole = block([2.0, 2.0, 2.0], [78.0, 48.0, 40.0]);
    let mut fillet = hole.fillet().unwrap();
    for edge in hole.edges() {
        if near(edge.centroid().unwrap().z(), 21.0) {
            fillet.add(radius, &edge).unwrap();
        }
    }
    block([0.0; 3], [80.0, 50.0, 30.0])
        .subtract(&fillet.build().unwrap())
        .unwrap()
}

#[test]
fn rounded_corners_get_a_lip_whatever_their_radius() {
    // With 1.8 the gap and the lip take the corner down to nothing, with 1 past it.
    for radius in [1.0, 1.8, 5.0] {
        let boxed = rounded(radius);
        let built = lidded(&boxed, Lid::default(), on_top);
        let area = |by: f64| {
            let corner = (radius - by).max(0.0);
            (76.0 - 2.0 * by) * (46.0 - 2.0 * by) - (4.0 - PI) * corner * corner
        };
        assert_volume(&lid_of(&built), 8000.0 + (area(0.2) - area(1.8)) * 4.0);
        assert_fits(&built, &boxed, 0.2);
        assert_told_apart(&built);
    }
}

/// A box open towards +x at x = 30. A spline and three lines bound its opening, with corners
/// of `radius` between the lines.
fn spline_and_arcs(radius: f64) -> Shape {
    let along = |d: f64| Vector::new(d, 0.0, 0.0);
    let cut = block([15.0, -15.0, -20.0], [35.0, 15.0, 4.0]);
    let mut fillet = cut.fillet().unwrap();
    for edge in cut.edges() {
        let [x, _, z] = middle(&edge.centroid().unwrap());
        if near(x, 25.0) && near(z, 4.0) {
            fillet.add(radius, &edge).unwrap();
        }
    }
    let curved = spline_outline().extrude(&along(20.0)).unwrap();
    let hole = curved.intersect(&fillet.build().unwrap()).unwrap();
    block([10.0, -20.0, -15.0], [30.0, 20.0, 10.0])
        .subtract(&hole)
        .unwrap()
}

/// The only flat face with a hole.
fn open_rim(built: &BuiltModel) -> TopoRef {
    let rim = built
        .shape
        .faces()
        .find(|f| f.surface().as_plane().is_some() && f.has_holes());
    built
        .names
        .reference(&Shape::from_face(&rim.unwrap()), &built.shape)
        .unwrap()
}

#[test]
fn an_outline_of_splines_and_arcs_gets_a_lip() {
    // 1.8 is taken down to nothing, which the kernel can't do beside a spline.
    for radius in [1.8, 2.5] {
        let boxed = spline_and_arcs(radius);
        let built = lidded(&boxed, Lid::default(), open_rim);
        assert_fits(&built, &boxed, 0.199);
        assert_eq!(notes(&built), [""; 0]);
    }
    // The kernel fails on a smaller corner. That is not for want of room.
    let boxed = spline_and_arcs(1.0);
    assert_refused(&boxed, Lid::default(), open_rim, LidError::Kernel);
}

#[test]
fn a_low_rib_across_a_long_opening_is_not_cut() {
    let open = block([0.0; 3], [164.0, 104.0, 30.0])
        .subtract(&block([2.0, 2.0, 2.0], [162.0, 102.0, 40.0]))
        .unwrap();
    for y in [20.0, 24.0, 28.0, 40.0] {
        let boxed = joined(&open, &block([1.0, y, 1.0], [163.0, y + 2.0, 29.0]));
        let built = lidded(&boxed, Lid::default(), on_top);
        assert_fits(&built, &boxed, 0.2);
        let ring = |y: f64| (160.0 - 0.4) * (y - 0.4) - (160.0 - 3.6) * (y - 3.6);
        let lips = (ring(y - 2.0) + ring(100.0 - y)) * 4.0;
        assert_volume(&lid_of(&built), 164.0 * 104.0 * 2.0 + lips);
    }
}

#[test]
fn a_free_post_in_the_lip_is_in_the_way() {
    let boxed = joined(&hollow(), &rod(6.0, 21.4, 1.0, 3.0, 30.0));
    assert_refused(&boxed, Lid::default(), on_top, LidError::InTheWay);
    // The lip then ends 0.2 before the post.
    let thin = Lid {
        lip_thickness: 0.6,
        ..Lid::default()
    };
    assert_fits(&lidded(&boxed, thin, on_top), &boxed, 0.2);
}

#[test]
fn a_part_of_an_opening_without_a_lip_is_told() {
    let line = "A part of the opening gets no lip.";
    let open = block([0.0; 3], [104.0, 64.0, 30.0])
        .subtract(&block([2.0, 2.0, 2.0], [102.0, 62.0, 40.0]))
        .unwrap();
    // A rib cuts off a twelfth of the opening, a shelf fills a third of it.
    let rib = block([10.0, 1.0, 1.0], [12.0, 63.0, 29.0]);
    let shelf = block([1.0, 1.0, 20.0], [35.0, 63.0, 29.0]);
    for inside in [rib, shelf] {
        let boxed = joined(&open, &inside);
        let built = lidded(&boxed, Lid::default(), on_top);
        assert_fits(&built, &boxed, 0.2);
        assert_eq!(notes(&built), [line]);
    }
    // Both parts beside a rib in the middle get one.
    let boxed = joined(&open, &block([50.0, 1.0, 1.0], [52.0, 63.0, 29.0]));
    assert_eq!(notes(&lidded(&boxed, Lid::default(), on_top)), [""; 0]);
}

/// Puts `count` ribs and posts at random into the box and compares what the step says with what
/// the lid and the box share.
fn scan(count: u32) {
    let plain = lid_of(&lidded(&hollow(), Lid::default(), on_top));
    let below = block([0.0; 3], [80.0, 50.0, 30.0]);
    let lip = plain.intersect(&below).unwrap();
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = |low: f64, high: f64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        #[allow(clippy::cast_precision_loss)]
        let share = (seed >> 11) as f64 / (1_u64 << 53) as f64;
        low + (high - low) * share
    };
    let (mut made, mut refused, mut most) = (0, 0, 0.0_f64);
    let mut wrong = Vec::new();
    for case in 0..count {
        let top = if random(0.0, 1.0) < 0.3 {
            30.0
        } else {
            random(25.0, 30.0)
        };
        let (x, y) = (random(2.0, 78.0), random(2.0, 48.0));
        let inside = if random(0.0, 1.0) < 0.5 {
            rod(x, y, 1.0, random(0.3, 5.0), top)
        } else {
            let (length, width) = (random(1.0, 90.0), random(0.3, 3.0));
            let axis = Point::new(x, y, 0.0).axis_with(&Direction::z());
            block([x, y, 1.0], [x + length, y + width, top])
                .transform_op(&Transformation::rotation(&axis, random(0.0, 2.0 * PI)))
                .shape()
                .unwrap()
        };
        // What sticks out of the box is cut off in the middle of its walls.
        let inside = inside
            .intersect(&block([1.0; 3], [79.0, 49.0, 31.0]))
            .unwrap();
        let boxed = joined(&hollow(), &inside);
        let what = format!("case {case} at {x} {y} up to {top}");
        let built = lidded(&boxed, Lid::default(), on_top);
        let errors: Vec<&WalkError> = built.errors.iter().map(|e| &e.error).collect();
        if errors.is_empty() {
            let shared = boxed.common(&lid_of(&built)).unwrap().volume().abs();
            most = most.max(shared);
            made += 1;
            if shared > 1e-4 {
                wrong.push(format!("{what} shares {shared}"));
            }
        } else {
            let apart = inside.distance(&lip).unwrap().value;
            if errors != [&WalkError::Lid(LidError::InTheWay)] || apart > 0.196 {
                wrong.push(format!("{what} is {apart} away and refused: {errors:?}"));
            }
            refused += 1;
        }
    }
    println!("{made} made, {refused} refused, at most {most:e} mm³ shared");
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(made > count / 4 && refused > count / 20);
}

#[test]
fn no_rib_or_post_ends_up_in_a_lip() {
    scan(40);
}

#[test]
#[ignore = "takes minutes, run with --run-ignored only"]
fn no_rib_or_post_of_many_ends_up_in_a_lip() {
    scan(1000);
}

#[test]
fn a_lip_goes_around_a_post_in_a_corner() {
    let corner = |top: f64| joined(&hollow(), &rod(72.0, 42.0, 1.0, 7.0, top));
    let mut volumes = Vec::new();
    // The pocket behind the post is an opening of its own in the rim. Lower down it is too small
    // for a word.
    let covered = "A small opening is covered without a lip.";
    for (top, said) in [(30.0, vec![covered]), (28.0, vec![])] {
        let boxed = corner(top);
        let built = lidded(&boxed, Lid::default(), on_top);
        assert_fits(&built, &boxed, 0.2);
        assert_told_apart(&built);
        assert_eq!(notes(&built), said);
        volumes.push(lid_of(&built).volume());
    }
    // Around the post the lip is longer than into the corner behind it.
    assert!(volumes[0] > BOX_LID + 1.0, "{volumes:?}");
    // A post that ends within the lip's height makes the same lip as one up to the rim.
    assert!((volumes[0] - volumes[1]).abs() < 1e-3, "{volumes:?}");
    // One that ends below the lip leaves it alone.
    let low = lidded(&corner(25.0), Lid::default(), on_top);
    assert_volume(&lid_of(&low), BOX_LID);
}

#[test]
fn every_large_opening_gets_a_lip_and_small_ones_are_covered() {
    let wall = block([30.0, 1.0, 1.0], [32.0, 49.0, 30.0]);
    let screw = |x| rod(x, 25.0, 5.0, 0.4, 40.0);
    let boxed = joined(&hollow(), &wall)
        .subtract(&rod(31.0, 10.0, 5.0, 0.5, 40.0))
        .unwrap();
    let ring = |x: f64, y: f64| (x - 0.4) * (y - 0.4) - (x - 3.6) * (y - 3.6);
    let volume = 8000.0 + (ring(28.0, 46.0) + ring(46.0, 46.0)) * 4.0;
    let built = lidded(&boxed, Lid::default(), on_top);
    assert_volume(&lid_of(&built), volume);
    assert_fits(&built, &boxed, 0.2);
    assert_eq!(notes(&built), ["A small opening is covered without a lip."]);
    assert_told_apart(&built);
    let more = boxed
        .subtract(&screw(31.0))
        .unwrap()
        .subtract(&screw(79.0))
        .unwrap();
    assert_eq!(
        notes(&lidded(&more, Lid::default(), on_top)),
        ["3 small openings are covered without a lip."]
    );
}

#[test]
fn a_rounded_inner_edge_still_opens_the_rim() {
    let boxed = hollow();
    let mut fillet = boxed.fillet().unwrap();
    for edge in boxed.edges() {
        let [x, y, z] = middle(&edge.centroid().unwrap());
        let outer = near(x, 0.0) || near(x, 80.0) || near(y, 0.0) || near(y, 50.0);
        if near(z, 30.0) && !outer {
            fillet.add(0.8, &edge).unwrap();
        }
    }
    let boxed = fillet.build().unwrap();
    let built = lidded(&boxed, Lid::default(), on_top);
    assert_volume(&lid_of(&built), BOX_LID);
}

#[test]
fn faces_without_an_opening_are_refused() {
    let solid = block([0.0; 3], [80.0, 50.0, 30.0]);
    assert_refused(&solid, Lid::default(), on_top, LidError::NotRim);
    let boss = joined(&solid, &rod(40.0, 25.0, 29.0, 5.0, 36.0));
    assert_refused(&boss, Lid::default(), on_top, LidError::NotRim);
    let floor = |built: &BuiltModel| rim_at(built, 0.0);
    assert_refused(&hollow(), Lid::default(), floor, LidError::NotRim);
}

#[test]
fn a_notch_through_the_rim_is_named() {
    let notch = block([35.0, -1.0, 25.0], [45.0, 3.0, 31.0]);
    let notched = hollow().subtract(&notch).unwrap();
    assert_refused(&notched, Lid::default(), on_top, LidError::Broken);
    let bracket = block([0.0; 3], [80.0, 50.0, 30.0])
        .subtract(&block([10.0, 10.0, -1.0], [90.0, 60.0, 31.0]))
        .unwrap();
    assert_refused(&bracket, Lid::default(), on_top, LidError::NotRim);
}

#[test]
fn a_rim_with_something_above_it_is_refused() {
    // The lower face of a step in the rim, a handle over the opening and a post through it.
    let step = hollow()
        .subtract(&block([1.0, 1.0, 28.0], [79.0, 49.0, 31.0]))
        .unwrap();
    let lower = |built: &BuiltModel| rim_at(built, 28.0);
    assert_refused(&step, Lid::default(), lower, LidError::Blocked);
    let post = joined(&hollow(), &rod(40.0, 25.0, 1.0, 5.0, 33.0));
    assert_refused(&post, Lid::default(), on_top, LidError::Blocked);
    let tower = joined(&hollow(), &block([-20.0, 0.0, 0.0], [0.0, 50.0, 40.0]));
    assert_refused(&tower, Lid::default(), on_top, LidError::Blocked);
}

#[test]
fn the_top_of_a_step_takes_a_lid() {
    let step = hollow()
        .subtract(&block([1.0, 1.0, 28.0], [79.0, 49.0, 31.0]))
        .unwrap();
    let built = lidded(&step, Lid::default(), on_top);
    assert_volume(&lid_of(&built), BOX_LID);
    assert_fits(&built, &step, 0.2);
}

#[test]
fn a_lip_without_room_is_refused() {
    let thick = |lip_thickness| Lid {
        lip_thickness,
        ..Lid::default()
    };
    assert_refused(&hollow(), thick(25.0), on_top, LidError::TooNarrow);
    assert_refused(&hollow(), thick(40.0), on_top, LidError::TooNarrow);
    let shallow = block([0.0; 3], [80.0, 50.0, 30.0])
        .subtract(&block([2.0, 2.0, 27.0], [78.0, 48.0, 40.0]))
        .unwrap();
    assert_refused(&shallow, Lid::default(), on_top, LidError::InTheWay);
    let short = Lid {
        lip_height: 2.5,
        ..Lid::default()
    };
    lid_of(&lidded(&shallow, short, on_top));
}

#[test]
fn a_stop_on_the_wall_blocks_a_lip_that_reaches_past_it() {
    let stop = block([39.6, 1.0, 26.8], [40.2, 2.6, 27.6]);
    let boxed = joined(&hollow(), &stop);
    assert_refused(&boxed, Lid::default(), on_top, LidError::InTheWay);
    let short = Lid {
        lip_height: 2.0,
        ..Lid::default()
    };
    lid_of(&lidded(&boxed, short, on_top));
}

#[test]
fn a_lid_without_a_body_or_its_rim_says_so() {
    let mut pd = PersistentData::default();
    let rim = Some(on_top(&{
        let (files, pd) = imported(&hollow());
        pd.build_with(&files)
    }));
    add(
        &mut pd,
        LID,
        ModelingOperation::Lid(Lid {
            rim,
            ..Lid::default()
        }),
    );
    let errors: Vec<WalkError> = pd.build().errors.into_iter().map(|e| e.error).collect();
    assert_eq!(errors, [WalkError::Lid(LidError::NoBody)]);
    let mut pd = PersistentData::default();
    add(&mut pd, LID, ModelingOperation::Lid(Lid::default()));
    assert!(pd.build().errors.is_empty());
}

#[test]
fn a_drafted_lid_shows_its_thickness_on_the_plate() {
    let (files, pd) = imported(&hollow());
    let rim = Some(on_top(&pd.build_with(&files)));
    let step = Step {
        id: Uuid::from_u128(LID),
        name: "Lid 1".into(),
        operation: ModelingOperation::Lid(Lid {
            rim,
            ..Lid::default()
        }),
        part_number: None,
        expressions: Vec::new(),
        suppressed: false,
        piece_marks: vec![],
    };
    let session = SessionData {
        draft: Some(Draft {
            item: step,
            origin: DraftOrigin::New(None),
            preview: true,
            history: Vec::new(),
            redo: Vec::new(),
        }),
        ..SessionData::default()
    };
    let built = pd.build_session_with(&session, &files);
    let preview = built.preview.expect("the draft is previewed");
    assert_eq!(preview.added.len(), 1);
    let Some(HandleAnchor::Arrow { origin, direction }) = preview.handle else {
        panic!("an arrow");
    };
    assert!(near(origin[0], 40.0) && near(origin[1], 25.0) && near(origin[2], 30.0));
    assert!(near(direction[2], 1.0));
}

#[test]
fn changes_turn_one_lid_into_another_and_a_saved_lid_may_lack_fields() {
    let mut lid = Lid::default();
    let target = Lid {
        rim: Some(on_top(&{
            let (files, pd) = imported(&hollow());
            pd.build_with(&files)
        })),
        thickness: 3.0,
        lip_height: 5.0,
        lip_thickness: 2.0,
        gap: 0.0,
    };
    let changes = lid.changes_to(&target);
    assert_eq!(changes.len(), 5);
    for change in changes {
        lid.apply_change(change);
    }
    assert_eq!(lid, target);
    assert!(lid.changes_to(&target).is_empty());
    assert_eq!(serde_json::from_str::<Lid>("{}").unwrap(), Lid::default());
}
