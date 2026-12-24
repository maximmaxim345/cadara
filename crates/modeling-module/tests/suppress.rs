use modeling_module::operation::chamfer::{Chamfer, ChamferTarget};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, RegionSelection};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{ModelingTransaction, PersistentData};
use modeling_module::session_data::StepDraft;
use modeling_module::session_data::{Draft, DraftOrigin, Rollback, SessionData};
use modeling_module::topo::name::{
    CurveFragmentKey, FragmentStart, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use module::DataSection;
use uuid::Uuid;

mod common;
use common::{add, cube};

const SKETCH: u128 = 1;
const EXTRUDE: u128 = 2;
const CHAMFER: u128 = 3;

fn suppress(pd: &mut PersistentData, step: u128, suppressed: bool) {
    pd.apply(ModelingTransaction::Suppress {
        step_id: Uuid::from_u128(step),
        suppressed,
    });
}

/// A unit cube with a chamfer on the vertical edge at (1, 0).
fn chamfered_cube() -> PersistentData {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, SKETCH);
    let spine = TopoName {
        step: Uuid::from_u128(EXTRUDE),
        kind: SubshapeKind::Edge,
        tag: NameTag::ExtrudeSpineEdge {
            incident: [110, 111].map(|line| CurveFragmentKey {
                entity: Uuid::from_u128(line),
                start: FragmentStart::Own,
            }),
        },
        parents: vec![],
    };
    let fingerprint = pd.build().names.resolve(&spine)[0].fingerprint;
    add(
        &mut pd,
        CHAMFER,
        ModelingOperation::Chamfer(Chamfer {
            distance: 0.1,
            target: ChamferTarget::Edges(vec![TopoRef {
                name: spine,
                selector: RefSelector::Single,
                fingerprint,
                adjacency: vec![],
            }]),
        }),
    );
    pd
}

#[test]
fn users_of_a_suppressed_step_fail_and_recover_on_unsuppress() {
    let mut pd = chamfered_cube();
    let intact = pd.build();
    assert!(intact.errors.is_empty(), "{:?}", intact.errors);

    suppress(&mut pd, EXTRUDE, true);
    let suppressed = pd.build();
    assert_eq!(
        suppressed
            .errors
            .iter()
            .map(|e| (e.step, e.to_string()))
            .collect::<Vec<_>>(),
        vec![(Uuid::from_u128(CHAMFER), "Step 2 is suppressed.".into())],
        "the chamfer loses its edge as after a delete of the extrude"
    );

    suppress(&mut pd, EXTRUDE, false);
    let restored = pd.build();
    assert!(restored.errors.is_empty(), "{:?}", restored.errors);
}

#[test]
fn rollback_after_a_suppressed_step_stops_there() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, SKETCH);
    cube(&mut pd, 2.0, 3);
    suppress(&mut pd, EXTRUDE, true);
    let built = pd.build_until(Rollback::After(Uuid::from_u128(EXTRUDE)));
    assert!(
        built.shape.faces().next().is_none(),
        "the second cube lies past the bar"
    );
}

#[test]
fn draft_of_a_suppressed_step_previews_it() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, SKETCH);
    suppress(&mut pd, EXTRUDE, true);
    let step = pd.steps()[1].clone();
    let session = SessionData {
        draft: Some(Draft {
            item: step,
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let preview = pd
        .build_session(&session)
        .preview
        .expect("the session previews its draft");
    assert!(!preview.added.is_empty(), "the edited step builds");
}

#[test]
fn sketch_used_only_by_suppressed_steps_shows() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, SKETCH);
    let sketch = Uuid::from_u128(SKETCH);
    assert!(SessionData::default().step_hidden(pd.steps(), sketch));
    suppress(&mut pd, EXTRUDE, true);
    assert!(!SessionData::default().step_hidden(pd.steps(), sketch));
}

#[test]
fn only_a_new_extrude_leaves_a_suppressed_body_out_of_its_mode() {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, SKETCH);
    add(
        &mut pd,
        3,
        ModelingOperation::Extrude(Extrude {
            sketch_id: Uuid::from_u128(SKETCH),
            extent: ExtrudeExtent::Blind { depth: -0.5 },
            picked_mode: None,
            owns_faces: false,
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            taper: 0.0,
        }),
    );
    suppress(&mut pd, EXTRUDE, true);
    let draft = |origin| Draft {
        item: pd.steps()[2].clone(),
        origin,
        preview: true,
        history: vec![],
        redo: vec![],
    };
    assert!(
        draft(DraftOrigin::Edit { edits: vec![] }).body_before(pd.steps()),
        "an edited cut keeps cutting once its body comes back"
    );
    let mut new = draft(DraftOrigin::New(None));
    new.item.id = Uuid::from_u128(4);
    assert!(!new.body_before(pd.steps()));
}
