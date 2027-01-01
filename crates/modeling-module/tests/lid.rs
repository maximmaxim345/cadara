// Expected values come from the platform's math library, independent of `sketch_solver::math`.
#![allow(clippy::disallowed_methods)]

mod common;
use common::{add, rect_sketch, square_sketch};
use modeling_module::inputs::ProjectInputs;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::import::{FileFormat, Import};
use modeling_module::operation::lid::Lid;
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{Plane, Sketch, SketchEntity, SketchPlane};
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::{BuiltModel, HandleAnchor, PersistentData, Step};
use modeling_module::session_data::{Draft, DraftOrigin, SessionData};
use modeling_module::step_error::{LidError, WalkError};
use modeling_module::topo::name::{LidPart, NameTag, SnapFace, SnapPart, TopoRef};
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
        placed_as_written: true,
        part: None,
        names: None,
        format: FileFormat::Step,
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

/// `lid` on the box as an open dialog previews it, while its handle is dragged or not.
fn drafted(lid: Lid, handle_drag: bool) -> BuiltModel {
    let (files, pd) = imported(&hollow());
    let rim = Some(on_top(&pd.build_with(&files)));
    let step = Step {
        id: Uuid::from_u128(LID),
        name: "Lid 1".into(),
        operation: ModelingOperation::Lid(Lid { rim, ..lid }),
        part_number: None,
        expressions: Vec::new(),
        suppressed: false,
        merged: false,
        piece_marks: vec![],
        joins_touching: true,
    };
    let session = SessionData {
        draft: Some(Draft {
            item: step,
            origin: DraftOrigin::New(None),
            preview: true,
            history: Vec::new(),
            redo: Vec::new(),
        }),
        handle_drag,
        ..SessionData::default()
    };
    pd.build_session_with(&session, &files)
}

#[test]
fn a_drafted_lid_shows_its_thickness_on_the_plate() {
    let built = drafted(Lid::default(), false);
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
        snap: true,
        snap_size: 0.6,
    };
    let changes = lid.changes_to(&target);
    assert_eq!(changes.len(), 7);
    for change in changes {
        lid.apply_change(change);
    }
    assert_eq!(lid, target);
    assert!(lid.changes_to(&target).is_empty());
    let empty: Lid = serde_json::from_str("{}").unwrap();
    let snap_size = empty.snap_size;
    assert_eq!(
        empty,
        Lid {
            snap_size,
            ..Lid::default()
        }
    );
    // What a lid saved without a snap has, whatever a new one starts with.
    assert!(!empty.snap && near(snap_size, 0.5));
}

/// A lid with a snap and otherwise the start values.
fn snapping() -> Lid {
    Lid {
        snap: true,
        ..Lid::default()
    }
}

/// The volume of the ridges on the lip, or of their grooves for a `gap`, of a snap of 0.5 mm in
/// an opening whose sides along the lip get ridges of `lengths`.
fn snap_volume(lengths: &[f64], gap: f64) -> f64 {
    let crest = 2.0f64.mul_add(gap * (PI / 8.0).tan(), 0.4);
    let long: f64 = lengths.iter().map(|length| length + 2.0 * gap).sum();
    (crest + 0.5) * 0.5 * long
}

/// The ridges on the four sides of the 80 by 50 box.
const RIDGES: [f64; 4] = [30.0, 22.8, 30.0, 22.8];

/// The faces of one kind of a snap.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Snap {
    Ridge(SnapPart),
    Groove(SnapPart),
}

fn snap_faces(built: &BuiltModel) -> Vec<(Snap, SnapFace, Face)> {
    let told = |face: Face| {
        let name = built.names.name_of(&Shape::from_face(&face))?;
        match name.untwined().tag {
            NameTag::Lid {
                part: LidPart::Ridge(at),
            } => Some((Snap::Ridge(at.part), at, face)),
            NameTag::Lid {
                part: LidPart::Groove(at),
            } => Some((Snap::Groove(at.part), at, face)),
            _ => None,
        }
    };
    built.shape.faces().filter_map(told).collect()
}

fn faces_named(built: &BuiltModel, part: Snap) -> Vec<Face> {
    let faces = snap_faces(built).into_iter();
    faces
        .filter(|(kind, _, _)| *kind == part)
        .map(|(_, _, face)| face)
        .collect()
}

/// The body under the lid.
fn box_of(built: &BuiltModel) -> Shape {
    let lid = lid_of(built);
    let mut others = built.shape.solids().into_iter();
    let boxed = others.find(|solid| !solid.is_same(&lid)).expect("a box");
    assert!(boxed.is_valid() && boxed.is_closed_solid());
    boxed
}

/// Asserts that lid and box share nothing, that the snap keeps `gap` from its groove, and that
/// the lid takes hold of the box when it is lifted `up`.
fn assert_holds(built: &BuiltModel, gap: f64, up: [f64; 3]) {
    let (lid, boxed) = (lid_of(built), box_of(built));
    let shared = boxed.common(&lid).unwrap().volume();
    assert!(shared.abs() < 1e-6, "{shared}");
    for part in [
        Snap::Ridge(SnapPart::Top),
        Snap::Ridge(SnapPart::Crest),
        Snap::Ridge(SnapPart::Bottom),
    ] {
        let faces = faces_named(built, part);
        assert!(!faces.is_empty());
        for face in faces {
            let distance = boxed.distance(&Shape::from_face(&face)).unwrap().value;
            assert!(distance > gap - 1e-3, "{part:?}: {distance}");
        }
    }
    let lifted = lid
        .transform_op(&Transformation::translation(&Vector::new(
            up[0], up[1], up[2],
        )))
        .shape()
        .unwrap();
    let held = boxed.common(&lifted).unwrap().volume();
    let count = faces_named(built, Snap::Ridge(SnapPart::Crest)).len();
    #[allow(clippy::cast_precision_loss)]
    let least = count as f64;
    assert!(held > least, "{held} for {count} ridges");
}

const UP: [f64; 3] = [0.0, 0.0, 1.0];

#[test]
fn a_snap_puts_a_ridge_on_every_side_and_its_groove_into_the_box() {
    let plain = lidded(&hollow(), Lid::default(), on_top);
    let built = lidded(&hollow(), snapping(), on_top);
    assert_volume(&lid_of(&built), BOX_LID + snap_volume(&RIDGES, 0.0));
    let cut = hollow().volume() - snap_volume(&RIDGES, 0.2);
    assert_volume(&box_of(&built), cut);
    assert_holds(&built, 0.2, UP);
    assert_fits(&built, &box_of(&built), 0.2);
    assert!(built.notes.is_empty() && built.warnings.is_empty());
    // Both bodies are the ones they were without the snap.
    let ids =
        |built: &BuiltModel| -> Vec<_> { built.bodies.iter().map(|b| b.id.clone()).collect() };
    assert_eq!(ids(&built), ids(&plain));
}

#[test]
fn the_faces_of_a_snap_are_told_apart_and_the_others_keep_their_names() {
    let plain = lidded(&hollow(), Lid::default(), on_top);
    let built = lidded(&hollow(), snapping(), on_top);
    let faces = [
        (Snap::Ridge(SnapPart::Top), Snap::Groove(SnapPart::Top), 4),
        (
            Snap::Ridge(SnapPart::Crest),
            Snap::Groove(SnapPart::Crest),
            4,
        ),
        (
            Snap::Ridge(SnapPart::Bottom),
            Snap::Groove(SnapPart::Bottom),
            4,
        ),
        (
            Snap::Ridge(SnapPart::Start),
            Snap::Groove(SnapPart::Start),
            4,
        ),
        (Snap::Ridge(SnapPart::End), Snap::Groove(SnapPart::End), 4),
    ];
    for (ridge, groove, count) in faces {
        assert_eq!(faces_named(&built, ridge).len(), count, "{ridge:?}");
        assert_eq!(faces_named(&built, groove).len(), count, "{groove:?}");
        let boxed = box_of(&built);
        for face in faces_named(&built, groove) {
            let face = Shape::from_face(&face);
            assert!(boxed.faces().any(|f| Shape::from_face(&f).is_same(&face)));
        }
    }
    assert_told_apart(&built);
    let named = |shape: &Shape| {
        shape
            .faces()
            .map(|f| Shape::from_face(&f))
            .collect::<Vec<_>>()
    };
    for face in named(&plain.shape) {
        let name = plain.names.name_of(&face).expect("it is named");
        assert_eq!(built.names.resolve(name).len(), 1, "{name:?}");
    }
    // Whatever the sizes, a pick on a snap stays on its side.
    let other = Lid {
        lip_height: 7.0,
        gap: 0.4,
        snap_size: 0.8,
        ..snapping()
    };
    let large = lidded(&hollow(), other, on_top);
    let center = |face: &Shape| middle(&face.as_face().unwrap().centroid().unwrap());
    for part in [
        Snap::Ridge(SnapPart::Top),
        Snap::Ridge(SnapPart::End),
        Snap::Groove(SnapPart::End),
    ] {
        for face in faces_named(&built, part) {
            let face = Shape::from_face(&face);
            let [found] = large.names.resolve(built.names.name_of(&face).unwrap()) else {
                panic!("one face");
            };
            let (a, b) = (center(&found.shape), center(&face));
            assert!((a[0] - b[0]).abs() < 1.5 && (a[1] - b[1]).abs() < 1.5);
        }
    }
}

#[test]
fn a_round_can_gets_four_ridges() {
    let can = rod(0.0, 0.0, 0.0, 25.0, 30.0)
        .subtract(&rod(0.0, 0.0, 2.0, 23.0, 31.0))
        .unwrap();
    for gap in [0.0, 0.1, 0.4] {
        let built = lidded(&can, Lid { gap, ..snapping() }, on_top);
        assert_eq!(faces_named(&built, Snap::Ridge(SnapPart::Crest)).len(), 4);
        assert_eq!(notes(&built), [""; 0]);
        assert_told_apart(&built);
        if gap < 0.3 {
            assert_holds(&built, gap, UP);
        }
    }
}

#[test]
fn a_snap_works_whichever_way_the_rim_faces() {
    let axis = Point::new(3.0, 4.0, 5.0).axis_with(&Direction::new(1.0, 2.0, 0.5).unwrap());
    let turn = Transformation::rotation(&axis, 2.0);
    let turned = hollow().transform_op(&turn).shape().unwrap();
    let ring = 80.0 * 50.0 - 76.0 * 46.0;
    let built = lidded(&turned, snapping(), |built| {
        let face = built.shape.faces().find(|f| near(f.area().unwrap(), ring));
        let face = Shape::from_face(&face.unwrap());
        built.names.reference(&face, &built.shape).unwrap()
    });
    assert_volume(&lid_of(&built), BOX_LID + snap_volume(&RIDGES, 0.0));
    let shared = box_of(&built).common(&lid_of(&built)).unwrap().volume();
    assert!(shared.abs() < 1e-6, "{shared}");
}

#[test]
fn a_leaning_wall_and_a_rounded_edge_of_the_rim_take_a_snap() {
    for degrees in [0.5, 1.0, 3.0] {
        let boxed = leaning(degrees);
        let built = lidded(&boxed, snapping(), on_top);
        assert_holds(&built, 0.2 * degrees.to_radians().cos(), UP);
        assert_eq!(faces_named(&built, Snap::Groove(SnapPart::Crest)).len(), 4);
        assert_told_apart(&built);
    }
    let boxed = hollow();
    let mut fillet = boxed.fillet().unwrap();
    for edge in boxed.edges() {
        let [x, y, z] = middle(&edge.centroid().unwrap());
        let outer = near(x, 0.0) || near(x, 80.0) || near(y, 0.0) || near(y, 50.0);
        if near(z, 30.0) && !outer {
            fillet.add(0.8, &edge).unwrap();
        }
    }
    let built = lidded(&fillet.build().unwrap(), snapping(), on_top);
    assert_holds(&built, 0.2, UP);
}

#[test]
fn a_spline_wall_takes_a_snap() {
    let outline = spline_outline();
    let inner = outline.offset_outline_op(-2.0).shape().unwrap();
    let inner = inner.faces().next().unwrap();
    let along = |d: f64| Vector::new(d, 0.0, 0.0);
    let hollow = outline
        .extrude(&along(20.0))
        .unwrap()
        .subtract(&inner.extrude(&along(18.0)).unwrap())
        .unwrap();
    let built = lidded(&hollow, snapping(), open_rim);
    assert!(faces_named(&built, Snap::Ridge(SnapPart::Crest)).len() > 1);
    // The slopes follow a wall that bends, which costs a hundredth of the gap.
    assert_holds(&built, 0.198, [-1.0, 0.0, 0.0]);
    assert_told_apart(&built);
}

#[test]
fn a_snap_that_does_not_fit_says_why_and_leaves_the_box() {
    let walls = |wall: f64| {
        block([0.0; 3], [80.0, 50.0, 30.0])
            .subtract(&block([wall, wall, 2.0], [80.0 - wall, 50.0 - wall, 40.0]))
            .unwrap()
    };
    assert_refused(&walls(0.8), snapping(), on_top, LidError::SnapThinWall);
    lid_of(&lidded(&walls(1.0), snapping(), on_top));
    let size = |snap_size| Lid {
        snap_size,
        ..snapping()
    };
    assert_refused(&hollow(), size(0.2), on_top, LidError::SnapTooSmall);
    assert_refused(&hollow(), size(1.4), on_top, LidError::SnapTooTall);
    let deep = Lid {
        lip_height: 8.0,
        ..size(1.6)
    };
    // The wall of 2 mm keeps exactly 0.4 mm.
    lid_of(&lidded(&hollow(), deep.clone(), on_top));
    let deeper = Lid {
        snap_size: 1.7,
        ..deep
    };
    assert_refused(&hollow(), deeper, on_top, LidError::SnapThinWall);
    let low = Lid {
        lip_height: 2.0,
        ..snapping()
    };
    assert_refused(&hollow(), low, on_top, LidError::SnapTooTall);
    let small = block([0.0; 3], [14.0, 14.0, 30.0])
        .subtract(&block([2.0, 2.0, 2.0], [12.0, 12.0, 40.0]))
        .unwrap();
    assert_refused(&small, snapping(), on_top, LidError::SnapNoSide);
}

#[test]
fn a_side_without_room_goes_without_a_ridge_and_is_told() {
    // One wall of 0.8 mm.
    let thin = block([0.0; 3], [80.0, 50.0, 30.0])
        .subtract(&block([0.8, 2.0, 2.0], [78.0, 48.0, 40.0]))
        .unwrap();
    // A hole for a cable in the middle of a wall, where the ridge would be.
    let holed = hollow()
        .subtract(&block([-1.0, 24.0, 27.0], [5.0, 28.0, 29.0]))
        .unwrap();
    for boxed in [thin, holed] {
        let built = lidded(&boxed, snapping(), on_top);
        assert_eq!(faces_named(&built, Snap::Ridge(SnapPart::Crest)).len(), 3);
        assert_eq!(notes(&built), ["One side has no room for the snap."]);
        assert_holds(&built, 0.2, UP);
    }
    // A wall between two openings has room for one groove, or from 1.4 mm on for both, wherever
    // it stands.
    let walls = [
        (40.0, 1.3, 7),
        (40.0, 1.4, 8),
        (37.7, 1.4, 8),
        (33.1, 1.4, 8),
    ];
    for (x, wall, count) in walls {
        let boxed = joined(&hollow(), &block([x, 1.0, 1.0], [x + wall, 49.0, 30.0]));
        let built = lidded(&boxed, snapping(), on_top);
        assert_eq!(
            faces_named(&built, Snap::Groove(SnapPart::Crest)).len(),
            count
        );
        assert_eq!(notes(&built).len(), 8 - count);
        assert_holds(&built, 0.2, UP);
    }
}

#[test]
fn ridges_keep_clear_of_posts_and_small_holes_in_the_wall() {
    // A post up to the rim and one that ends within the lip's height split the front in two.
    for top in [30.0, 28.0] {
        let boxed = joined(&hollow(), &rod(40.0, 3.0, 1.0, 4.0, top));
        let built = lidded(&boxed, snapping(), on_top);
        assert_eq!(faces_named(&built, Snap::Ridge(SnapPart::Crest)).len(), 5);
        assert_holds(&built, 0.2, UP);
        assert_told_apart(&built);
    }
    // Holes of 0.6 mm between the points a wall is probed at.
    let mut boxed = hollow();
    for x in [30.0, 43.3, 47.1] {
        let hole = block([x, -1.0, 27.8], [x + 0.6, 3.0, 28.1]);
        boxed = boxed.subtract(&hole).unwrap();
    }
    assert_one_left_out(&boxed, snapping());
}

/// Asserts that one side of `boxed` gets no snap of `lid` and the others a sound one.
fn assert_one_left_out(boxed: &Shape, lid: Lid) {
    let gap = lid.gap;
    let built = lidded(boxed, lid, on_top);
    assert_eq!(notes(&built), ["One side has no room for the snap."]);
    assert_eq!(faces_named(&built, Snap::Ridge(SnapPart::Crest)).len(), 3);
    assert_eq!(faces_named(&built, Snap::Groove(SnapPart::Crest)).len(), 3);
    assert_holds(&built, gap, UP);
    assert_told_apart(&built);
}

#[test]
fn a_groove_keeps_clear_of_what_is_cut_into_the_wall_from_outside() {
    let deep = Lid {
        snap_size: 0.8,
        ..snapping()
    };
    // A round groove to grip the box, between two points a wall is probed at and at one.
    for x in [41.9, 40.0] {
        let grip = hollow().subtract(&rod(x, 0.0, -1.0, 1.3, 31.0)).unwrap();
        assert_one_left_out(&grip, deep.clone());
    }
    // A round dent that no edge of the box is near to.
    let p = |x: f64, z: f64| Point::new(41.9 + x, 0.0, 28.0 + z);
    let arc = Edge::arc_of_circle(&p(0.0, -1.3), &p(1.3, 0.0), &p(0.0, 1.3)).unwrap();
    let axis = Edge::line(&p(0.0, 1.3), &p(0.0, -1.3)).unwrap();
    let half = Wire::new(&[&arc, &axis]).unwrap().face().unwrap();
    let around = p(0.0, 0.0).axis_with(&Direction::z());
    let dent = half.revolve_op(&around, 2.0 * PI).shape().unwrap();
    assert_one_left_out(&hollow().subtract(&dent).unwrap(), deep);
    // A pocket that leaves 0.3 mm behind the groove, and one that leaves 0.4 mm.
    let pocket = |depth: f64| {
        let pocket = block([41.6, -1.0, 26.0], [42.2, depth, 29.0]);
        hollow().subtract(&pocket).unwrap()
    };
    assert_one_left_out(&pocket(1.2), snapping());
    let built = lidded(&pocket(1.1), snapping(), on_top);
    assert!(notes(&built).is_empty(), "{:?}", notes(&built));
    assert_holds(&built, 0.2, UP);
}

#[test]
fn a_side_of_exactly_the_least_length_gets_a_ridge_wherever_it_is() {
    let lid = |gap| Lid { gap, ..snapping() };
    for (x, wide, gap) in [
        (0.0, 12.0, 0.0),
        (0.1, 12.0, 0.0),
        (7.3, 12.4, 0.2),
        (33.3, 12.4, 0.2),
    ] {
        let outside = block([x, 0.0, 0.0], [x + wide + 4.0, 50.0, 30.0]);
        let inside = block([x + 2.0, 2.0, 2.0], [x + 2.0 + wide, 48.0, 40.0]);
        let built = lidded(&outside.subtract(&inside).unwrap(), lid(gap), on_top);
        let ridges = faces_named(&built, Snap::Ridge(SnapPart::Crest));
        assert_eq!(ridges.len(), 4, "at {x}");
    }
}

#[test]
fn a_narrow_opening_takes_a_snap_on_both_long_sides() {
    // Each groove goes away from the other one, into walls with room for it.
    let slot = block([0.0; 3], [12.3, 50.0, 30.0])
        .subtract(&block([4.0, 4.0, 2.0], [8.3, 46.0, 40.0]))
        .unwrap();
    let lid = Lid {
        gap: 0.4,
        snap_size: 1.2,
        lip_height: 6.0,
        lip_thickness: 1.0,
        ..snapping()
    };
    let built = lidded(&slot, lid, on_top);
    assert_eq!(faces_named(&built, Snap::Ridge(SnapPart::Crest)).len(), 2);
}

/// Steps before the lid of [`modeled`].
const SKETCH: u128 = 10;
const BODY: u128 = 11;
const SHELL: u128 = 12;
const CUT_SKETCH: u128 = 13;
const CUT: u128 = 14;
/// A step on the snap, after the lid.
const CHAMFER: u128 = 20;

fn extrude(sketch_id: u128, depth: f64, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(sketch_id),
        extent: ExtrudeExtent::Blind { depth },
        picked_mode: Some(mode),
        ..Extrude::default()
    })
}

/// The start of a part modeled in the app: `outline` 30 mm high, hollowed to walls of `wall`, and
/// a square hole with its corner at `cut` through the wall, which ends 1 mm under the rim.
fn modeled(outline: Sketch, wall: f64, cut: Option<(f64, f64)>) -> PersistentData {
    let mut pd = PersistentData::default();
    add(&mut pd, SKETCH, ModelingOperation::Sketch(outline));
    add(&mut pd, BODY, extrude(SKETCH, 30.0, ExtrudeMode::Add));
    let shell = Shell {
        thickness: -wall,
        faces: vec![on_top(&pd.build())],
    };
    add(&mut pd, SHELL, ModelingOperation::Shell(shell));
    if let Some((x, y)) = cut {
        let sketch = rect_sketch(
            SketchPlane::World(Plane::XY),
            CUT_SKETCH * 100,
            (x, y),
            (x + 6.0, y + 6.0),
        );
        add(&mut pd, CUT_SKETCH, ModelingOperation::Sketch(sketch));
        add(
            &mut pd,
            CUT,
            extrude(CUT_SKETCH, 29.0, ExtrudeMode::Subtract),
        );
    }
    pd
}

/// A round can of radius `radius` on the XY plane.
fn round(radius: f64) -> Sketch {
    let mut sketch = square_sketch(0.0, SKETCH * 100);
    let center = Uuid::from_u128(SKETCH * 100);
    sketch.points.retain(|(id, _)| *id == center);
    let circle = SketchEntity::Circle { center, radius };
    sketch.entities = vec![(Uuid::from_u128(SKETCH * 100 + 10), circle)];
    sketch
}

/// The places of the ridges of `built` with the middles of their crests.
fn crests(built: &BuiltModel) -> Vec<(TopoRef, [f64; 3])> {
    let faces = faces_named(built, Snap::Ridge(SnapPart::Crest)).into_iter();
    faces
        .map(|face| {
            let center = middle(&face.centroid().unwrap());
            let shape = Shape::from_face(&face);
            let reference = built.names.reference(&shape, &built.shape).unwrap();
            (reference, center)
        })
        .collect()
}

#[test]
fn a_pick_on_a_ridge_of_a_can_never_moves_to_another_ridge() {
    let built = |radius: f64, cut: Option<(f64, f64)>| {
        let mut pd = modeled(round(radius), 2.0, cut);
        let rim = Some(on_top(&pd.build()));
        let lid = Lid { rim, ..snapping() };
        add(&mut pd, LID, ModelingOperation::Lid(lid));
        let built = pd.build();
        lid_of(&built);
        built
    };
    let whole = built(25.0, None);
    let four = crests(&whole);
    assert_eq!(four.len(), 4);
    for (x, y) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
        // A hole behind one ridge, which goes away.
        let other = built(
            25.0,
            Some((17.0f64.mul_add(x, -3.0), 17.0f64.mul_add(y, -3.0))),
        );
        assert_eq!(notes(&other), ["One side has no room for the snap."]);
        for (pick, [cx, cy, _]) in &four {
            let found = other.names.resolve(&pick.name);
            if cx * x > 0.0 && cy * y > 0.0 {
                assert!(found.is_empty(), "the ridge at {x}, {y} is gone");
                continue;
            }
            let [found] = found else {
                panic!("one ridge");
            };
            let [nx, ny, _] = middle(&found.shape.as_face().unwrap().centroid().unwrap());
            assert!((cx - nx).hypot(cy - ny) < 1e-3);
        }
    }
    // Around 47 mm there are only three, none of them in the place of one of the four.
    let small = built(9.6, None);
    assert_eq!(crests(&small).len(), 3);
    for (pick, _) in &four {
        assert!(small.names.resolve(&pick.name).is_empty());
        let found_again = small.names.found_by_fingerprint(pick);
        assert!(found_again || small.names.resolve_all(pick).is_empty());
    }
}

#[test]
fn another_post_on_a_wall_moves_no_pick_to_another_ridge() {
    let sketched = |from, to, id| rect_sketch(SketchPlane::World(Plane::XY), id * 100, from, to);
    let with_posts = |posts: &[f64]| {
        let mut pd = modeled(sketched((0.0, 0.0), (80.0, 50.0), SKETCH), 2.0, None);
        for (i, x) in (0..).zip(posts) {
            let (sketch, post) = (CHAMFER + 2 * i, CHAMFER + 2 * i + 1);
            let square = sketched((*x, 1.0), (x + 6.0, 5.0), sketch);
            add(&mut pd, sketch, ModelingOperation::Sketch(square));
            add(&mut pd, post, extrude(sketch, 30.0, ExtrudeMode::Add));
        }
        let rim = Some(on_top(&pd.build()));
        let lid = Lid { rim, ..snapping() };
        add(&mut pd, LID, ModelingOperation::Lid(lid));
        let built = pd.build();
        lid_of(&built);
        built
    };
    // The ridges along the wall with the posts, from the left.
    let front = |built: &BuiltModel| -> Vec<(TopoRef, [f64; 3])> {
        let crests = crests(built).into_iter();
        let mut front: Vec<_> = crests.filter(|(_, [_, y, _])| *y < 5.0).collect();
        front.sort_by(|(_, a), (_, b)| a[0].total_cmp(&b[0]));
        front
    };
    let one = with_posts(&[55.0]);
    let two = with_posts(&[25.0, 55.0]);
    assert_eq!((front(&one).len(), front(&two).len()), (2, 3));
    for (pick, _) in front(&one) {
        assert!(two.names.resolve(&pick.name).is_empty());
    }
    let [(right, [x, y, _])] = &front(&one)[1..] else {
        panic!("a ridge on both sides of the post");
    };
    let found = two.names.resolve_single(right).unwrap().as_face().unwrap();
    let [nx, ny, _] = middle(&found.centroid().unwrap());
    assert!((x - nx).hypot(y - ny) < 1e-3, "{nx}, {ny} for {x}, {y}");
}

#[test]
fn a_step_on_a_ridge_stays_on_it_when_a_step_below_the_lid_changes() {
    let outline = |wide| {
        let plane = SketchPlane::World(Plane::XY);
        rect_sketch(plane, SKETCH * 100, (0.0, 0.0), (wide, 50.0))
    };
    let finish = |mut pd: PersistentData, picks: &[TopoRef]| {
        let rim = Some(on_top(&pd.build()));
        let lid = Lid { rim, ..snapping() };
        add(&mut pd, LID, ModelingOperation::Lid(lid));
        for (i, pick) in (0..).zip(picks) {
            let chamfer = Chamfer {
                distance: 0.05,
                target: ChamferTarget::Edges(vec![pick.clone()]),
                uneven: None,
            };
            add(&mut pd, CHAMFER + i, ModelingOperation::Chamfer(chamfer));
        }
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        built
    };
    // An edge along the crest of the ridge and one along that of the groove at x = 2.
    let plain = finish(modeled(outline(80.0), 2.0, None), &[]);
    let picks = [Snap::Ridge(SnapPart::Crest), Snap::Groove(SnapPart::Crest)].map(|part| {
        let left = |face: &Face| face.centroid().unwrap().x() < 3.0;
        let face = faces_named(&plain, part).into_iter().find(left).unwrap();
        let edges = Shape::from_face(&face).edges();
        let long = edges.max_by(|a, b| a.length().unwrap().total_cmp(&b.length().unwrap()));
        let edge = Shape::from_edge(&long.unwrap());
        plain.names.reference(&edge, &plain.shape).unwrap()
    });
    let places = |built: &BuiltModel| -> Vec<[f64; 3]> {
        let faces = built.shape.faces();
        let made = faces.filter(|face| {
            let name = built.names.name_of(&Shape::from_face(face));
            name.is_some_and(|name| name.untwined().tag == NameTag::ChamferFace)
        });
        made.map(|face| middle(&face.centroid().unwrap())).collect()
    };
    for (wide, wall) in [(80.0, 2.0), (95.0, 2.0), (80.0, 3.0), (60.0, 1.5)] {
        let built = finish(modeled(outline(wide), wall, None), &picks);
        let places = places(&built);
        assert_eq!(places.len(), 2);
        let [snap] = &built.snapped()[..] else {
            panic!("one lid snaps into one box");
        };
        assert_eq!(
            snap.faces.each_ref().map(Vec::len),
            [21, 21],
            "with the chamfers"
        );
        for [x, y, _] in places {
            assert!((x - wall).abs() < 1.0 && near(y, 25.0), "{x}, {y}");
        }
    }
}

#[test]
fn a_model_tells_which_faces_of_two_bodies_snap_together() {
    let built = lidded(&hollow(), snapping(), on_top);
    let [boxed, lid] = &built.bodies[..] else {
        panic!("a box and its lid");
    };
    let snapped = built.snapped();
    let [snap] = &snapped[..] else {
        panic!("one lid snaps into one box");
    };
    let [ridges, grooves] = &snap.bodies;
    assert!(ridges.is_same(&lid.shape) && grooves.is_same(&boxed.shape));
    let parts = [
        SnapPart::Top,
        SnapPart::Crest,
        SnapPart::Bottom,
        SnapPart::Start,
        SnapPart::End,
    ];
    for (at, of) in [Snap::Ridge, Snap::Groove].into_iter().enumerate() {
        let shown: Vec<Shape> = (snap.bodies[at].faces())
            .map(|face| Shape::from_face(&face))
            .collect();
        let named = parts.iter().flat_map(|part| faces_named(&built, of(*part)));
        let named: Vec<Shape> = named.map(|face| Shape::from_face(&face)).collect();
        assert_eq!((named.len(), snap.faces[at].len()), (20, 20));
        for face in &snap.faces[at] {
            assert!(named.iter().any(|named| named.is_same(&shown[*face])));
        }
    }
    let plain = lidded(&hollow(), Lid::default(), on_top);
    assert_eq!(plain.bodies.len(), 2);
    assert!(plain.snapped().is_empty());
}

#[test]
fn both_halves_of_a_cut_lid_snap_into_the_halves_of_the_box() {
    let (files, mut pd) = with_lid(&hollow(), snapping(), on_top);
    let slab = rect_sketch(
        SketchPlane::World(Plane::XY),
        900,
        (39.0, -10.0),
        (41.0, 60.0),
    );
    add(&mut pd, 90, ModelingOperation::Sketch(slab));
    add(&mut pd, 91, extrude(90, 100.0, ExtrudeMode::Subtract));
    let built = pd.build_with(&files);
    assert_eq!(built.bodies.len(), 4, "{:?}", built.errors);
    let snapped = built.snapped();
    assert_eq!(
        snapped.len(),
        4,
        "each half of the lid with each of the box"
    );
    let locking = snapped[0].faces.each_ref().map(Vec::len);
    assert!(locking.iter().all(|count| *count > 0));
    for snap in &snapped {
        assert_eq!(
            snap.faces.each_ref().map(Vec::len),
            locking,
            "the halves mirror each other"
        );
    }
}

#[test]
fn a_drafted_snap_shows_what_it_cuts_once_the_handle_is_let_go() {
    let volume = |shapes: &[Shape]| shapes.iter().map(Shape::volume).sum::<f64>();
    let built = drafted(snapping(), false);
    let preview = built.preview.as_ref().expect("the draft is previewed");
    let ridges = snap_volume(&RIDGES, 0.0);
    assert!((volume(&preview.added) - BOX_LID - ridges).abs() < 1e-3);
    assert!((volume(&preview.removed) - snap_volume(&RIDGES, 0.2)).abs() < 1e-3);
    assert_eq!(built.bodies.len(), 2);
    assert_volume(&built.shape, hollow().volume() - snap_volume(&RIDGES, 0.2));

    let built = drafted(snapping(), true);
    let preview = built.preview.as_ref().expect("the draft is previewed");
    assert!((volume(&preview.added) - BOX_LID).abs() < 1e-3);
    assert!(preview.removed.is_empty());
    assert_volume(&built.shape, hollow().volume());
}

/// A box of 60 by 40 by 20 with walls of 2 as the app makes it, and its lid with the start values.
fn boxed_lid() -> PersistentData {
    let mut pd = modeled(
        rect_sketch(
            SketchPlane::World(Plane::XY),
            SKETCH * 100,
            (0.0, 0.0),
            (60.0, 40.0),
        ),
        2.0,
        None,
    );
    let rim = Some(on_top(&pd.build()));
    let lid = Lid {
        rim,
        ..Lid::default()
    };
    add(&mut pd, LID, ModelingOperation::Lid(lid));
    pd
}

/// The edge of `built` with its middle at `at`.
fn edge_at(built: &BuiltModel, at: [f64; 3]) -> TopoRef {
    let edge = built.shape.edges().find(|edge| {
        let c = middle(&edge.centroid().unwrap());
        (0..3).all(|i| near(c[i], at[i]))
    });
    let edge = Shape::from_edge(&edge.expect("an edge there"));
    built.names.reference(&edge, &built.shape).unwrap()
}

#[test]
fn the_edges_of_a_lid_round_and_chamfer() {
    let pd = boxed_lid();
    let plain = pd.build();
    let volume = plain.shape.volume();
    let fillet = |target| {
        ModelingOperation::Fillet(Fillet {
            target,
            radius: 1.0,
            ..Fillet::default()
        })
    };
    let chamfer = |edge| {
        ModelingOperation::Chamfer(Chamfer {
            distance: 1.0,
            target: ChamferTarget::Edges(vec![edge]),
            uneven: None,
        })
    };
    let corner = 1.0 - PI / 4.0;
    // The front edge of the top and a corner of the plate.
    let front = || edge_at(&plain, [30.0, 0.0, 32.0]);
    let upright = || edge_at(&plain, [0.0, 0.0, 31.0]);
    let top = rim_at(&plain, 32.0);
    let cases = [
        (fillet(FilletTarget::Edges(vec![front()])), 60.0 * corner),
        (fillet(FilletTarget::Edges(vec![upright()])), 2.0 * corner),
        (chamfer(front()), 60.0 / 2.0),
        (chamfer(upright()), 2.0 / 2.0),
    ];
    for (step, less) in cases {
        let mut pd = pd.clone();
        add(&mut pd, CHAMFER, step);
        let built = pd.build();
        assert!(built.errors.is_empty(), "{:?}", built.errors);
        assert!(built.warnings.is_empty(), "{:?}", built.warnings);
        assert!(built.shape.is_valid());
        assert_volume(&built.shape, volume - less);
    }
    let mut pd = pd.clone();
    add(&mut pd, CHAMFER, fillet(FilletTarget::Face(Box::new(top))));
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.shape.is_valid() && built.shape.volume() < volume - 190.0 * corner);
}
