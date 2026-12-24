//! A Shell whose picked face an earlier step split into pieces.

use modeling_module::body::BodyId;
use modeling_module::inputs::NoProject;
use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::combine::{Combine, CombineMode};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::shell::Shell;
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchChange, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{
    BuiltModel, Create, ModelingTransaction, PersistentData, RenameBody, WalkCache,
};
use modeling_module::step_error::{ShellError, StepWarning, WalkError};
use modeling_module::topo::name::TopoRef;
use module::DataSection;
use occara::shape::{Shape, SurfaceType};
use uuid::Uuid;

mod common;
use common::{add, rect_sketch};

const BOX: u128 = 1;
const CUT: u128 = 10;
const SECOND_CUT: u128 = 20;
const HOLE: u128 = 30;
const SLOT: u128 = 40;
const SHELL: u128 = 90;

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn at(height: f64) -> SketchPlane {
    SketchPlane::Offset {
        base: Box::new(SketchPlane::World(Plane::XY)),
        distance: height,
    }
}

fn extrude(sketch: u128, extent: ExtrudeExtent, mode: ExtrudeMode) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: id(sketch),
        extent,
        picked_mode: Some(mode),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    })
}

/// The box of the test round, x -50 to 40, y -20 to 30 and 15 high.
fn block() -> PersistentData {
    let mut pd = PersistentData::default();
    let outline = rect_sketch(
        SketchPlane::World(Plane::XY),
        100,
        (-50.0, -20.0),
        (40.0, 30.0),
    );
    add(&mut pd, BOX, ModelingOperation::Sketch(outline));
    let extent = ExtrudeExtent::Blind { depth: 15.0 };
    add(&mut pd, BOX + 1, extrude(BOX, extent, ExtrudeMode::Add));
    pd
}

fn circle_sketch(plane: SketchPlane, base: u128, center: (f64, f64), radius: f64) -> Sketch {
    let point = SketchPoint {
        pos: Point2D::new(center.0, center.1),
        fixed: false,
    };
    let circle = SketchEntity::Circle {
        center: id(base),
        radius,
    };
    Sketch {
        points: vec![(id(base), point)],
        entities: vec![(id(base + 10), circle)],
        ..rect_sketch(plane, base, center, center)
    }
}

/// A round plate of radius 20 and 15 high.
fn disc() -> PersistentData {
    let mut pd = PersistentData::default();
    let circle = circle_sketch(SketchPlane::World(Plane::XY), 100, (0.0, 0.0), 20.0);
    add(&mut pd, BOX, ModelingOperation::Sketch(circle));
    let extent = ExtrudeExtent::Blind { depth: 15.0 };
    add(&mut pd, BOX + 1, extrude(BOX, extent, ExtrudeMode::Add));
    pd
}

fn create(pd: &mut PersistentData, n: u128, before: Option<u128>, operation: ModelingOperation) {
    pd.apply(ModelingTransaction::Create(Create {
        id: id(n),
        before: before.map(id),
        name: format!("Step {n}"),
        operation,
        part_number: None,
        folder: None,
    }));
}

/// Cuts x `from` to `to` across the whole width, `depth` deep from the top or through all, see [`cut_box`].
fn cut(pd: &mut PersistentData, base: u128, (from, to): (f64, f64), depth: Option<f64>) {
    cut_box(pd, base, (from, -40.0), (to, 40.0), depth);
}

/// Cuts from `min` to `max`, `depth` deep from the top or through all, before the Shell if there is one.
fn cut_box(
    pd: &mut PersistentData,
    base: u128,
    min: (f64, f64),
    max: (f64, f64),
    depth: Option<f64>,
) {
    let sketch = rect_sketch(at(15.0), base * 1000, min, max);
    cut_sketch(pd, base, sketch, depth);
}

/// Cuts a round hole of `radius` around `center`, `depth` deep from the top or through all, before the Shell if there is one.
fn cut_round(
    pd: &mut PersistentData,
    base: u128,
    center: (f64, f64),
    radius: f64,
    depth: Option<f64>,
) {
    let circle = circle_sketch(at(15.0), base * 1000, center, radius);
    cut_sketch(pd, base, circle, depth);
}

fn cut_sketch(pd: &mut PersistentData, base: u128, sketch: Sketch, depth: Option<f64>) {
    let before = before_shell(pd);
    create(pd, base, before, ModelingOperation::Sketch(sketch));
    let extent = depth.map_or(ExtrudeExtent::ThroughAll, |depth| ExtrudeExtent::Blind {
        depth: -depth,
    });
    create(
        pd,
        base + 1,
        before,
        extrude(base, extent, ExtrudeMode::Subtract),
    );
}

fn before_shell(pd: &PersistentData) -> Option<u128> {
    pd.steps()
        .iter()
        .any(|s| s.id == id(SHELL))
        .then_some(SHELL)
}

/// The flat faces of the model 15 above the ground, from left to right.
fn tops(built: &BuiltModel) -> Vec<TopoRef> {
    let mut tops: Vec<TopoRef> = built
        .shape
        .faces()
        .filter(|face| matches!(face.surface_type(), Some(SurfaceType::Plane { .. })))
        .filter_map(|face| {
            built
                .names
                .reference(&Shape::from_face(&face), &built.shape)
        })
        .filter(|r| (r.fingerprint.centroid[2] - 15.0).abs() < 1e-9)
        .collect();
    tops.sort_by(|a, b| a.fingerprint.centroid[0].total_cmp(&b.fingerprint.centroid[0]));
    tops
}

fn shell(pd: &mut PersistentData, faces: Vec<TopoRef>) {
    let shell = Shell {
        thickness: -3.0,
        faces,
    };
    add(pd, SHELL, ModelingOperation::Shell(shell));
}

/// `pd` with a Shell opening its whole top.
fn shelled(mut pd: PersistentData) -> PersistentData {
    let top = tops(&pd.build());
    assert_eq!(top.len(), 1);
    shell(&mut pd, top);
    pd
}

fn shell_faces(pd: &PersistentData) -> Vec<TopoRef> {
    let step = pd.steps().iter().find(|s| s.id == id(SHELL)).unwrap();
    let ModelingOperation::Shell(shell) = &step.operation else {
        panic!("the step is a Shell");
    };
    shell.faces.clone()
}

fn volumes(built: &BuiltModel) -> Vec<f64> {
    let mut volumes: Vec<f64> = built.bodies.iter().map(|b| b.shape.volume()).collect();
    volumes.sort_by(f64::total_cmp);
    volumes
}

#[track_caller]
fn assert_volumes(built: &BuiltModel, expected: &[f64]) {
    let volumes = volumes(built);
    assert_eq!(volumes.len(), expected.len(), "{volumes:?}");
    for (volume, expected) in volumes.iter().zip(expected) {
        assert!((volume - expected).abs() < 1e-3, "{volumes:?}");
    }
}

#[track_caller]
fn only_warning(built: &BuiltModel) -> StepWarning {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let [warning] = built.warnings.as_slice() else {
        panic!("one warning, got {:?}", built.warnings);
    };
    assert_eq!(warning.step, id(SHELL));
    assert_eq!(
        warning.pick_again,
        Some(WalkError::Shell(ShellError::MissingFace))
    );
    warning.clone()
}

#[track_caller]
fn assert_silent(built: &BuiltModel) {
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

/// Widens the box to the right, which changes the size of the right piece.
fn widen(pd: &mut PersistentData, to: f64) {
    for (point, y) in [(101, -20.0), (102, 30.0)] {
        pd.apply(ModelingTransaction::Edit {
            step_id: id(BOX),
            change: ModelingChange::Sketch(SketchChange::MovePoint {
                id: id(point),
                pos: Point2D::new(to, y),
            }),
        });
    }
}

#[test]
fn a_cut_through_the_open_face_warns_of_the_half_left_out() {
    let mut pd = shelled(block());
    assert_volumes(&pd.build(), &[23148.0]);
    cut(&mut pd, CUT, (5.0, 20.0), None);
    let built = pd.build();
    assert_volumes(&built, &[7608.0, 41250.0]);
    let warning = only_warning(&built);
    assert_eq!(
        warning.message,
        "An earlier step split a picked face, and its piece on Part 2 stays closed. Pick that piece to open it too."
    );
    pd.apply(warning.accept.expect("Looks right keeps the half"));
    let built = pd.build();
    assert_silent(&built);
    assert_volumes(&built, &[7608.0, 41250.0]);
    // The accepted half stays the picked one when its size changes.
    for to in [30.0, 90.0] {
        widen(&mut pd, to);
        assert_silent(&pd.build());
    }
}

#[test]
fn picking_the_other_half_opens_it_and_ends_the_warning() {
    let mut pd = shelled(block());
    cut(&mut pd, CUT, (5.0, 20.0), None);
    let mut before_shell = block();
    cut(&mut before_shell, CUT, (5.0, 20.0), None);
    let left = tops(&before_shell.build()).remove(0);
    let mut faces = shell_faces(&pd);
    faces.push(left);
    pd.apply(ModelingTransaction::Edit {
        step_id: id(SHELL),
        change: ModelingChange::Shell(modeling_module::operation::shell::ShellChange::SetFaces(
            faces,
        )),
    });
    let built = pd.build();
    assert_silent(&built);
    // 55 x 50 x 15 without a cavity of 49 x 44 x 12.
    assert_volumes(&built, &[7608.0, 41250.0 - 25872.0]);
}

#[test]
fn a_slot_through_the_open_face_opens_both_pieces() {
    let mut pd = shelled(block());
    cut(&mut pd, CUT, (5.0, 20.0), Some(8.0));
    let built = pd.build();
    // The slotted box without a cavity 12 deep that is 1 deep below the slot and its walls, whose
    // two lower edges the kernel rounds by the thickness.
    let rounded = 2.0 * 44.0 * (9.0 - 9.0 * std::f64::consts::FRAC_PI_4);
    let hollow = 61500.0 - (84.0 * 44.0 * 12.0 - 21.0 * 44.0 * 11.0) - rounded;
    assert_volumes(&built, &[hollow]);
    let warning = only_warning(&built);
    assert_eq!(
        warning.message,
        "An earlier step split a picked face, so its 2 pieces are open. Check them."
    );
    pd.apply(warning.accept.expect("Looks right keeps both pieces"));
    assert_eq!(shell_faces(&pd).len(), 2);
    let built = pd.build();
    assert_silent(&built);
    assert_volumes(&built, &[hollow]);
    widen(&mut pd, 30.0);
    assert_silent(&pd.build());
}

#[test]
fn a_slot_near_the_end_warns_of_the_strip_left_closed() {
    let mut pd = shelled(block());
    cut(&mut pd, CUT, (30.0, 32.0), Some(8.0));
    let built = pd.build();
    let volume = built.shape.volume();
    let warning = only_warning(&built);
    assert_eq!(
        warning.message,
        "An earlier step split a picked face, and its other piece stays closed. Pick that piece to open it too."
    );
    pd.apply(warning.accept.expect("Looks right keeps the piece"));
    let built = pd.build();
    assert_silent(&built);
    assert!((built.shape.volume() - volume).abs() < 1e-6);
}

#[test]
fn a_half_picked_after_the_cut_never_warns() {
    for (depth, pick) in [(None, 0), (None, 1), (Some(8.0), 0), (Some(8.0), 1)] {
        let mut pd = block();
        cut(&mut pd, CUT, (5.0, 20.0), depth);
        let top = tops(&pd.build()).remove(pick);
        shell(&mut pd, vec![top]);
        assert_silent(&pd.build());
        for to in [30.0, 60.0] {
            widen(&mut pd, to);
            assert_silent(&pd.build());
        }
    }
}

#[test]
fn two_cuts_name_both_parts_left_out() {
    let mut pd = shelled(block());
    cut(&mut pd, CUT, (5.0, 20.0), None);
    cut(&mut pd, SECOND_CUT, (-30.0, -20.0), None);
    let warning = only_warning(&pd.build());
    assert_eq!(
        warning.message,
        "An earlier step split a picked face, and its pieces on Part 2 and Part 3 stay closed. Pick those pieces to open them too."
    );
    pd.apply(warning.accept.expect("Looks right keeps the piece"));
    assert_silent(&pd.build());
}

#[test]
fn a_second_cut_names_only_the_piece_of_the_picked_half() {
    let mut pd = block();
    cut(&mut pd, CUT, (5.0, 20.0), None);
    let right = tops(&pd.build()).remove(1);
    shell(&mut pd, vec![right]);
    cut(&mut pd, SECOND_CUT, (28.0, 30.0), None);
    let warning = only_warning(&pd.build());
    assert!(
        warning.message.contains("its piece on Part 3"),
        "{warning:?}"
    );
}

#[test]
fn a_disc_cut_in_two_warns_although_both_halves_touch_its_one_wall() {
    for depth in [None, Some(8.0)] {
        let mut pd = shelled(disc());
        cut(&mut pd, CUT, (-1.0, 3.0), depth);
        let warning = only_warning(&pd.build());
        pd.apply(warning.accept.expect("Looks right keeps the picks"));
        assert_silent(&pd.build());
    }
}

#[test]
fn the_warning_follows_the_name_of_the_part() {
    let mut pd = shelled(block());
    cut(&mut pd, CUT, (5.0, 20.0), None);
    let cache = WalkCache::default();
    let built = pd.build_cached(&NoProject, &cache.walk());
    let left: BodyId = built
        .bodies
        .iter()
        .find(|b| b.default_name() == "Part 2")
        .expect("the left half is a new part")
        .id
        .clone();
    pd.apply(ModelingTransaction::RenameBody(RenameBody {
        id: left,
        new_name: "Lid".into(),
    }));
    let warning = only_warning(&pd.build_cached(&NoProject, &cache.walk()));
    assert!(
        warning.message.contains("its piece on Lid stays closed"),
        "{warning:?}"
    );
}

/// A slot 8 deep from the front edge to the right edge of the block, which leaves its front right corner standing.
fn corner_slot(pd: &mut PersistentData) {
    let corners = [
        (20.0, -30.0),
        (24.0, -30.0),
        (24.0, -4.0),
        (50.0, -4.0),
        (50.0, 0.0),
        (20.0, 0.0),
    ];
    let base = SLOT * 1000;
    let slot = Sketch {
        points: (0..)
            .zip(corners)
            .map(|(i, (x, y))| {
                let pos = Point2D::new(x, y);
                (id(base + i), SketchPoint { pos, fixed: false })
            })
            .collect(),
        entities: (0..6)
            .map(|i| {
                let line = SketchEntity::Line {
                    start: id(base + i),
                    end: id(base + (i + 1) % 6),
                };
                (id(base + 10 + i), line)
            })
            .collect(),
        ..rect_sketch(at(15.0), base, (0.0, 0.0), (0.0, 0.0))
    };
    cut_sketch(pd, SLOT, slot, Some(8.0));
}

const OTHER_PIECE: &str = "An earlier step split a picked face, and its other piece stays closed. Pick that piece to open it too.";

#[test]
fn a_hole_the_kept_piece_touches_does_not_hide_the_piece_left_closed() {
    let mut pd = block();
    cut_round(&mut pd, HOLE, (-20.0, 5.0), 5.0, None);
    let mut pd = shelled(pd);
    corner_slot(&mut pd);
    let warning = only_warning(&pd.build());
    assert_eq!(warning.message, OTHER_PIECE);
    pd.apply(warning.accept.expect("Looks right keeps the piece"));
    assert_silent(&pd.build());
}

/// Breaks every edge around the top of the model by 2.
fn chamfer_rim(pd: &mut PersistentData) {
    let built = pd.build();
    let rim: Vec<TopoRef> = built
        .shape
        .edges()
        .filter_map(|edge| {
            built
                .names
                .reference(&Shape::from_edge(&edge), &built.shape)
        })
        .filter(|r| (r.fingerprint.centroid[2] - 15.0).abs() < 1e-9)
        .collect();
    let chamfer = Chamfer {
        distance: 2.0,
        target: ChamferTarget::Edges(rim),
    };
    add(pd, HOLE, ModelingOperation::Chamfer(chamfer));
}

#[test]
fn a_chamfer_around_the_whole_face_does_not_hide_the_piece_left_closed() {
    let mut pd = block();
    chamfer_rim(&mut pd);
    let mut pd = shelled(pd);
    corner_slot(&mut pd);
    let warning = only_warning(&pd.build());
    assert_eq!(warning.message, OTHER_PIECE);
    pd.apply(warning.accept.expect("Looks right keeps the piece"));
    assert_silent(&pd.build());
}

#[test]
fn a_chamfered_disc_cut_in_two_warns() {
    for depth in [None, Some(8.0)] {
        let mut pd = disc();
        chamfer_rim(&mut pd);
        let mut pd = shelled(pd);
        cut(&mut pd, CUT, (-1.0, 3.0), depth);
        let warning = only_warning(&pd.build());
        pd.apply(warning.accept.expect("Looks right keeps the picks"));
        assert_silent(&pd.build());
    }
}

/// Subtracts a bar across the block at x 5 to 20 with a Combine before the Shell, `depth` deep.
fn combine_cut(pd: &mut PersistentData, depth: f64) {
    let before = before_shell(pd);
    let bar = rect_sketch(at(20.0), SLOT * 1000, (5.0, -40.0), (20.0, 40.0));
    create(pd, SLOT, before, ModelingOperation::Sketch(bar));
    let extent = ExtrudeExtent::Blind {
        depth: -5.0 - depth,
    };
    let bar = extrude(SLOT, extent, ExtrudeMode::NewBody);
    create(pd, SLOT + 1, before, bar);
    let bodies = pd.build().bodies;
    let made_by = |step: u128| {
        let body = bodies.iter().find(|b| b.id.step == id(step));
        body.expect("the step made a body").id.clone()
    };
    let combine = Combine {
        mode: CombineMode::Cut,
        target: Some(made_by(BOX + 1)),
        tools: vec![made_by(SLOT + 1)],
        keep_tools: false,
    };
    create(pd, SLOT + 2, before, ModelingOperation::Combine(combine));
}

#[test]
fn a_combine_that_splits_the_face_warns_of_the_piece_left_out() {
    // The bar the Combine subtracts was Part 2. The hole lies in the piece the Shell keeps or in the other.
    for hole in [-30.0, 30.0] {
        for (depth, message) in [
            (20.0, "its piece on Part 3 stays closed"),
            (8.0, "An earlier step split a picked face"),
        ] {
            let mut pd = block();
            cut_round(&mut pd, HOLE, (hole, 5.0), 3.0, None);
            let mut pd = shelled(pd);
            combine_cut(&mut pd, depth);
            let warning = only_warning(&pd.build());
            assert!(warning.message.contains(message), "{warning:?}");
            pd.apply(warning.accept.expect("Looks right keeps the picks"));
            assert_silent(&pd.build());
        }
    }
}

#[test]
fn a_piece_beside_a_round_pocket_stays_picked_when_the_block_narrows() {
    let mut pd = block();
    cut_round(&mut pd, SLOT, (-5.0, 5.0), 30.0, Some(8.0));
    let top = tops(&pd.build()).remove(1);
    shell(&mut pd, vec![top]);
    assert_silent(&pd.build());
    widen(&mut pd, 32.0);
    let built = pd.build();
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}

#[test]
fn a_cut_through_the_picked_half_does_not_name_the_other_half() {
    let mut pd = block();
    cut(&mut pd, CUT, (-40.0, -30.0), None);
    let right = tops(&pd.build()).remove(1);
    shell(&mut pd, vec![right]);
    cut(&mut pd, SECOND_CUT, (0.0, 10.0), None);
    let warning = only_warning(&pd.build());
    assert!(
        warning.message.contains("its piece on Part 3"),
        "{warning:?}"
    );
}

#[test]
fn a_shell_that_fails_does_not_say_its_pieces_are_open() {
    let mut pd = shelled(block());
    cut(&mut pd, CUT, (5.0, 36.0), Some(8.0));
    let built = pd.build();
    assert!(!built.errors.is_empty());
    assert!(built.warnings.is_empty(), "{:?}", built.warnings);
}
