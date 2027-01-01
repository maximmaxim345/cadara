//! An assembly drawn behind a part edited in place inside an assembly it places.

use assembly_module::assembly::{AssemblyTransaction, InlinePart, InstanceChange};
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::session::SessionChange as AssemblyChange;
use assembly_module::AssemblyModule;
use model_cache::ModelCache;
use modeling_module::expression::{Expression, Parameter, ParameterOverrides, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::persistent_data::{BuiltModel, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::session_data::SessionChange;
use modeling_module::snap::SnapGeometry;
use modeling_module::topo::name::TopoRef;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::{DataId, TrackedProjectView};
use std::sync::Arc;
use uuid::Uuid;

mod common;
use common::Fixture;

/// The extrude of the plinth, whose depth reads the parameter `depth`.
const EXTRUDE: Uuid = Uuid::from_u128(2);

/// The plinth of the first pedestal.
const FIRST: [Uuid; 2] = [Uuid::from_u128(11), Uuid::from_u128(1)];

/// A lamp placing a pedestal as 11 and 12 and a plinth itself as 13. The pedestal places the
/// plinth, 1 mm high, as 1 and 2, the second overriding its height with 5 mm.
struct Lamp {
    f: Fixture,
    cache: Arc<ModelCache>,
    plinth: DataId,
    pedestal: DataId,
    lamp: DataId,
    depth: Parameter,
}

/// An instance by the numbers of the instances leading to it, and its height while it shows.
type Placed = (Vec<u128>, Option<f64>);

impl Lamp {
    fn new() -> Self {
        let mut f = Fixture::new();
        let plinth = f.part(0.0).1;
        let depth = Parameter::new("depth", "1 mm");
        f.modeling(plinth, ModelingTransaction::SetParameter(depth.clone()));
        f.modeling(plinth, reads("depth"));
        let (pedestal, lamp) = (f.assembly(), f.assembly());
        f.place(pedestal, 1, plinth, 0.0);
        f.place(pedestal, 2, plinth, 2.0);
        f.place(lamp, 11, pedestal, 0.0);
        f.place(lamp, 12, pedestal, 10.0);
        f.place(lamp, 13, plinth, 20.0);
        let mut lamp = Self {
            f,
            cache: Arc::new(ModelCache::new(modules::kinds())),
            plinth,
            pedestal,
            lamp,
            depth,
        };
        lamp.set_overrides(lamp.pedestal, 2, "5 mm");
        lamp
    }

    /// Overrides the plinth's height at the instance `id` of `assembly`.
    fn set_overrides(&mut self, assembly: DataId, id: u128, height: &str) {
        let height = Expression::new(height, Units::default());
        let overrides = ParameterOverrides::from([(self.depth.id, height)]);
        self.edit(assembly, id, InstanceChange::SetOverrides(overrides));
    }

    fn edit(&mut self, assembly: DataId, id: u128, change: InstanceChange) {
        let id = Uuid::from_u128(id);
        (self.f).change(assembly, AssemblyTransaction::EditInstance { id, change });
    }

    /// Opens a draft of the plinth's extrude reading `depth`.
    fn draft(&mut self, depth: &str) {
        self.f.open_depth_draft(self.plinth, EXTRUDE, 1.0);
        self.type_depth(depth);
    }

    fn type_depth(&mut self, depth: &str) {
        let f = &mut self.f;
        f.session::<ModelingModule>(self.plinth, SessionChange::CheckpointDraft);
        f.session::<ModelingModule>(self.plinth, SessionChange::EditDraft(reads(depth)));
    }

    fn close_draft(&mut self) {
        (self.f).session::<ModelingModule>(self.plinth, SessionChange::CloseDraft);
    }

    /// The `host` behind the plinth `way` leads to.
    fn behind(&self, host: DataId, way: &[Uuid]) -> Arc<BuiltModel> {
        let (tracked, _) = TrackedProjectView::new(self.f.view());
        let (shown, settled) = self
            .cache
            .hosting_tracked(&tracked, host, way, self.plinth)
            .unwrap();
        assert!(settled, "a cache building where asked never stands in");
        Arc::clone(shown.model())
    }

    /// The parts of the lamp behind the first plinth of its first pedestal.
    fn around_first(&self) -> Vec<Placed> {
        placed(&self.behind(self.lamp, &FIRST))
    }
}

fn reads(depth: &str) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: EXTRUDE,
        input: Input::Number(Number::Depth),
        expression: Some(Expression::new(depth, Units::default())),
        settled: None,
    }
}

fn placed(model: &BuiltModel) -> Vec<Placed> {
    let leaves = model.occurrences.iter().flat_map(|o| o.leaves());
    leaves
        .map(|leaf| {
            let ids = leaf.ids().iter().map(Uuid::as_u128).collect();
            let height = leaf.shown.then(|| height(&leaf.occurrence().source));
            (ids, height)
        })
        .collect()
}

fn height(model: &BuiltModel) -> f64 {
    let (min, max) = model.shape.bounding_box().unwrap();
    (max[2] - min[2]).round()
}

/// The five plinths of the lamp, with the heights they show.
fn plinths(heights: [Option<f64>; 5]) -> Vec<Placed> {
    let ways: [&[u128]; 5] = [&[11, 1], &[11, 2], &[12, 1], &[12, 2], &[13]];
    let ways = ways.into_iter().map(<[u128]>::to_vec);
    ways.zip(heights).collect()
}

#[test]
fn only_the_plinth_edited_is_left_out_and_every_other_shows_the_draft() {
    let mut lamp = Lamp::new();
    lamp.draft("depth * 2");
    let shown = plinths([None, Some(10.0), Some(2.0), Some(10.0), Some(2.0)]);
    assert_eq!(lamp.around_first(), shown);
    let model = lamp.behind(lamp.lamp, &FIRST);
    let left = common::min_x(&model.shape);
    assert!((left - 2.0).abs() < 1e-6, "the shape lacks it too: {left}");
}

#[test]
fn the_lamp_follows_the_draft_as_it_opens_changes_and_closes() {
    let mut lamp = Lamp::new();
    let committed = plinths([None, Some(5.0), Some(1.0), Some(5.0), Some(1.0)]);
    assert_eq!(lamp.around_first(), committed, "no draft is open");
    lamp.draft("depth * 2");
    let doubled = plinths([None, Some(10.0), Some(2.0), Some(10.0), Some(2.0)]);
    assert_eq!(lamp.around_first(), doubled, "the draft opened");
    lamp.type_depth("depth * 3");
    let tripled = plinths([None, Some(15.0), Some(3.0), Some(15.0), Some(3.0)]);
    assert_eq!(lamp.around_first(), tripled, "the draft changed");
    (lamp.f).session::<ModelingModule>(lamp.plinth, SessionChange::UndoDraft);
    assert_eq!(lamp.around_first(), doubled, "an undo inside the draft");
    lamp.close_draft();
    assert_eq!(lamp.around_first(), committed, "the draft cancelled");
}

#[test]
fn the_lamp_and_the_pedestal_themselves_keep_what_is_committed() {
    let mut lamp = Lamp::new();
    lamp.draft("depth * 2");
    let _ = lamp.around_first();
    let view = lamp.f.view();
    let committed = plinths([Some(1.0), Some(5.0), Some(1.0), Some(5.0), Some(1.0)]);
    assert_eq!(
        placed(&lamp.cache.built(&view, lamp.lamp).unwrap()),
        committed
    );
    let shown = lamp.cache.shown(&view, lamp.lamp).unwrap();
    assert_eq!(placed(shown.model()), committed);
    let pedestal = lamp.cache.built(&view, lamp.pedestal).unwrap();
    assert_eq!(
        placed(&pedestal),
        [(vec![1], Some(1.0)), (vec![2], Some(5.0))]
    );
}

#[test]
fn a_lamp_without_a_draft_places_the_pedestal_as_its_own_tab_shows_it() {
    let lamp = Lamp::new();
    let model = lamp.behind(lamp.lamp, &FIRST);
    let pedestal = lamp.cache.built(&lamp.f.view(), lamp.pedestal).unwrap();
    assert!(Arc::ptr_eq(&model.occurrences[1].source, &pedestal));
}

#[test]
fn a_part_is_left_out_two_assemblies_down() {
    let mut lamp = Lamp::new();
    let room = lamp.f.assembly();
    lamp.f.place(room, 21, lamp.lamp, 0.0);
    lamp.f.place(room, 22, lamp.lamp, 50.0);
    lamp.draft("depth * 2");
    let way = [21, 12, 1].map(Uuid::from_u128);
    let lines = placed(&lamp.behind(room, &way));
    let hidden: Vec<_> = lines
        .iter()
        .filter(|(_, height)| height.is_none())
        .collect();
    assert_eq!(hidden, [&(vec![21, 12, 1], None)]);
    let heights = lines.iter().filter_map(|(_, height)| *height);
    assert_eq!(heights.clone().count(), 9);
    assert!(heights
        .into_iter()
        .all(|height| height == 2.0 || height == 10.0));
}

#[test]
fn what_is_hidden_inside_the_pedestal_stays_hidden_beside_the_plinth_edited() {
    let mut lamp = Lamp::new();
    let hidden = FIRST.map(|id| {
        if id == FIRST[1] {
            Uuid::from_u128(2)
        } else {
            id
        }
    });
    (lamp.f).session::<AssemblyModule>(
        lamp.lamp,
        AssemblyChange::ToggleHiddenInside(hidden.to_vec()),
    );
    let shown = plinths([None, None, Some(1.0), Some(5.0), Some(1.0)]);
    assert_eq!(lamp.around_first(), shown);
}

#[test]
fn the_lamp_says_where_the_plinth_lies_inside_the_turned_pedestal() {
    let mut lamp = Lamp::new();
    let placement = Placement {
        translation: [10.0, 0.0, 0.0],
        rotation_deg: [0.0, 0.0, 90.0],
    };
    lamp.edit(lamp.lamp, 12, InstanceChange::SetPlacement(placement));
    let way = [12, 2].map(Uuid::from_u128);
    let at = || lamp.cache.hosted_placement(lamp.lamp, &way, lamp.plinth);
    assert!(at().is_none(), "nothing is built yet");
    let _ = lamp.behind(lamp.lamp, &way);
    let at = at().expect("the lamp built").translation.vector;
    let off = (at - nalgebra::Vector3::new(10.0, 2.0, 0.0)).norm();
    assert!(off < 1e-9, "2 mm along the pedestal's X is along Y: {at:?}");
}

#[test]
fn the_lamp_lists_each_build_with_the_draft_once() {
    let mut lamp = Lamp::new();
    let own = AssemblyTransaction::RemoveInstance(Uuid::from_u128(13));
    lamp.f.change(lamp.lamp, own);
    let _ = lamp.around_first();
    let runs = |lamp: &Lamp| {
        let runs = lamp.cache.hosted_runs(lamp.lamp, &FIRST, lamp.plinth);
        let mut runs: Vec<_> = runs
            .into_iter()
            .map(|run| (run.overrides.is_some(), height(&run.value.unwrap())))
            .collect();
        runs.sort_by_key(|run| run.0);
        runs
    };
    assert_eq!(runs(&lamp), []);
    lamp.draft("depth * 2");
    let _ = lamp.around_first();
    assert_eq!(runs(&lamp), [(false, 2.0), (true, 10.0)]);
}

#[test]
fn releasing_the_lamp_drops_all_it_built_around_the_draft_and_keeps_what_is_committed() {
    let mut lamp = Lamp::new();
    lamp.draft("depth * 2");
    let own = lamp.cache.built(&lamp.f.view(), lamp.pedestal).unwrap();
    let built = lamp.behind(lamp.lamp, &FIRST);
    let pedestal = &built.occurrences[1].source;
    let dropped = [&built, pedestal, &pedestal.occurrences[0].source].map(Arc::downgrade);
    drop(built);
    let alive = || dropped.iter().filter(|model| model.upgrade().is_some());
    assert_eq!(alive().count(), 3, "the cache keeps them");
    lamp.cache.retain(&lamp.f.view());
    assert_eq!(alive().count(), 3, "also while the draft is open");
    lamp.cache.release_hosting(lamp.lamp, &FIRST, lamp.pedestal);
    assert_eq!(alive().count(), 0);
    let again = lamp.cache.built(&lamp.f.view(), lamp.pedestal).unwrap();
    assert!(Arc::ptr_eq(&own, &again));
}

#[test]
fn closing_the_draft_lets_the_pedestal_built_with_it_go() {
    let mut lamp = Lamp::new();
    lamp.draft("depth * 2");
    let drafted = Arc::downgrade(&lamp.behind(lamp.lamp, &FIRST).occurrences[1].source);
    lamp.close_draft();
    lamp.cache.retain(&lamp.f.view());
    let _ = lamp.around_first();
    lamp.cache.retain(&lamp.f.view());
    // The host's older build still holds it for an undo, until the lamp is released.
    lamp.cache.release_hosting(lamp.lamp, &FIRST, lamp.pedestal);
    assert!(drafted.upgrade().is_none());
}

#[test]
fn a_plinth_edited_in_two_places_keeps_its_build_until_both_end() {
    let lamp = Lamp::new();
    let second = [11, 2].map(Uuid::from_u128);
    let at = model_cache::Placed {
        host: lamp.pedestal,
        instance: second[1],
    };
    let _ = lamp.behind(lamp.lamp, &second);
    let _ = lamp.behind(lamp.pedestal, &second[1..]);
    let (tracked, _) = TrackedProjectView::new(lamp.f.view());
    let (shown, _) = (lamp.cache.placed_tracked(&tracked, lamp.plinth, at)).unwrap();
    let edited = Arc::downgrade(shown.model());
    drop(shown);
    lamp.cache
        .release_hosting(lamp.lamp, &second, lamp.pedestal);
    assert!(
        edited.upgrade().is_some(),
        "the pedestal's tab edits it too"
    );
    lamp.cache
        .release_hosting(lamp.pedestal, &second[1..], lamp.pedestal);
    assert!(edited.upgrade().is_none());
}

#[test]
fn a_plinth_left_goes_though_another_assembly_places_one_under_the_same_id() {
    let mut lamp = Lamp::new();
    let stool = lamp.f.assembly();
    lamp.f.place(stool, 2, lamp.plinth, 0.0);
    lamp.set_overrides(stool, 2, "7 mm");
    let instance = Uuid::from_u128(2);
    let edited = |host| {
        let _ = lamp.behind(host, &[instance]);
        let (tracked, _) = TrackedProjectView::new(lamp.f.view());
        let at = model_cache::Placed { host, instance };
        let (shown, _) = (lamp.cache.placed_tracked(&tracked, lamp.plinth, at)).unwrap();
        Arc::downgrade(shown.model())
    };
    let (in_the_pedestal, in_the_stool) = (edited(lamp.pedestal), edited(stool));
    let release = |host| lamp.cache.release_hosting(host, &[instance], host);
    release(lamp.pedestal);
    assert!(in_the_pedestal.upgrade().is_none());
    assert!(in_the_stool.upgrade().is_some(), "that one is still edited");
    release(stool);
    assert!(in_the_stool.upgrade().is_none());
}

#[test]
fn two_parts_edited_at_once_each_show_only_their_own_draft_behind_them() {
    let mut lamp = Lamp::new();
    let arm = lamp.f.part(30.0).1;
    lamp.f.place(lamp.pedestal, 3, arm, 0.0);
    lamp.draft("depth * 2");
    lamp.f.open_depth_draft(arm, EXTRUDE, 7.0);
    let arms = |model: &BuiltModel| -> Vec<Placed> {
        let placed = placed(model).into_iter();
        placed.filter(|(ids, _)| ids.last() == Some(&3)).collect()
    };
    for _ in 0..2 {
        let behind_the_plinth = lamp.behind(lamp.lamp, &FIRST);
        let committed = [(vec![11, 3], Some(1.0)), (vec![12, 3], Some(1.0))];
        assert_eq!(arms(&behind_the_plinth), committed);
        let (tracked, _) = TrackedProjectView::new(lamp.f.view());
        let way = [11, 3].map(Uuid::from_u128);
        let behind_the_arm = lamp.cache.hosting_tracked(&tracked, lamp.lamp, &way, arm);
        let (behind_the_arm, _) = behind_the_arm.unwrap();
        let behind_the_arm = placed(behind_the_arm.model());
        assert!(behind_the_arm.contains(&(vec![11, 3], None)));
        assert!(behind_the_arm.contains(&(vec![12, 3], Some(7.0))));
        assert!(behind_the_arm.contains(&(vec![12, 1], Some(1.0))));
    }
}

#[test]
fn a_change_of_the_pedestal_reaches_the_lamp_while_the_draft_is_open() {
    let mut lamp = Lamp::new();
    lamp.draft("depth * 2");
    let _ = lamp.around_first();
    lamp.set_overrides(lamp.pedestal, 2, "6 mm");
    let shown = plinths([None, Some(12.0), Some(2.0), Some(12.0), Some(2.0)]);
    assert_eq!(lamp.around_first(), shown);
    // A pedestal that gets its first plinth only now.
    let other = lamp.f.assembly();
    lamp.f.place(lamp.lamp, 14, other, 40.0);
    let _ = lamp.around_first();
    lamp.f.place(other, 1, lamp.plinth, 0.0);
    let all = lamp.around_first();
    assert_eq!(all.last(), Some(&(vec![14, 1], Some(2.0))));
}

#[test]
fn values_set_on_a_placed_assembly_reach_no_part_inside_it() {
    let mut lamp = Lamp::new();
    let own = lamp.cache.built(&lamp.f.view(), lamp.pedestal).unwrap();
    lamp.set_overrides(lamp.lamp, 11, "9 mm");
    let built = lamp.cache.built(&lamp.f.view(), lamp.lamp).unwrap();
    assert!(Arc::ptr_eq(&built.occurrences[0].source, &own));
    lamp.draft("depth * 2");
    let shown = plinths([None, Some(10.0), Some(2.0), Some(10.0), Some(2.0)]);
    assert_eq!(lamp.around_first(), shown);
}

/// Every part `model` places: the instances down to it, whether it shows, its height, where it
/// lies and how it is turned.
fn seen(model: &BuiltModel) -> Vec<(Vec<Uuid>, bool, f64, [f64; 6])> {
    let leaves = model.occurrences.iter().flat_map(|o| o.leaves());
    leaves
        .map(|leaf| {
            let at = leaf.placement.translation.vector;
            let turned = leaf.placement.rotation.scaled_axis();
            let at = [at.x, at.y, at.z, turned.x, turned.y, turned.z];
            // Adding zero makes a negative zero positive.
            let at = at.map(|number| (number * 1e5).round() / 1e5 + 0.0);
            let height = height(&leaf.occurrence().source);
            (leaf.ids(), leaf.shown, height, at)
        })
        .collect()
}

/// Checks that each of `hosts` drawn behind the instance of `part` its way leads to, with the
/// extrude of `part` drafted to read `depth`, is what the same change accepted and that instance
/// hidden builds in an empty cache. Gives the height each host has before and with the draft.
fn behind_a_draft_as_accepted(
    f: &mut Fixture,
    part: DataId,
    depth: &str,
    hosts: &[(DataId, Vec<Uuid>)],
) -> Vec<[f64; 2]> {
    let cache = Arc::new(ModelCache::new(modules::kinds()));
    let behind = |f: &Fixture, (host, way): &(DataId, Vec<Uuid>)| {
        let (tracked, _) = TrackedProjectView::new(f.view());
        let (shown, _) = (cache.hosting_tracked(&tracked, *host, way, part)).unwrap();
        Arc::clone(shown.model())
    };
    let before: Vec<_> = hosts.iter().map(|at| height(&behind(f, at))).collect();
    f.open_depth_draft(part, EXTRUDE, 1.0);
    f.session::<ModelingModule>(part, SessionChange::EditDraft(reads(depth)));
    let drafted: Vec<_> = hosts.iter().map(|at| behind(f, at)).collect();
    f.session::<ModelingModule>(part, SessionChange::CloseDraft);
    f.part_change(part, reads(depth));
    for ((host, way), drafted) in hosts.iter().zip(&drafted) {
        let hide = || match way[..] {
            [one] => AssemblyChange::ToggleHidden(one),
            _ => AssemblyChange::ToggleHiddenInside(way.clone()),
        };
        f.session::<AssemblyModule>(*host, hide());
        let accepted = Arc::new(ModelCache::new(modules::kinds()));
        let accepted = accepted.shown(&f.view(), *host).unwrap();
        assert_eq!(seen(drafted), seen(accepted.model()), "behind {way:?}");
        f.session::<AssemblyModule>(*host, hide());
    }
    let heights = drafted.iter().map(|model| height(model));
    before.into_iter().zip(heights).map(Into::into).collect()
}

/// The uppermost face of what `data` builds to.
fn top(f: &Fixture, data: DataId) -> TopoRef {
    let cache = ModelCache::new(modules::kinds());
    let model = cache.built(&f.view(), data).unwrap();
    let faces = model.shape.faces();
    faces
        .filter_map(|face| {
            let face = Shape::from_face(&face);
            model.names.reference(&face, &model.shape)
        })
        .max_by(|a, b| {
            let height = |face: &TopoRef| face.fingerprint.centroid[2];
            height(a).total_cmp(&height(b))
        })
        .unwrap()
}

/// Stands the instance `moved` of `assembly` on the uppermost face of its instance `on` of `base`.
fn stand(f: &mut Fixture, assembly: DataId, moved: u128, (on, base): (u128, DataId)) {
    let snap = |instance, geometry| {
        let instance = Uuid::from_u128(instance);
        Some(Box::new(Snap::new(instance, geometry, None)))
    };
    let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
    let joint = Joint {
        id: Uuid::from_u128(moved + 100),
        kind: JointKind::Rigid,
        first: snap(moved, origin),
        second: snap(on, SnapGeometry::FaceCenter(top(f, base))),
        flip: true,
        together: true,
        ..Joint::default()
    };
    f.change(assembly, AssemblyTransaction::AddJoint(joint));
}

fn way<const N: usize>(ids: [u128; N]) -> Vec<Uuid> {
    ids.map(Uuid::from_u128).to_vec()
}

#[test]
fn a_longer_column_lifts_its_cap_and_the_pedestal_standing_on_the_first() {
    let mut f = Fixture::new();
    let (column, cap) = (f.part(0.0).1, f.part(0.0).1);
    let (pedestal, lamp) = (f.assembly(), f.assembly());
    f.place(pedestal, 1, column, 0.0);
    f.place(pedestal, 2, cap, 0.0);
    stand(&mut f, pedestal, 2, (1, column));
    f.place(lamp, 11, pedestal, 0.0);
    f.place(lamp, 12, pedestal, 10.0);
    stand(&mut f, lamp, 12, (11, pedestal));
    let hosts = [
        (pedestal, way([1])),
        (lamp, way([11, 1])),
        (lamp, way([12, 1])),
    ];
    let heights = behind_a_draft_as_accepted(&mut f, column, "3 mm", &hosts);
    // The column left out leaves the cap of the first pedestal, 2 mm higher than before.
    assert_eq!(heights[1], [3.0, 5.0], "{heights:?}");
    assert_eq!(heights[2], [4.0, 8.0], "{heights:?}");
}

#[test]
fn a_part_reached_through_copies_of_patterns_is_left_out_alone() {
    let row = |id, part, spacing| {
        AssemblyTransaction::AddPattern(InstancePattern {
            id: Uuid::from_u128(id),
            name: "Row".into(),
            parts: vec![Uuid::from_u128(part)],
            kind: InstancePatternKind::Linear {
                direction: PatternAxis {
                    on: None,
                    reference: AxisRef::World(WorldAxis::Y),
                    flip: false,
                },
                count: 2,
                spacing,
            },
            skipped: vec![],
            expressions: assembly_module::number::Expressions::default(),
        })
    };
    let mut f = Fixture::new();
    let plinth = f.part(0.0).1;
    let (pedestal, lamp) = (f.assembly(), f.assembly());
    f.place(pedestal, 1, plinth, 0.0);
    f.change(pedestal, row(51, 1, 3.0));
    f.place(lamp, 11, pedestal, 0.0);
    f.change(lamp, row(52, 11, 20.0));
    let copy = |data| {
        let cache = ModelCache::new(modules::kinds());
        let built = cache.built(&f.view(), data).unwrap();
        let mut copies = built.occurrences.iter().filter(|o| o.copy.is_some());
        copies.next().expect("the pattern places one").id
    };
    let (of_the_plinth, of_the_pedestal) = (copy(pedestal), copy(lamp));
    let (one, first) = (Uuid::from_u128(1), Uuid::from_u128(11));
    let hosts = [
        (lamp, vec![of_the_pedestal, one]),
        (lamp, vec![first, of_the_plinth]),
        (lamp, vec![of_the_pedestal, of_the_plinth]),
    ];
    let heights = behind_a_draft_as_accepted(&mut f, plinth, "3 mm", &hosts);
    assert_eq!(heights, [[1.0, 3.0]; 3], "the other three still show");
}

#[test]
fn an_inline_leg_reads_the_parameter_of_its_table_inside_a_hall_with_one_of_that_name() {
    let mut f = Fixture::new();
    let (document, table) = f.document::<AssemblyModule>();
    let leg = f.inline_part(document);
    let inline = InlinePart {
        data: leg,
        name: "Leg".into(),
    };
    f.change(table, AssemblyTransaction::AddInlinePart(inline));
    let gap = |value| AssemblyTransaction::SetParameter(Parameter::new("gap", value));
    f.change(table, gap("2 mm"));
    f.part_change(leg, reads("gap"));
    f.place(table, 1, leg, 0.0);
    f.place(table, 2, leg, 3.0);
    let hall = f.assembly();
    f.change(hall, gap("9 mm"));
    f.place(hall, 11, table, 0.0);
    f.place(hall, 12, table, 10.0);
    let hosts = [(table, way([1])), (hall, way([11, 2]))];
    let heights = behind_a_draft_as_accepted(&mut f, leg, "gap * 3", &hosts);
    assert_eq!(heights, [[2.0, 6.0]; 2]);
}
