#![cfg(debug_driver)]

#[path = "../../model-cache/tests/common/mod.rs"]
mod common;
#[path = "../src/assistants/design/mod.rs"]
pub mod design;
#[path = "assistant_inspection/dimensions.rs"]
mod dimensions;

use cadara_lib::harness::inspection;

use assembly_module::{
    assembly::{AssemblyTransaction, InlinePart, InstanceChange, InstanceTarget},
    AssemblyModule,
};
use common::{instance, Fixture};
use inspection::{Diagnostic, GeometryKey, Inspection, Item, Kind, LookupError, Source};
use model_cache::ModelCache;
use model_io::measure::Quantity;
use modeling_module::{
    expression::{Expression, Parameter, ParameterOverrides, Units},
    inputs::{Halt, NoProject, ProjectInputs, WalkedStep},
    number::{Input, Number},
    operation::{
        extrude::{ExtrudeChange, ExtrudeExtent, ExtrudeMode},
        fillet::{Fillet, FilletTarget},
        hole::{Hole, HoleKind},
        sketch::{Plane, Point2D, SketchPlane},
        split::{Split, SplitTool},
        ModelingChange, ModelingOperation,
    },
    persistent_data::{Delete, ModelingTransaction, Reorder, SetBodyMaterial},
    topo::name::{GeometryKey as Surface, SubshapeKind},
};

use occara::shape::Stop;
use uuid::Uuid;

const FACE: Kind = Kind::Topology(SubshapeKind::Face);
const EDGE: Kind = Kind::Topology(SubshapeKind::Edge);
const VERTEX: Kind = Kind::Topology(SubshapeKind::Vertex);

fn cache() -> ModelCache {
    ModelCache::new(modules::kinds())
}

fn first(model: &Inspection<'_>, kind: Kind) -> GeometryKey {
    model.page(kind, 0).unwrap().0.remove(0)
}

#[test]
fn summary_measures_the_solid_even_after_reading_the_mesh_bounds() {
    let mut f = Fixture::new();
    let (_, part) = f.document::<modeling_module::ModelingModule>();
    let cache = cache();
    let empty = cache.built(&f.view(), part).unwrap();
    let summary = design_tools::dependencies::geometry(&empty);
    for field in ["bounds", "volume_mm3", "area_mm2", "centroid_mm"] {
        assert!(summary.get(field).unwrap().is_null(), "{summary}");
    }

    // Half a ring with a 50 mm outside diameter and a 5 mm round section.
    f.half_turn(part, 1, [22.5, 0.], 2.5, [[0., -5.], [0., 5.]]);
    let model = cache.built(&f.view(), part).unwrap();
    assert!(model.bounding_box().is_some());
    let summary = design_tools::dependencies::geometry(&model);
    let bounds = &summary["bounds"];
    for (field, expected) in [
        ("min_mm", [-25., 0., -2.5]),
        ("max_mm", [25., 25., 2.5]),
        ("size_mm", [50., 25., 5.]),
    ] {
        for (axis, value) in expected.into_iter().enumerate() {
            let actual = bounds[field][axis].as_f64().unwrap();
            assert!((actual - value).abs() < 1e-6, "{bounds}");
        }
    }
}

#[test]
fn cube_topology_resolves_again_in_an_independent_build() {
    fn send_sync<T: Send + Sync>() {}
    send_sync::<GeometryKey>();
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.0);
    let view = f.view();
    let model = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let fresh = f.view();
    let rebuilt = Inspection::open(&fresh, &cache(), doc, Source::Definition(data)).unwrap();
    for (kind, count) in [(FACE, 6), (EDGE, 12), (VERTEX, 8)] {
        let (page, next) = model.page(kind, 0).unwrap();
        assert_eq!(page.len(), count);
        assert!(next.is_none());
        for key in page {
            let Item::Subshape { body, reference } = rebuilt.resolve(&key, kind).unwrap() else {
                panic!()
            };
            assert!(body.is_some());
            assert!(!reference.adjacency.is_empty());
            assert_eq!(key.document(), doc);
            assert_eq!(rebuilt.resolve(&key, Kind::Body), Err(LookupError::Stale));
        }
    }
    assert_eq!(model.dependencies(0), (vec![(id(2), id(1))], None));
    assert!(model.diagnostics(0).0.is_empty());
}

#[test]
fn identical_holes_have_distinct_walls_and_two_different_distances() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.0);
    f.step(
        data,
        3,
        ModelingOperation::Hole(Hole {
            plane: SketchPlane::World(Plane::XY),
            centers: vec![Point2D::new(0.25, 0.5), Point2D::new(0.75, 0.5)],
            kind: HoleKind::Simple { diameter: 0.2 },
            extent: ExtrudeExtent::ThroughAll,
            points: None,
            references: Vec::new(),
            drill: None,
            size: None,
            thread: None,
            concentric: None,
            along: None,
            cylinder: None,
        }),
    );
    let view = f.view();
    let model = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    assert!(
        model.model().errors.is_empty(),
        "{:?}",
        model.model().errors
    );
    let walls = model
        .page(FACE, 0)
        .unwrap()
        .0
        .into_iter()
        .filter(|key| {
            matches!(
                model.geometry(key).unwrap().geometry,
                Surface::Cylinder { .. }
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(walls.len(), 2);
    assert_ne!(walls[0], walls[1]);
    let holes = walls
        .iter()
        .map(|key| {
            let Item::Subshape { reference, .. } = model.resolve(key, FACE).unwrap() else {
                panic!()
            };
            reference.name.holes()
        })
        .collect::<Vec<_>>();
    assert_eq!(holes.len(), 2);
    assert_ne!(holes[0], holes[1]);
    let stop = Stop::default();
    let pair = model
        .measure(&walls[0], Some((&model, &walls[1])), &stop)
        .unwrap();
    assert!(!pair.failed);
    assert!(pair
        .quantities
        .iter()
        .any(|q| matches!(q, Quantity::Distance(d) if (d-0.3).abs()<1e-6)));
    assert!(pair
        .quantities
        .iter()
        .any(|q| matches!(q, Quantity::AxisDistance(d) if (d-0.5).abs()<1e-6)));
}

const fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

#[test]
fn coincident_nested_placements_and_a_rotated_copy_keep_their_own_picks() {
    let mut f = Fixture::new();
    let part = f.part(0.0).1;
    let inner = f.assembly();
    f.place(inner, 11, part, 2.0);
    let (doc, outer) = f.document::<AssemblyModule>();
    f.place(outer, 20, inner, 0.0);
    f.place(outer, 21, inner, 0.0);
    let mut rotated = instance(22, inner, 10.0);
    rotated.placement.rotation_deg[2] = 90.0;
    f.change(outer, AssemblyTransaction::AddInstance(rotated));
    let view = f.view();
    let cache = cache();
    let at =
        |i| Inspection::open(&view, &cache, doc, Source::Occurrence(&[id(i), id(11)])).unwrap();
    let (a, b, c) = (at(20), at(21), at(22));
    let point = first(&a, VERTEX);
    assert_eq!(point.path().collect::<Vec<_>>(), [id(20), id(11)]);
    assert_eq!(
        a.geometry(&point).unwrap(),
        b.geometry(&first(&b, VERTEX)).unwrap()
    );
    assert_eq!(b.resolve(&point, VERTEX), Err(LookupError::Stale));
    let [x, y, z] = a.geometry(&point).unwrap().centroid;
    let moved = first(&c, VERTEX);
    let [u, v, w] = c.geometry(&moved).unwrap().centroid;
    assert!((u - (10.0 - y)).abs() < 1e-8 && (v - x).abs() < 1e-8 && (w - z).abs() < 1e-8);
    let d = a
        .measure(&point, Some((&c, &moved)), &Stop::default())
        .unwrap();
    let distance = ((x - u).powi(2) + (y - v).powi(2)).sqrt();
    assert!(d
        .quantities
        .iter()
        .any(|q| matches!(q, Quantity::Distance(d) if (d-distance).abs()<1e-8)));
    assert!(Inspection::open(&view, &cache, doc, Source::Occurrence(&[id(11)])).is_err());
    assert!(Inspection::open(&view, &cache, doc, Source::Definition(part)).is_err());
}

#[test]
fn a_single_body_placement_uses_its_own_override_and_density() {
    let mut f = Fixture::new();
    let (part_doc, part) = f.part(0.0);
    f.cube(part, 3.0, 3);
    let depth = Parameter::new("depth", "1 mm");
    f.modeling(part, ModelingTransaction::SetParameter(depth.clone()));
    f.modeling(
        part,
        ModelingTransaction::SetExpression {
            step_id: id(2),
            input: Input::Number(Number::Depth),
            expression: Some(Expression::new("depth", Units::default())),
            settled: None,
        },
    );
    let view = f.view();
    let base = Inspection::open(&view, &cache(), part_doc, Source::Definition(part)).unwrap();
    let key = first(&base, Kind::Body);
    assert!(matches!(
        base.properties(&key).unwrap().mass_g,
        Err(materials::Unweighed::NoMaterial(_))
    ));
    let Item::Body(body, _) = base.resolve(&key, Kind::Body).unwrap() else {
        panic!()
    };
    let pla = materials::built_in_named("PLA").unwrap().id;
    f.library(|view, library, cb| {
        materials::plan_use(view, library, pla, cb).unwrap();
    });
    f.modeling(
        part,
        ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
            id: body.clone(),
            material: Some(pla),
        }),
    );
    let (doc, assy) = f.document::<AssemblyModule>();
    let mut placed = instance(30, part, 10.0);
    placed.target = InstanceTarget::Body(body);
    placed.overrides =
        ParameterOverrides::from([(depth.id, Expression::new("4 mm", Units::default()))]);
    f.change(assy, AssemblyTransaction::AddInstance(placed));
    let view = f.view();
    let placed = Inspection::open(&view, &cache(), doc, Source::Occurrence(&[id(30)])).unwrap();
    assert_eq!(placed.page(FACE, 0).unwrap().0.len(), 6);
    let (keys, _) = placed.page(Kind::Body, 0).unwrap();
    assert_eq!(keys.len(), 1);
    let properties = placed.properties(&keys[0]).unwrap();
    let (volume, center) = properties.body.solid.unwrap();
    assert!((volume - 4.0).abs() < 1e-8);
    assert!((center[0] - 10.5).abs() < 1e-8 && (center[2] - 2.0).abs() < 1e-8);
    assert!((properties.mass_g.unwrap() - 0.00496).abs() < 1e-8);
    assert_eq!(placed.resolve(&key, Kind::Body), Err(LookupError::Stale));
    f.change(
        assy,
        AssemblyTransaction::EditInstance {
            id: id(30),
            change: InstanceChange::SetOverrides(ParameterOverrides::default()),
        },
    );
    let updated = f.view();
    let reset = Inspection::open(&updated, &cache(), doc, Source::Occurrence(&[id(30)])).unwrap();
    assert_eq!(reset.resolve(&keys[0], Kind::Body), Err(LookupError::Stale));
    let fresh = first(&reset, Kind::Body);
    assert!((reset.properties(&fresh).unwrap().body.solid.unwrap().0 - 1.0).abs() < 1e-8);
}

#[test]
fn an_unplaced_inline_definition_must_belong_to_the_inspected_assembly() {
    let mut f = Fixture::new();
    let (doc, host) = f.document::<AssemblyModule>();
    let data = f.inline_part(doc);
    assert!(Inspection::open(&f.view(), &cache(), doc, Source::Definition(data)).is_err());
    f.change(
        host,
        AssemblyTransaction::AddInlinePart(InlinePart {
            data,
            name: "Insert".into(),
        }),
    );
    let other = f.document::<AssemblyModule>().0;
    let view = f.view();
    let part = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let face = first(&part, FACE);
    assert_eq!(face.path().count(), 0);
    assert_eq!(face.document(), doc);
    assert_eq!(face.owner(), doc);
    assert_eq!(face.source(), data);
    f.place(host, 7, data, 1.0);
    let updated = f.view();
    let definition = Inspection::open(&updated, &cache(), doc, Source::Definition(data)).unwrap();
    let instance = Inspection::open(&updated, &cache(), doc, Source::Occurrence(&[id(7)])).unwrap();
    assert!(matches!(
        definition.measure(
            &first(&definition, FACE),
            Some((&instance, &first(&instance, FACE))),
            &Stop::default()
        ),
        Err(LookupError::Stale)
    ));
    assert!(Inspection::open(&view, &cache(), other, Source::Definition(data)).is_err());
}

#[test]
fn a_consumer_sees_only_its_inputs_and_never_falls_back_to_the_end() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.0);
    f.cube(data, 4.0, 3);
    f.open_depth_draft(data, id(2), 90.0);
    let view = f.view();
    let open = || Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let complete = open();
    assert_eq!(complete.model().bodies.len(), 2);
    assert!((complete.model().shape.volume() - 2.0).abs() < 1e-6);
    let start = open().before(id(1), &NoProject).unwrap();
    assert!(start.model().bodies.is_empty());
    assert!(start.model().sketches.is_empty());
    assert!(start.page(FACE, 0).unwrap().0.is_empty());
    struct Halted;
    impl ProjectInputs for Halted {
        fn halted(&self, step: WalkedStep) -> Option<Halt> {
            (step.step == id(2)).then_some(Halt::Crashed)
        }
    }
    let stopped = open().before(id(3), &Halted).unwrap();
    assert!(stopped.model().bodies.is_empty());
    let (diagnostics, next) = stopped.diagnostics(0);
    assert!(next.is_none());
    assert!(matches!(diagnostics.first(), Some(Diagnostic::Error(e)) if e.step == id(2)));
    let prefix = open().before(id(3), &NoProject).unwrap();
    assert_eq!(prefix.model().bodies.len(), 1);
    assert_eq!(prefix.dependencies(0).0, [(id(2), id(1))]);
    let face = first(&prefix, FACE);
    assert_eq!(complete.resolve(&face, FACE), Err(LookupError::Stale));
    let region = first(&prefix, Kind::Region(id(1)));
    assert!(matches!(
        prefix.resolve(&region, region.kind()).unwrap(),
        Item::Region(_)
    ));
    f.modeling(
        data,
        ModelingTransaction::Reorder(Reorder {
            id: id(3),
            before: Some(id(2)),
            folder: None,
        }),
    );
    let reordered = f.view();
    let changed = Inspection::open(&reordered, &cache(), doc, Source::Definition(data))
        .unwrap()
        .before(id(3), &NoProject)
        .unwrap();
    assert_eq!(changed.resolve(&face, FACE), Err(LookupError::Stale));
    assert_eq!(
        changed.resolve(&region, region.kind()),
        Err(LookupError::Stale)
    );
    f.modeling(
        data,
        ModelingTransaction::Delete(Delete {
            id: id(3),
            name: "Profile".into(),
        }),
    );
    let removed = f.view();
    let changed = Inspection::open(&removed, &cache(), doc, Source::Definition(data)).unwrap();
    assert!(matches!(
        changed.before(id(3), &NoProject),
        Err(LookupError::Stale)
    ));
}

#[test]
fn a_changed_face_with_the_same_semantic_name_requires_fresh_inspection() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.0);
    let view = f.view();
    let base = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let key = base
        .page(FACE, 0)
        .unwrap()
        .0
        .into_iter()
        .find(|k| base.geometry(k).unwrap().centroid[2] > 0.99)
        .unwrap();
    let Item::Subshape { reference, .. } = base.resolve(&key, FACE).unwrap() else {
        panic!()
    };
    f.modeling(
        data,
        ModelingTransaction::Edit {
            step_id: id(2),
            change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
                depth: 2.0,
            })),
        },
    );
    let changed = f.view();
    let now = Inspection::open(&changed, &cache(), doc, Source::Definition(data)).unwrap();
    assert_eq!(now.model().names.resolve(&reference.name).len(), 1);
    assert_eq!(now.resolve(&key, FACE), Err(LookupError::Stale));
    assert!(now
        .page(FACE, 0)
        .unwrap()
        .0
        .iter()
        .any(|k| now.geometry(k).unwrap().centroid[2] > 1.99));
}

#[test]
fn a_split_piece_keeps_its_mark_and_a_page_does_not_repeat_an_edge() {
    let mut f = Fixture::new();
    let (doc, data) = f.document::<modeling_module::ModelingModule>();
    f.bar(data, [-2.0, 2.0], 1, ExtrudeMode::Add);
    let body = cache().built(&f.view(), data).unwrap().bodies[0].id.clone();
    f.step(
        data,
        3,
        ModelingOperation::Split(Split {
            bodies: vec![body],
            tool: Some(SplitTool::World(Plane::YZ)),
        }),
    );
    f.cube(data, 5.0, 4);
    let view = f.view();
    let model = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let bodies = model.page(Kind::Body, 0).unwrap().0;
    assert_eq!(bodies.len(), 3);
    for pick in &bodies[..2] {
        assert!(matches!(
            model.resolve(pick, Kind::Body).unwrap(),
            Item::Body(_, Some(_))
        ));
        assert!((model.properties(pick).unwrap().body.solid.unwrap().0 - 2.0).abs() < 1e-6);
    }
    let (one, next) = model.page(EDGE, 0).unwrap();
    let (two, end) = model.page(EDGE, next.unwrap()).unwrap();
    assert_eq!(one.len() + two.len(), 36);
    assert!(end.is_none());
    assert!(two.iter().all(|key| !one.contains(key)));
}

#[test]
fn a_suppressed_fillet_input_is_a_lost_slot_until_restored() {
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.0);
    f.cube(data, 3.0, 3);
    let view = f.view();
    let model = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let edges = model.page(EDGE, 0).unwrap().0;
    let on = |step| {
        edges
            .iter()
            .find_map(|key| match model.resolve(key, EDGE).unwrap() {
                Item::Subshape { reference, .. } if reference.name.step == id(step) => {
                    Some(reference)
                }
                _ => None,
            })
            .unwrap()
    };
    f.step(
        data,
        5,
        ModelingOperation::Fillet(Fillet::new(0.1, FilletTarget::Edges(vec![on(2), on(4)]))),
    );
    let suppress = |suppressed| ModelingTransaction::Suppress {
        step_id: id(4),
        suppressed,
    };
    f.modeling(data, suppress(true));
    let view = f.view();
    let broken = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let slot = first(&broken, Kind::Lost);
    let Item::Lost(lost) = broken.resolve(&slot, Kind::Lost).unwrap() else {
        panic!()
    };
    assert!(lost.suppressed);
    assert_eq!(lost.step, id(5));
    f.modeling(data, suppress(false));
    let view = f.view();
    let restored = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    assert_eq!(restored.resolve(&slot, Kind::Lost), Err(LookupError::Stale));
    assert!(restored.page(Kind::Lost, 0).unwrap().0.is_empty());
}

#[test]
fn indistinguishable_fragments_are_ambiguous_and_nearby_faces_are_stale() {
    use modeling_module::topo::registry::NameRegistry;
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.0);
    let view = f.view();
    let part = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let Item::Subshape { mut reference, .. } = part.resolve(&first(&part, FACE), FACE).unwrap()
    else {
        panic!()
    };
    let mut model = part.model().clone();
    let face = inspection::exact_subshape(&model, &reference)
        .unwrap()
        .clone();
    let mut names = NameRegistry::default();
    names.insert(reference.name.clone(), face.clone());
    names.insert(reference.name.clone(), face.deep_copy().unwrap());
    model.names = names.into();
    reference = model.neighbors().reference(&face).unwrap();
    assert_eq!(model.names.resolve(&reference.name).len(), 2);
    assert!(matches!(
        inspection::exact_subshape(&model, &reference),
        Err(LookupError::Ambiguous)
    ));
    reference.fingerprint.centroid[0] += 1e-9;
    assert!(matches!(
        inspection::exact_subshape(&model, &reference),
        Err(LookupError::Stale)
    ));
}

#[test]
fn two_offset_planes_measure_in_the_same_definition() {
    use modeling_module::operation::datum::DatumPlane;
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.0);
    for (step, offset) in [(3, 2.0), (4, 7.0)] {
        f.step(
            data,
            step,
            ModelingOperation::Datum(DatumPlane {
                base: SketchPlane::World(Plane::XY),
                offset,
                ..Default::default()
            }),
        );
    }
    let view = f.view();
    let model = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let (planes, next) = model.page(Kind::Datum, 0).unwrap();
    assert!(next.is_none());
    assert_eq!(planes.len(), 2);
    let pair = model
        .measure(&planes[0], Some((&model, &planes[1])), &Stop::default())
        .unwrap();
    assert!(pair
        .quantities
        .iter()
        .any(|q| matches!(q, Quantity::Distance(d) if (d-5.0).abs()<1e-8)));
}

#[test]
fn a_live_datum_axis_is_unmeasurable_and_a_removed_one_is_stale() {
    use modeling_module::operation::{
        datum::{DatumKind, DatumPlane},
        datum_axis::DatumAxis,
    };
    let mut f = Fixture::new();
    let (doc, data) = f.part(0.);
    f.step(
        data,
        3,
        ModelingOperation::Datum(DatumPlane {
            base: SketchPlane::World(Plane::XY),
            kind: DatumKind::Axis(DatumAxis::Planes {
                second: Some(SketchPlane::World(Plane::XZ)),
                along: None,
                flip: false,
            }),
            ..Default::default()
        }),
    );
    let view = f.view();
    let model = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    let axis = first(&model, Kind::Datum);
    assert!(matches!(
        model.measure(&axis, None, &Stop::default()),
        Err(LookupError::UnsupportedAxis)
    ));
    f.part_change(
        data,
        ModelingTransaction::Delete(Delete {
            id: id(3),
            name: "Step 3".into(),
        }),
    );
    let view = f.view();
    let model = Inspection::open(&view, &cache(), doc, Source::Definition(data)).unwrap();
    assert!(matches!(
        model.measure(&axis, None, &Stop::default()),
        Err(LookupError::Stale)
    ));
}
