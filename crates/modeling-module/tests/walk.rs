use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::fillet::{Fillet, FilletTarget};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData};
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, FragmentStart, NameTag, RegionKey, SubshapeKind, TopoName,
};
use modeling_module::topo::name::{Fingerprint, GeometryKey, RefSelector, TopoRef};
use module::DataSection;
use uuid::Uuid;

fn add(pd: &mut PersistentData, id: Uuid, op: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id,
        before: None,
        name: "x".into(),
        operation: op,
        part_number: None,
        joins_touching: true,
        folder: None,
    }));
}

/// Unit square: 4 shared points, 4 lines. Line ids start at `line_base` so
/// tests can predict `CurveFragmentKey`s.
fn square_sketch(x0: f64, y0: f64, side: f64, point_base: u128, line_base: u128) -> Sketch {
    let point_ids: Vec<Uuid> = (0..4).map(|i| Uuid::from_u128(point_base + i)).collect();
    let corners = [
        (x0, y0),
        (x0 + side, y0),
        (x0 + side, y0 + side),
        (x0, y0 + side),
    ];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: corners
            .iter()
            .zip(&point_ids)
            .map(|((x, y), id)| {
                (
                    *id,
                    SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4)
            .map(|i| {
                (
                    Uuid::from_u128(line_base + u128::try_from(i).unwrap()),
                    SketchEntity::Line {
                        start: point_ids[i],
                        end: point_ids[(i + 1) % 4],
                    },
                )
            })
            .collect(),
        constraints: vec![],
        construction: vec![],
        dimension_labels: vec![],
        automatic: vec![],
        driven: vec![],
        patterns: vec![],
        polygons: vec![],
        fillets: vec![],
        settles: false,
        real_size: false,
        from_circles: vec![],
    }
}

fn square_sketch_xy() -> Sketch {
    square_sketch(0.0, 0.0, 1.0, 900, 1)
}

fn bbox(pd: &PersistentData) -> (f64, f64, f64, f64, f64, f64) {
    let verts = pd.shape().mesh().unwrap().vertices();
    if verts.is_empty() {
        return (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    }
    let (mut minx, mut maxx) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut miny, mut maxy) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut minz, mut maxz) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in &verts {
        minx = minx.min(v.x());
        maxx = maxx.max(v.x());
        miny = miny.min(v.y());
        maxy = maxy.max(v.y());
        minz = minz.min(v.z());
        maxz = maxz.max(v.z());
    }
    (minx, maxx, miny, maxy, minz, maxz)
}

#[test]
fn empty_steps_produces_empty_mesh() {
    let pd = PersistentData::default();
    assert!(pd.shape().mesh().unwrap().vertices().is_empty());
}

#[test]
fn sketch_alone_produces_empty_mesh() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Sketch(square_sketch_xy()),
    );
    assert!(pd.shape().mesh().unwrap().vertices().is_empty());
}

#[test]
fn add_extrude_on_empty_seeds_body() {
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::new_v4();
    add(
        &mut pd,
        sketch_id,
        ModelingOperation::Sketch(square_sketch_xy()),
    );
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let (minx, maxx, miny, maxy, minz, maxz) = bbox(&pd);
    assert!(
        (maxx - minx - 1.0).abs() < 1e-6,
        "x extent != 1: {}",
        maxx - minx
    );
    assert!(
        (maxy - miny - 1.0).abs() < 1e-6,
        "y extent != 1: {}",
        maxy - miny
    );
    assert!(
        (maxz - minz - 2.0).abs() < 1e-6,
        "z extent != 2: {}",
        maxz - minz
    );
}

#[test]
fn subtract_on_empty_is_noop() {
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::new_v4();
    add(
        &mut pd,
        sketch_id,
        ModelingOperation::Sketch(square_sketch_xy()),
    );
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    assert!(pd.shape().mesh().unwrap().vertices().is_empty());
}

#[test]
fn extrude_with_unknown_sketch_id_is_skipped() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::new_v4(),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    assert!(pd.shape().mesh().unwrap().vertices().is_empty());
}

#[test]
fn extrude_referencing_non_sketch_step_is_skipped() {
    let mut pd = PersistentData::default();
    let fillet_id = Uuid::new_v4();
    add(
        &mut pd,
        fillet_id,
        ModelingOperation::Fillet(Fillet::default()),
    );
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id: fillet_id,
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    assert!(pd.shape().mesh().unwrap().vertices().is_empty());
}

#[test]
fn fillet_whole_body_shrinks_bounding_box_or_equal() {
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::new_v4();
    add(
        &mut pd,
        sketch_id,
        ModelingOperation::Sketch(square_sketch_xy()),
    );
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let (minx0, maxx0, _, _, _, _) = bbox(&pd);
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Fillet(Fillet::new(0.1, FilletTarget::WholeBody)),
    );
    let (minx1, maxx1, _, _, _, _) = bbox(&pd);
    assert!(
        maxx1 - minx1 <= maxx0 - minx0 + 1e-9,
        "filleted x-extent should be <= unfilleted"
    );
}

#[test]
fn fillet_with_dead_reference_is_noop() {
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::new_v4();
    add(
        &mut pd,
        sketch_id,
        ModelingOperation::Sketch(square_sketch_xy()),
    );
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let before = bbox(&pd);
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Fillet(Fillet::new(
            0.1,
            FilletTarget::Edges(vec![TopoRef {
                name: TopoName {
                    step: Uuid::from_u128(777),
                    kind: SubshapeKind::Edge,
                    tag: NameTag::EdgeBetween { index: 0 },
                    parents: vec![],
                },
                selector: RefSelector::Single,
                fingerprint: Fingerprint {
                    centroid: [50.0, 50.0, 50.0],
                    size: 1.0,
                    geometry: GeometryKey::Unknown,
                },
                adjacency: vec![],
            }]),
        )),
    );
    let after = bbox(&pd);
    assert_eq!(before, after, "out-of-range fillet must not change body");
}

#[test]
fn yz_sketch_extrudes_along_x() {
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::new_v4();
    let mut s = square_sketch_xy();
    s.plane = SketchPlane::World(Plane::YZ);
    add(&mut pd, sketch_id, ModelingOperation::Sketch(s));
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let (minx, maxx, miny, maxy, minz, maxz) = bbox(&pd);
    assert!(
        (maxx - minx - 2.0).abs() < 1e-6,
        "x should extend along extrude direction (depth=2): got {}",
        maxx - minx
    );
    assert!(
        (maxy - miny - 1.0).abs() < 1e-6,
        "y extent should be unit: got {}",
        maxy - miny
    );
    assert!(
        (maxz - minz - 1.0).abs() < 1e-6,
        "z extent should be unit: got {}",
        maxz - minz
    );
}

#[test]
fn disconnected_sketch_walks_without_aborting() {
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::new_v4();
    let coords = [(0.0, 0.0), (1.0, 0.0), (5.0, 5.0), (6.0, 5.0)];
    let point_ids: Vec<Uuid> = (30..34).map(Uuid::from_u128).collect();
    let points = coords
        .iter()
        .zip(&point_ids)
        .map(|((x, y), id)| {
            (
                *id,
                SketchPoint {
                    pos: Point2D::new(*x, *y),
                    fixed: false,
                },
            )
        })
        .collect();
    let entities = vec![
        (
            Uuid::from_u128(40),
            SketchEntity::Line {
                start: point_ids[0],
                end: point_ids[1],
            },
        ),
        (
            Uuid::from_u128(41),
            SketchEntity::Line {
                start: point_ids[2],
                end: point_ids[3],
            },
        ),
    ];
    add(
        &mut pd,
        sketch_id,
        ModelingOperation::Sketch(Sketch {
            plane: SketchPlane::World(Plane::XY),
            points,
            entities,
            constraints: vec![],
            construction: vec![],
            dimension_labels: vec![],
            automatic: vec![],
            driven: vec![],
            patterns: vec![],
            polygons: vec![],
            fillets: vec![],
            settles: false,
            real_size: false,
            from_circles: vec![],
        }),
    );
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    // The unbuildable sketch is skipped, so the walk yields an empty shape.
    assert!(pd.shape().mesh().unwrap().vertices().is_empty());
}

fn cap_name(step: Uuid, sketch_id: Uuid, prims: &[Uuid], side: CapSide) -> TopoName {
    let mut boundary: Vec<CurveFragmentKey> = prims
        .iter()
        .map(|id| CurveFragmentKey {
            entity: *id,
            start: FragmentStart::Own,
        })
        .collect();
    boundary.sort_unstable();
    TopoName {
        step,
        kind: SubshapeKind::Face,
        tag: NameTag::ExtrudeCap {
            region: RegionKey {
                sketch: sketch_id,
                boundary,
                ordinal: 0,
            },
            side,
        },
        parents: vec![],
    }
}

fn square_sketch_with_ids() -> (Sketch, Vec<Uuid>) {
    let ids: Vec<Uuid> = (1..=4).map(Uuid::from_u128).collect();
    (square_sketch(0.0, 0.0, 1.0, 900, 1), ids)
}

#[test]
fn extrude_names_caps_and_sides() {
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::from_u128(100);
    let (sketch, prim_ids) = square_sketch_with_ids();
    add(&mut pd, sketch_id, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        Uuid::from_u128(200),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);

    let step = Uuid::from_u128(200);
    for (side, z) in [(CapSide::Start, 0.0), (CapSide::End, 1.0)] {
        let live = built
            .names
            .resolve(&cap_name(step, sketch_id, &prim_ids, side));
        assert_eq!(live.len(), 1, "cap {side:?} should resolve to one face");
        assert!((live[0].fingerprint.centroid[2] - z).abs() < 1e-9);
    }
    for id in &prim_ids {
        let name = TopoName {
            step,
            kind: SubshapeKind::Face,
            tag: NameTag::ExtrudeSide {
                boundary: CurveFragmentKey {
                    entity: *id,
                    start: FragmentStart::Own,
                },
            },
            parents: vec![],
        };
        assert_eq!(
            built.names.resolve(&name).len(),
            1,
            "side face of line {id} should resolve"
        );
    }
}

#[test]
fn subtract_keeps_first_end_cap_resolvable() {
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::from_u128(100);
    let (sketch, prim_ids) = square_sketch_with_ids();
    add(&mut pd, sketch_id, ModelingOperation::Sketch(sketch));
    let extrude_id = Uuid::from_u128(200);
    add(
        &mut pd,
        extrude_id,
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    // A small square hole cut through the middle.
    let hole_sketch_id = Uuid::from_u128(300);
    add(
        &mut pd,
        hole_sketch_id,
        ModelingOperation::Sketch(square_sketch(0.25, 0.25, 0.5, 950, 31)),
    );
    add(
        &mut pd,
        Uuid::from_u128(400),
        ModelingOperation::Extrude(Extrude {
            sketch_id: hole_sketch_id,
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Subtract),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);

    let live = built
        .names
        .resolve(&cap_name(extrude_id, sketch_id, &prim_ids, CapSide::End));
    assert!(
        !live.is_empty(),
        "the first extrude's end cap must stay resolvable through a subtract"
    );
    for sub in live {
        assert!((sub.fingerprint.centroid[2] - 1.0).abs() < 1e-9);
    }
}

#[test]
fn extrude_with_missing_sketch_reports_error() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        Uuid::from_u128(200),
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(12345),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert_eq!(built.errors.len(), 1);
    assert_eq!(built.errors[0].step, Uuid::from_u128(200));
}

#[test]
fn new_body_places_a_disjoint_solid() {
    let mut pd = PersistentData::default();
    let sketch_a = Uuid::from_u128(100);
    add(
        &mut pd,
        sketch_a,
        ModelingOperation::Sketch(square_sketch(0.0, 0.0, 1.0, 900, 1)),
    );
    add(
        &mut pd,
        Uuid::from_u128(200),
        ModelingOperation::Extrude(Extrude {
            sketch_id: sketch_a,
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    // A second square far away becomes its own body.
    let sketch_b = Uuid::from_u128(300);
    add(
        &mut pd,
        sketch_b,
        ModelingOperation::Sketch(square_sketch(5.0, 5.0, 1.0, 950, 11)),
    );
    add(
        &mut pd,
        Uuid::from_u128(400),
        ModelingOperation::Extrude(Extrude {
            sketch_id: sketch_b,
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            picked_mode: Some(ExtrudeMode::NewBody),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let mass = built.shape.volume();
    assert!(
        (mass - 3.0).abs() < 1e-6,
        "expected two disjoint bodies totaling 3.0, got {mass}"
    );
}

#[test]
fn rollback_bar_stops_the_walk_after_its_step() {
    use modeling_module::session_data::Rollback;

    let mut pd = PersistentData::default();
    let sketch_id = Uuid::new_v4();
    add(
        &mut pd,
        sketch_id,
        ModelingOperation::Sketch(square_sketch_xy()),
    );
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 2.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let rolled = pd.build_until(Rollback::After(sketch_id));
    assert!(
        rolled.shape.mesh().unwrap().vertices().is_empty(),
        "walk rolled back to the sketch must not build the extrude"
    );
    assert!(
        pd.build_until(Rollback::Start)
            .shape
            .mesh()
            .unwrap()
            .vertices()
            .is_empty(),
        "walk rolled back to the start must build nothing"
    );
    assert!(
        !pd.build_until(Rollback::End)
            .shape
            .mesh()
            .unwrap()
            .vertices()
            .is_empty(),
        "walk with the bar at the end builds the solid"
    );
}

#[test]
fn adjacent_region_extrude_produces_a_seamless_solid() {
    // A circle inscribed in a square splits it into a disk and the rest.
    // Extruding both must yield the plain box: 6 faces, no seam edges
    // left to break a later chamfer.
    let mut sketch = square_sketch_xy();
    let center = Uuid::from_u128(950);
    sketch.points.push((
        center,
        SketchPoint {
            pos: Point2D::new(0.5, 0.5),
            fixed: false,
        },
    ));
    sketch.entities.push((
        Uuid::from_u128(10),
        SketchEntity::Circle {
            center,
            radius: 0.25,
        },
    ));
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::new_v4();
    add(&mut pd, sketch_id, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "walk errors: {:?}", built.errors);
    assert!(
        (built.shape.volume() - 1.0).abs() < 1e-6,
        "expected the full 1x1x1 box, got mass {}",
        built.shape.volume()
    );
    let faces = built.shape.faces().count();
    assert_eq!(
        faces, 6,
        "expected a seamless box, got {faces} faces (split caps remain)"
    );
}

#[test]
fn touching_rectangles_extrude_produces_a_seamless_solid() {
    // Two unit squares sharing the edge x = 1, drawn as separate
    // rectangles. Extruding both must fuse into one 2x1 slab with no
    // seam wall where the coincident edges met.
    let mut sketch = square_sketch_xy();
    let second = square_sketch(1.0, 0.0, 1.0, 960, 21);
    sketch.points.extend(second.points);
    sketch.entities.extend(second.entities);
    let mut pd = PersistentData::default();
    let sketch_id = Uuid::new_v4();
    add(&mut pd, sketch_id, ModelingOperation::Sketch(sketch));
    add(
        &mut pd,
        Uuid::new_v4(),
        ModelingOperation::Extrude(Extrude {
            sketch_id,
            extent: ExtrudeExtent::Blind { depth: 0.5 },
            picked_mode: Some(ExtrudeMode::Add),
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    let built = pd.build();
    assert!(built.errors.is_empty(), "walk errors: {:?}", built.errors);
    assert!(
        (built.shape.volume() - 1.0).abs() < 1e-6,
        "expected the full 2x1x0.5 slab, got mass {}",
        built.shape.volume()
    );
    let faces = built.shape.faces().count();
    assert_eq!(
        faces, 6,
        "expected a seamless slab, got {faces} faces (a seam wall remains)"
    );
}
