use modeling_module::operation::extrude::{ExtrudeChange, ExtrudeExtent};
use modeling_module::operation::reference_image::{
    MovedImage, ReferenceImage, ReferenceImageChange,
};
use modeling_module::operation::sketch::{Plane, PlaneFrame, SketchPlane};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::session_data::{
    Draft, DraftOrigin, Rollback, SessionChange, SessionData, StepDraft,
};
use modeling_module::topo::name::{
    CapSide, CurveFragmentKey, Fingerprint, FragmentStart, GeometryKey, NameTag, RefSelector,
    RegionKey, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use nalgebra::Point3;
use uuid::Uuid;

mod common;
use common::{add, cube};

const IMAGE: u128 = 900;

fn image(plane: SketchPlane) -> ReferenceImage {
    ReferenceImage {
        image: project::AttachmentId::of(b"image"),
        pixels: [400, 200],
        plane,
        center: [0.0, 0.0],
        rotation_deg: 0.0,
        width: 2.0,
        flipped: false,
        opacity: 50.0,
    }
}

fn corners(pd: &PersistentData) -> [Point3<f64>; 4] {
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    let (step, placed) = built.images.first().expect("the image step walked");
    assert_eq!(*step, Uuid::from_u128(IMAGE));
    placed.corners
}

fn assert_near(actual: Point3<f64>, expected: [f64; 3]) {
    assert!(
        (actual - Point3::from(expected)).norm() < 1e-9,
        "{actual:?} != {expected:?}"
    );
}

#[test]
fn placement_turns_and_mirrors_the_image_in_its_plane() {
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        IMAGE,
        ModelingOperation::ReferenceImage(ReferenceImage {
            center: [5.0, 0.0],
            rotation_deg: 90.0,
            flipped: true,
            ..image(SketchPlane::World(Plane::XY).with_offset(3.0))
        }),
    );
    // A quarter turn runs the 2 x 1 image's width along Y, the flip puts its left edge at +Y.
    let [bottom_left, bottom_right, top_right, top_left] = corners(&pd);
    assert_near(bottom_left, [5.5, 1.0, 3.0]);
    assert_near(bottom_right, [5.5, -1.0, 3.0]);
    assert_near(top_right, [4.5, -1.0, 3.0]);
    assert_near(top_left, [4.5, 1.0, 3.0]);
}

#[test]
fn pixels_of_the_file_lie_where_the_image_shows_them() {
    let mut turned = ReferenceImage {
        center: [5.0, 0.0],
        rotation_deg: 90.0,
        flipped: true,
        ..image(SketchPlane::World(Plane::XY))
    };
    let near = |at: [f64; 2], wanted: [f64; 2]| {
        assert!(
            (at[0] - wanted[0]).abs() < 1e-9 && (at[1] - wanted[1]).abs() < 1e-9,
            "{at:?}"
        );
    };
    // The corners of the test above, from the top left one of the file.
    near(turned.at_pixel([0.0, 0.0]), [4.5, 1.0]);
    near(turned.at_pixel([400.0, 0.0]), [4.5, -1.0]);
    near(turned.at_pixel([0.0, 200.0]), [5.5, 1.0]);
    near(turned.at_pixel([200.0, 100.0]), [5.0, 0.0]);

    let kept = turned.at_pixel([30.0, 40.0]);
    turned.scale_about(kept, 2.5);
    near(turned.at_pixel([30.0, 40.0]), kept);
    assert!((turned.width - 5.0).abs() < 1e-12);
}

#[test]
fn image_on_a_face_follows_the_face() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    let mut boundary: Vec<CurveFragmentKey> = (0..4u128)
        .map(|i| CurveFragmentKey {
            entity: Uuid::from_u128(110 + i),
            start: FragmentStart::Own,
        })
        .collect();
    boundary.sort_unstable();
    let top = TopoRef {
        name: TopoName {
            step: Uuid::from_u128(2),
            kind: SubshapeKind::Face,
            tag: NameTag::ExtrudeCap {
                region: RegionKey {
                    sketch: Uuid::from_u128(1),
                    boundary,
                    ordinal: 0,
                },
                side: CapSide::End,
            },
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.5, 0.5, 1.0],
            size: 1.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![],
    };
    add(
        &mut pd,
        IMAGE,
        ModelingOperation::ReferenceImage(image(SketchPlane::Face {
            reference: Box::new(top),
            frame_hint: PlaneFrame::new([0.5, 0.5, 1.0], [1.0, 0.0, 0.0]),
        })),
    );
    assert_near(corners(&pd)[0], [-0.5, 0.0, 1.0]);
    pd.apply(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(2),
        change: ModelingChange::Extrude(ExtrudeChange::SetExtent(ExtrudeExtent::Blind {
            depth: 3.0,
        })),
    });
    assert_near(corners(&pd)[0], [-0.5, 0.0, 3.0]);
}

/// What an edit draft of `step` with `changes` writes.
fn written(pd: &PersistentData, id: u128, changes: &[ModelingChange]) -> Vec<ModelingChange> {
    let step_id = Uuid::from_u128(id);
    let steps = pd.steps();
    let committed = steps.iter().find(|step| step.id == step_id).unwrap();
    let mut session = SessionData::default();
    session.apply(SessionChange::OpenDraft(Draft {
        item: committed.clone(),
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    for change in changes {
        let change = change.clone();
        let edit = ModelingTransaction::Edit { step_id, change };
        session.apply(SessionChange::EditDraft(edit));
    }
    let draft = session.draft.expect("the draft is open");
    let (transactions, _) = draft.accept(Some(committed), None, Rollback::End);
    let changes = transactions.into_iter().map(|edit| match edit {
        ModelingTransaction::Edit { change, .. } => change,
        other => panic!("only edits are written, not {other:?}"),
    });
    changes.collect()
}

#[test]
fn an_image_writes_only_the_numbers_that_moved() {
    let from = ReferenceImage {
        center: [1.0, 2.0],
        rotation_deg: 15.0,
        ..image(SketchPlane::default())
    };
    let mut pd = PersistentData::default();
    add(
        &mut pd,
        IMAGE,
        ModelingOperation::ReferenceImage(from.clone()),
    );
    let moves = |x, y, rotation_deg| {
        ModelingChange::ReferenceImage(ReferenceImageChange::MoveNumbers(MovedImage {
            center: [x, y],
            rotation_deg,
        }))
    };
    let x = |x| moves(Some(x), None, None);
    let y = moves(None, Some(9.0), None);
    let turn = moves(None, None, Some(30.0));
    let edits = [x(4.0), turn.clone(), x(5.0), y.clone()];
    assert_eq!(written(&pd, IMAGE, &edits), [turn, x(5.0), y.clone()]);
    let back = [x(4.0), y.clone(), x(1.0)];
    assert_eq!(written(&pd, IMAGE, &back), std::slice::from_ref(&y));

    let mut to = from.clone();
    to.center[1] = 9.0;
    to.center[0] += 1e-12;
    let changes = from.changes_to(&to).into_iter();
    let changes: Vec<_> = changes.map(ModelingChange::ReferenceImage).collect();
    assert_eq!(changes, [y]);
}
