use modeling_module::expression::{Expression, Parameter, Units};
use modeling_module::number::{Input, Number};
use modeling_module::operation::chamfer::{Chamfer, ChamferChange, SecondSize, Uneven};
use modeling_module::operation::coil::{Coil, CoilChange, CoilSection, CoilSize};
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode};
use modeling_module::operation::fillet::{Fillet, FilletChange};
use modeling_module::operation::hole::{Drill, Hole, HoleChange};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::sketch::{
    DimensionPlacement, DistanceAxis, Plane, Point2D, Sketch, SketchChange, SketchConstraint,
    SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::{ModelingChange, ModelingOperation, Operation};
use modeling_module::persistent_data::{Create, ModelingTransaction, PersistentData, Step};
use modeling_module::session_data::{
    DeletedStep, Draft, DraftOrigin, Rollback, SessionChange, SessionData, StepDraft,
};
use modeling_module::topo::name::{
    Fingerprint, GeometryKey, NameTag, RefSelector, SubshapeKind, TopoName, TopoRef,
};
use modeling_module::ModelingModule;
use module::DataSection;
use uuid::Uuid;

struct Fixture {
    reg: project::ModuleRegistry,
    project: project::Project,
    data: project::DataId,
}

impl Fixture {
    /// A project holding one committed sketch step.
    fn new() -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        let mut project = project::Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let data = view
            .create_document::<ModelingModule>(&mut cb, "/doc".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        let mut fixture = Self { reg, project, data };
        fixture.commit(|data, cb| {
            data.apply_persistent(
                ModelingTransaction::Create(Create {
                    id: Uuid::from_u128(1),
                    before: None,
                    name: "Sketch 1".into(),
                    operation: ModelingOperation::Sketch(Sketch::default()),
                    part_number: None,
                    joins_touching: true,
                    folder: None,
                }),
                cb,
            );
        });
        fixture
    }

    fn commit(
        &mut self,
        record: impl FnOnce(&project::DataView<ModelingModule>, &mut project::ChangeBuilder),
    ) {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let mut cb = project::ChangeBuilder::from(&data);
        record(&data, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
    }

    fn session(&mut self, change: SessionChange) {
        self.commit(|data, cb| data.apply_session(change, cb));
    }

    fn steps(&self) -> Vec<Step> {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        data.persistent.steps().to_vec()
    }

    fn draft(&self) -> Option<Draft> {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        data.session_data.draft.clone()
    }

    fn edit_radius(&mut self, id: Uuid, radius: f64) {
        self.session(SessionChange::EditDraft(ModelingTransaction::Edit {
            step_id: id,
            change: ModelingChange::Fillet(FilletChange::SetRadius(radius)),
        }));
    }

    fn accept(&mut self) {
        let draft = self.draft().unwrap();
        let committed = self.steps().into_iter().find(|s| s.id == draft.item.id);
        let (transactions, session) = draft.accept(committed.as_ref(), None, Rollback::End);
        self.commit(|data, cb| {
            for tx in transactions {
                data.apply_persistent(tx, cb);
            }
            for change in session {
                data.apply_session(change, cb);
            }
        });
    }
}

fn new_fillet_draft(id: Uuid) -> Draft {
    Draft {
        item: Step {
            id,
            name: "Fillet 1".into(),
            operation: ModelingOperation::Fillet(Fillet::default()),
            part_number: None,
            expressions: vec![],
            suppressed: false,
            merged: false,
            joins_touching: true,
            piece_marks: vec![],
        },
        origin: DraftOrigin::New(None),
        preview: true,
        history: vec![],
        redo: vec![],
    }
}

#[test]
fn cancelled_draft_leaves_history_untouched() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    let log_len = f.project.log_len();
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.edit_radius(id, 2.0);
    f.edit_radius(id, 3.0);
    f.session(SessionChange::CloseDraft);
    assert_eq!(f.steps().len(), 1);
    assert_eq!(f.project.log_len(), log_len, "a draft never writes the log");

    f.project.undo();
    assert!(
        f.steps().is_empty(),
        "undo after cancel removes the step before the draft"
    );
}

#[test]
fn accepted_draft_is_one_undo_entry() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.edit_radius(id, 2.0);
    f.edit_radius(id, 3.0);
    f.accept();
    let fillet = |radius| {
        ModelingOperation::Fillet(Fillet {
            radius,
            ..Fillet::default()
        })
    };
    assert_eq!(f.steps()[1].operation, fillet(3.0));

    let committed = f.steps()[1].clone();
    f.session(SessionChange::OpenDraft(Draft {
        item: committed,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    f.edit_radius(id, 4.0);
    f.edit_radius(id, 5.0);
    f.accept();
    assert_eq!(f.steps()[1].operation, fillet(5.0));

    f.project.undo();
    assert_eq!(
        f.steps()[1].operation,
        fillet(3.0),
        "one undo reverts the whole edit"
    );
    f.project.undo();
    assert_eq!(f.steps().len(), 1, "one undo removes the created step");
}

fn unit_square() -> Sketch {
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];
    Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (10..)
            .zip(corners)
            .map(|(id, (x, y))| {
                (
                    Uuid::from_u128(id),
                    SketchPoint {
                        pos: Point2D::new(x, y),
                        fixed: false,
                    },
                )
            })
            .collect(),
        entities: (0..4u128)
            .map(|i| {
                (
                    Uuid::from_u128(20 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(10 + i),
                        end: Uuid::from_u128(10 + (i + 1) % 4),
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

fn extrude(depth: f64) -> ModelingOperation {
    ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(1),
        extent: ExtrudeExtent::Blind { depth },
        ..Extrude::default()
    })
}

#[test]
fn session_build_walks_up_to_the_draft() {
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (1, ModelingOperation::Sketch(unit_square())),
        (2, extrude(1.0)),
        (3, extrude(4.0)),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: String::new(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let mut edit = SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(2),
                name: String::new(),
                operation: extrude(2.0),
                part_number: None,
                expressions: vec![],
                suppressed: false,
                merged: false,
                joins_touching: true,
                piece_marks: vec![],
            },
            origin: DraftOrigin::Edit { edits: vec![] },
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let built = pd.build_session(&edit);
    let added: f64 = built
        .preview
        .expect("the session previews its draft")
        .added
        .iter()
        .map(occara::shape::Shape::volume)
        .sum();
    assert!(
        (added - 2.0).abs() < 1e-6,
        "edit draft replaces its step and later steps are not built, got {added}"
    );
    assert!(
        built.shape.volume().abs() < 1e-6,
        "a previewed draft's material stays out of the shape"
    );

    edit.draft.as_mut().unwrap().preview = false;
    let mass = pd.build_session(&edit).shape.volume();
    assert!(
        mass.abs() < 1e-6,
        "a draft outside the preview stops the walk before it, got {mass}"
    );
}

#[test]
fn a_previewed_cut_shows_the_material_it_removes() {
    let mut pd = PersistentData::default();
    for (id, operation) in [
        (1, ModelingOperation::Sketch(unit_square())),
        (2, extrude(1.0)),
    ] {
        pd.apply(ModelingTransaction::Create(Create {
            id: Uuid::from_u128(id),
            before: None,
            name: String::new(),
            operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }));
    }
    let session = SessionData {
        draft: Some(Draft {
            item: Step {
                id: Uuid::from_u128(3),
                name: String::new(),
                operation: ModelingOperation::Extrude(Extrude {
                    sketch_id: Uuid::from_u128(1),
                    extent: ExtrudeExtent::Symmetric { depth: 1.0 },
                    picked_mode: Some(ExtrudeMode::Subtract),
                    ..Extrude::default()
                }),
                part_number: None,
                expressions: vec![],
                suppressed: false,
                merged: false,
                joins_touching: true,
                piece_marks: vec![],
            },
            origin: DraftOrigin::New(None),
            preview: true,
            history: vec![],
            redo: vec![],
        }),
        ..SessionData::default()
    };
    let built = pd.build_session(&session);
    let removed: f64 = built
        .preview
        .expect("the session previews its draft")
        .removed
        .iter()
        .map(occara::shape::Shape::volume)
        .sum();
    assert!(
        (removed - 0.5).abs() < 1e-6,
        "only the cut half of the tool overlaps the body, got {removed}"
    );
    assert!((built.shape.volume() - 0.5).abs() < 1e-6);
}

#[test]
fn changes_to_reproduce_every_changed_field() {
    use modeling_module::operation::extrude::{ExtrudeMode, RegionSelection};
    use modeling_module::operation::hole::HoleKind;
    use modeling_module::operation::loft::Loft;
    use modeling_module::operation::move_body::MoveBody;
    use modeling_module::operation::revolve::{Revolve, RevolveExtent};
    use modeling_module::operation::sweep::{
        CurveChain, PartLength, PathCurve, PathEnd, RoundProfile, Sweep, SweepGuide,
        SweepOrientation, SweepPart,
    };
    use modeling_module::placement::Placement;
    let pairs = [
        (
            extrude(1.0),
            ModelingOperation::Extrude(Extrude {
                sketch_id: Uuid::from_u128(7),
                extent: ExtrudeExtent::ThroughAll,
                picked_mode: Some(ExtrudeMode::Subtract),
                owns_faces: false,
                regions: RegionSelection::Regions(vec![]),
                faces: vec![TopoRef {
                    name: TopoName {
                        step: Uuid::from_u128(8),
                        kind: SubshapeKind::Face,
                        tag: NameTag::FaceAmong { index: 0 },
                        parents: vec![],
                    },
                    selector: RefSelector::Single,
                    fingerprint: Fingerprint {
                        centroid: [0.0; 3],
                        size: 1.0,
                        geometry: GeometryKey::Unknown,
                    },
                    adjacency: vec![],
                }],
                faces_oriented: true,
                ends_on_plane: true,
                taper: 0.0,
            }),
        ),
        (
            ModelingOperation::Hole(Hole::default()),
            ModelingOperation::Hole(Hole {
                plane: SketchPlane::World(Plane::YZ),
                centers: vec![Point2D::new(1.0, 2.0)],
                kind: HoleKind::Simple { diameter: 3.0 },
                extent: ExtrudeExtent::Blind { depth: 4.0 },
                points: None,
                references: Vec::new(),
                drill: None,
                ..Hole::default()
            }),
        ),
        (
            ModelingOperation::Revolve(Revolve::default()),
            ModelingOperation::Revolve(Revolve {
                sketch_id: Uuid::from_u128(7),
                axis: Some(modeling_module::operation::pattern::Axis::world(
                    WorldAxis::Z,
                )),
                angle: 1.0,
                mode: ExtrudeMode::NewBody,
                owns_faces: false,
                regions: RegionSelection::Regions(vec![]),
                extent: RevolveExtent::OneSide,
            }),
        ),
        (
            ModelingOperation::Sweep(Sweep::default()),
            ModelingOperation::Sweep(Sweep {
                profile_sketch: Uuid::from_u128(7),
                regions: RegionSelection::Regions(vec![]),
                path_sketch: Uuid::from_u128(8),
                path: vec![Uuid::from_u128(9)],
                chain: false,
                mode: ExtrudeMode::Subtract,
                start_on_profile: true,
                orientation: SweepOrientation::Parallel,
                twist: 0.5,
                taper: 0.25,
                guide: Some(SweepGuide {
                    rail: CurveChain {
                        sketch: Uuid::from_u128(8),
                        curves: vec![Uuid::from_u128(10)],
                    },
                    scale: true,
                    scales_from_profile: true,
                }),
                along: vec![PathCurve::Sketch {
                    sketch: Uuid::from_u128(8),
                    curve: Uuid::from_u128(11),
                }],
                round: Some(RoundProfile {
                    diameter: 6.0,
                    wall: Some(1.5),
                }),
                part: Some(SweepPart {
                    length: PartLength::Share(40.0),
                    flipped: true,
                    start: Some(PathEnd {
                        curve: Uuid::from_u128(11),
                        last: true,
                    }),
                }),
            }),
        ),
        (
            ModelingOperation::Loft(Loft::default()),
            ModelingOperation::Loft(Loft {
                sections: vec![Uuid::from_u128(7), Uuid::from_u128(8)],
                mode: ExtrudeMode::NewBody,
                owns_faces: false,
                centerline: CurveChain {
                    sketch: Uuid::from_u128(9),
                    curves: vec![Uuid::from_u128(10)],
                },
                points: Vec::new(),
                closed: true,
                follows_turns: true,
                ..Loft::default()
            }),
        ),
        (
            ModelingOperation::Move(MoveBody::default()),
            ModelingOperation::Move(MoveBody {
                body: Some(modeling_module::body::BodyId {
                    step: Uuid::from_u128(7),
                    seed: None,
                    index: 0,
                }),
                pivot: [1.0, 2.0, 3.0],
                placement: Placement {
                    translation: [4.0, 0.0, 0.0],
                    rotation_deg: [0.0, 0.0, 45.0],
                },
                align: None,
            }),
        ),
    ];
    for (mut from, to) in pairs {
        for change in from.changes_to(&to) {
            from.apply_change(change);
        }
        assert_eq!(from, to);
    }
}

#[test]
fn undo_in_draft_drops_the_last_batch_from_the_accept() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(1);
    let committed = f.steps()[0].clone();
    f.session(SessionChange::OpenDraft(Draft {
        item: committed,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    let add_point = |n: u128| {
        SessionChange::EditDraft(ModelingTransaction::Edit {
            step_id: id,
            change: ModelingChange::Sketch(SketchChange::AddPoint {
                id: Uuid::from_u128(n),
                point: SketchPoint {
                    pos: Point2D::new(0.0, 0.0),
                    fixed: false,
                },
            }),
        })
    };
    f.session(SessionChange::CheckpointDraft);
    f.session(add_point(10));
    f.session(add_point(11));
    f.session(SessionChange::CheckpointDraft);
    f.session(add_point(12));
    f.session(SessionChange::UndoDraft);
    f.accept();
    let ModelingOperation::Sketch(sketch) = &f.steps()[0].operation else {
        panic!("step 1 is the fixture sketch");
    };
    let ids: Vec<Uuid> = sketch.points.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [Uuid::from_u128(10), Uuid::from_u128(11)]);
}

fn add_point(n: u128) -> SessionChange {
    SessionChange::EditDraft(ModelingTransaction::Edit {
        step_id: Uuid::from_u128(1),
        change: ModelingChange::Sketch(SketchChange::AddPoint {
            id: Uuid::from_u128(n),
            point: SketchPoint {
                pos: Point2D::new(0.0, 0.0),
                fixed: false,
            },
        }),
    })
}

/// Point ids of the accepted fixture sketch after adding `points` one undo step each, then `then`.
fn accepted_points(points: &[u128], then: &[SessionChange]) -> Vec<Uuid> {
    let mut f = Fixture::new();
    let committed = f.steps()[0].clone();
    f.session(SessionChange::OpenDraft(Draft {
        item: committed,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    for n in points {
        f.session(SessionChange::CheckpointDraft);
        f.session(add_point(*n));
    }
    for change in then {
        f.session(change.clone());
    }
    f.accept();
    let ModelingOperation::Sketch(sketch) = &f.steps()[0].operation else {
        panic!("step 1 is the fixture sketch");
    };
    sketch.points.iter().map(|(id, _)| *id).collect()
}

#[test]
fn undo_in_draft_puts_a_dragged_dimension_back() {
    let mut f = Fixture::new();
    let committed = f.steps()[0].clone();
    f.session(SessionChange::OpenDraft(Draft {
        item: committed,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    let edit = |change| {
        SessionChange::EditDraft(ModelingTransaction::Edit {
            step_id: Uuid::from_u128(1),
            change: ModelingChange::Sketch(change),
        })
    };
    let dimension = Uuid::from_u128(20);
    let place = |along| {
        edit(SketchChange::PlaceDimension {
            id: dimension,
            at: DimensionPlacement {
                along: Some(along),
                across: 1.0,
            },
        })
    };
    f.session(SessionChange::CheckpointDraft);
    f.session(add_point(10));
    f.session(add_point(11));
    f.session(edit(SketchChange::AddConstraint {
        id: dimension,
        constraint: SketchConstraint::Distance {
            a: Uuid::from_u128(10),
            b: Uuid::from_u128(11),
            value: 0.0,
            axis: DistanceAxis::Aligned,
        },
    }));
    for along in [2.0, 5.0] {
        f.session(SessionChange::CheckpointDraft);
        f.session(place(along));
    }
    f.session(SessionChange::UndoDraft);
    f.accept();
    let ModelingOperation::Sketch(sketch) = &f.steps()[0].operation else {
        panic!("step 1 is the fixture sketch");
    };
    assert_eq!(sketch.dimension_label(dimension).unwrap().along, Some(2.0));
}

#[test]
fn redo_in_draft_brings_back_the_undone_batch() {
    let points = accepted_points(
        &[10, 11],
        &[SessionChange::UndoDraft, SessionChange::RedoDraft],
    );
    assert_eq!(points, [Uuid::from_u128(10), Uuid::from_u128(11)]);
}

#[test]
fn an_edit_after_undo_in_draft_drops_the_redo() {
    let points = accepted_points(
        &[10, 11],
        &[
            SessionChange::UndoDraft,
            SessionChange::CheckpointDraft,
            add_point(12),
            SessionChange::RedoDraft,
        ],
    );
    assert_eq!(points, [Uuid::from_u128(10), Uuid::from_u128(12)]);
}

#[test]
fn undo_in_draft_restores_the_name_of_the_checkpoint() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.session(SessionChange::CheckpointDraft);
    f.edit_radius(id, 2.0);
    f.session(SessionChange::RenameDraft("Fillet 2".into()));
    f.session(SessionChange::UndoDraft);
    assert_eq!(f.draft().unwrap().item.name, "Fillet 1");
}

#[test]
fn edits_of_one_field_keep_only_the_latest_across_undo_batches() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.accept();
    let step = f.steps().into_iter().find(|s| s.id == id).unwrap();
    f.session(SessionChange::OpenDraft(Draft {
        item: step,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    for (radius, text) in [(2.0, "2"), (3.0, "3"), (4.0, "4")] {
        f.session(SessionChange::CheckpointDraft);
        f.edit_radius(id, radius);
        f.session(SessionChange::EditDraft(radius_expression(id, Some(text))));
    }
    let edits = |f: &Fixture| match f.draft().unwrap().origin {
        DraftOrigin::Edit { edits } => edits,
        DraftOrigin::New(_) => panic!("the draft edits a step"),
    };
    assert_eq!(
        edits(&f),
        [
            ModelingTransaction::Edit {
                step_id: id,
                change: ModelingChange::Fillet(FilletChange::SetRadius(4.0)),
            },
            radius_expression(id, Some("4")),
        ]
    );

    f.session(SessionChange::UndoDraft);
    assert_eq!(
        edits(&f)[0],
        ModelingTransaction::Edit {
            step_id: id,
            change: ModelingChange::Fillet(FilletChange::SetRadius(3.0)),
        }
    );
}

/// Flips a hole saved before drills, `depth` deep along the normal by the expression `text`,
/// and returns the drafted hole and the accepted one.
fn flipped_old_hole(depth: f64, text: &str) -> (Step, Step) {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.commit(|data, cb| {
        for tx in [
            ModelingTransaction::SetParameter(Parameter::new("d", "3")),
            ModelingTransaction::Create(Create {
                id,
                before: None,
                name: "Hole 1".into(),
                operation: ModelingOperation::Hole(Hole {
                    extent: ExtrudeExtent::Blind { depth },
                    drill: None,
                    ..Hole::default()
                }),
                part_number: None,
                folder: None,
                joins_touching: true,
            }),
            ModelingTransaction::SetExpression {
                step_id: id,
                input: Input::Number(Number::Depth),
                expression: Some(Expression::new(text, Units::default())),
                settled: None,
            },
        ] {
            data.apply_persistent(tx, cb);
        }
    });
    let saved = f.steps()[1].clone();
    let ModelingOperation::Hole(old) = &saved.operation else {
        panic!("the step is a hole");
    };
    let opening = saved.opening_edits(&ModelingOperation::Hole(old.drilled(&[])));
    f.session(SessionChange::OpenDraft(Draft {
        item: saved,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    for edit in opening {
        f.session(SessionChange::EditDraft(edit));
    }
    let ModelingOperation::Hole(Hole {
        drill: Some(drill), ..
    }) = f.draft().unwrap().item.operation
    else {
        panic!("the hole opens drilled");
    };
    f.session(SessionChange::CheckpointDraft);
    f.session(SessionChange::EditDraft(ModelingTransaction::Edit {
        step_id: id,
        change: ModelingChange::Hole(HoleChange::SetDrill(Some(Drill {
            flipped: !drill.flipped,
            ..drill
        }))),
    }));
    let drafted = f.draft().unwrap().item;
    f.accept();
    (drafted, f.steps()[1].clone())
}

#[test]
fn an_old_hole_flipped_in_its_dialog_keeps_the_depth_the_dialog_showed() {
    for (depth, text) in [(3.0, "d"), (-3.0, "-d")] {
        let (drafted, accepted) = flipped_old_hole(depth, text);
        assert_eq!(accepted, drafted, "from {text}");
    }
}

/// An edit draft of a committed fillet with its radius set to 5.
fn kept_radius_draft(f: &mut Fixture, id: Uuid) -> Draft {
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.accept();
    let step = f.steps().into_iter().find(|s| s.id == id).unwrap();
    f.session(SessionChange::OpenDraft(Draft {
        item: step,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    f.session(SessionChange::CheckpointDraft);
    f.edit_radius(id, 5.0);
    let draft = f.draft().unwrap();
    f.session(SessionChange::CloseDraft);
    draft
}

#[test]
fn a_kept_edit_draft_rebases_onto_a_changed_step() {
    use modeling_module::operation::fillet::FilletTarget;
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    let kept = kept_radius_draft(&mut f, id);
    f.commit(|data, cb| {
        data.apply_persistent(
            ModelingTransaction::Edit {
                step_id: id,
                change: ModelingChange::Fillet(FilletChange::SetTarget(FilletTarget::WholeBody)),
            },
            cb,
        );
    });

    let (rebased, fits) = kept.rebased(&f.steps());

    assert!(fits);
    let ModelingOperation::Fillet(fillet) = &rebased.item.operation else {
        panic!("a fillet draft");
    };
    assert_eq!(fillet.radius, 5.0);
    assert_eq!(fillet.target, FilletTarget::WholeBody);
    let ModelingOperation::Fillet(undone) = &rebased.history[0].snapshot.operation else {
        panic!("a fillet checkpoint");
    };
    assert_eq!(undone.target, FilletTarget::WholeBody);
}

#[test]
fn a_rebase_keeps_the_name_typed_in_the_dialog() {
    use modeling_module::operation::fillet::FilletTarget;
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.accept();
    let step = f.steps().into_iter().find(|s| s.id == id).unwrap();
    f.session(SessionChange::OpenDraft(Draft {
        item: step,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    f.session(SessionChange::RenameDraft("Rounded edge".into()));
    f.session(SessionChange::CheckpointDraft);
    f.edit_radius(id, 5.0);
    let kept = f.draft().unwrap();
    f.session(SessionChange::CloseDraft);
    f.commit(|data, cb| {
        data.apply_persistent(
            ModelingTransaction::Edit {
                step_id: id,
                change: ModelingChange::Fillet(FilletChange::SetTarget(FilletTarget::WholeBody)),
            },
            cb,
        );
    });

    let (rebased, _) = kept.rebased(&f.steps());

    assert_eq!(rebased.item.name, "Rounded edge");
    assert_eq!(rebased.history[0].snapshot.name, "Rounded edge");
}

#[test]
fn a_kept_edit_draft_of_a_deleted_step_becomes_a_new_step() {
    use modeling_module::persistent_data::Delete;
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    let kept = kept_radius_draft(&mut f, id);
    f.commit(|data, cb| {
        data.apply_persistent(
            ModelingTransaction::Delete(Delete {
                id,
                name: String::new(),
            }),
            cb,
        )
    });

    let (rebased, fits) = kept.rebased(&f.steps());

    assert!(!fits);
    assert_eq!(rebased.origin, DraftOrigin::New(None));
    assert_eq!(fillet_radius(&rebased.item), Some(5.0));
}

fn fillet_radius(step: &Step) -> Option<f64> {
    match &step.operation {
        ModelingOperation::Fillet(f) => Some(f.radius),
        _ => None,
    }
}

fn radius_expression(id: Uuid, text: Option<&str>) -> ModelingTransaction {
    ModelingTransaction::SetExpression {
        step_id: id,
        input: Input::Number(Number::Radius),
        expression: text.map(|text| Expression::new(text, Units::default())),
        settled: None,
    }
}

#[test]
fn a_plain_radius_typed_over_an_expression_survives_accept() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.commit(|data, cb| {
        data.apply_persistent(
            ModelingTransaction::SetParameter(Parameter::new("r", "3")),
            cb,
        );
    });
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.session(SessionChange::EditDraft(radius_expression(id, Some("r"))));
    f.accept();
    let committed = f.steps()[1].clone();
    f.session(SessionChange::OpenDraft(Draft {
        item: committed,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    f.edit_radius(id, 2.0);
    f.session(SessionChange::EditDraft(radius_expression(id, None)));
    f.accept();
    let step = &f.steps()[1];
    assert!(step.expressions.is_empty());
    assert_eq!(fillet_radius(step), Some(2.0));
}

#[test]
fn a_parameter_rename_reaches_the_undo_steps_of_the_draft() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    f.session(SessionChange::EditDraft(radius_expression(
        id,
        Some("w * 2"),
    )));
    f.session(SessionChange::CheckpointDraft);
    f.session(SessionChange::EditDraft(radius_expression(
        id,
        Some("w * 3"),
    )));
    f.session(SessionChange::ReplaceParameter {
        from: "w".into(),
        to: "width".into(),
    });
    f.session(SessionChange::UndoDraft);
    let draft = f.draft().unwrap();
    assert_eq!(draft.item.expressions[0].1.text, "width * 2");
}

#[test]
fn a_draft_with_every_edit_undone_still_has_changes() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    assert!(!f.draft().unwrap().has_changes());
    f.session(SessionChange::CheckpointDraft);
    f.edit_radius(id, 2.0);
    f.session(SessionChange::UndoDraft);
    assert!(
        f.draft().unwrap().has_changes(),
        "the undone edit can still be redone"
    );
}

#[test]
fn reverting_a_draft_to_its_opening_leaves_no_changes() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    f.session(SessionChange::OpenDraft(new_fillet_draft(id)));
    for radius in [2.0, 3.0] {
        f.session(SessionChange::CheckpointDraft);
        f.edit_radius(id, radius);
    }
    f.session(SessionChange::RevertDraft(0));
    let draft = f.draft().unwrap();
    assert_eq!(
        fillet_radius(&draft.item),
        fillet_radius(&new_fillet_draft(id).item)
    );
    assert!(!draft.has_changes(), "a revert leaves nothing to redo");
}

#[test]
fn an_edited_fillet_converted_to_a_chamfer_commits_its_edges_size_and_expression() {
    use modeling_module::operation::chamfer::ChamferTarget;
    use modeling_module::operation::fillet::FilletTarget;
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    let edge = TopoRef {
        name: TopoName {
            step: Uuid::from_u128(8),
            kind: SubshapeKind::Edge,
            tag: NameTag::FaceAmong { index: 0 },
            parents: vec![],
        },
        selector: RefSelector::Single,
        fingerprint: Fingerprint {
            centroid: [0.0; 3],
            size: 1.0,
            geometry: GeometryKey::Unknown,
        },
        adjacency: vec![],
    };
    f.commit(|data, cb| {
        data.apply_persistent(
            ModelingTransaction::SetParameter(Parameter::new("r", "2")),
            cb,
        );
    });
    let mut draft = new_fillet_draft(id);
    draft.item.operation =
        ModelingOperation::Fillet(Fillet::new(2.0, FilletTarget::Edges(vec![edge.clone()])));
    f.session(SessionChange::OpenDraft(draft));
    f.session(SessionChange::EditDraft(
        ModelingTransaction::SetExpression {
            step_id: id,
            input: Input::Number(Number::Radius),
            expression: Some(Expression::new("r", Units::default())),
            settled: None,
        },
    ));
    f.accept();
    let committed = f.steps().into_iter().find(|s| s.id == id).unwrap();
    f.session(SessionChange::OpenDraft(Draft {
        item: committed.clone(),
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    let chamfer = ModelingOperation::Chamfer(Chamfer::new(2.0, ChamferTarget::Edges(vec![edge])));
    for change in committed.operation.changes_to(&chamfer) {
        f.session(SessionChange::EditDraft(ModelingTransaction::Edit {
            step_id: id,
            change,
        }));
    }
    f.accept();

    let step = f.steps().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(step.operation, chamfer);
    assert_eq!(
        step.expressions.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        [Input::Number(Number::Distance)]
    );
}

#[test]
fn a_draft_reads_only_the_steps_before_where_it_goes() {
    let step = |n: u128| Step {
        id: Uuid::from_u128(n),
        name: format!("Step {n}"),
        operation: ModelingOperation::Sketch(Sketch::default()),
        part_number: None,
        expressions: vec![],
        suppressed: false,
        merged: false,
        joins_touching: true,
        piece_marks: vec![],
    };
    let steps = [step(1), step(2), step(3)];
    let ids = |ns: &[u128]| ns.iter().map(|n| Uuid::from_u128(*n)).collect();

    let mut inserted = new_fillet_draft(Uuid::from_u128(9));
    inserted.origin = DraftOrigin::New(Some(Uuid::from_u128(2)));
    assert_eq!(inserted.steps_from(&steps), ids(&[9, 2, 3]));

    let mut edited = new_fillet_draft(Uuid::from_u128(2));
    edited.origin = DraftOrigin::Edit { edits: vec![] };
    assert_eq!(edited.steps_from(&steps), ids(&[2, 3]));
}

#[test]
fn cancel_keeps_a_draft_only_with_an_undo_step_changed_since_it_was_reopened() {
    let id = Uuid::from_u128(5);
    let radius = |r| {
        SessionChange::EditDraft(ModelingTransaction::Edit {
            step_id: id,
            change: ModelingChange::Fillet(FilletChange::SetRadius(r)),
        })
    };
    let mut session = SessionData::default();
    let draft = |s: &SessionData| s.draft.clone().expect("the draft is open");
    session.apply(SessionChange::OpenDraft(new_fillet_draft(id)));
    assert!(!draft(&session).kept_on_cancel(None));

    session.apply(SessionChange::CheckpointDraft);
    session.apply(radius(2.0));
    assert!(draft(&session).kept_on_cancel(None));

    let reopened = draft(&session);
    session.apply(SessionChange::SetDraftPreview(false));
    assert!(!draft(&session).kept_on_cancel(Some(&reopened)));

    session.apply(SessionChange::CheckpointDraft);
    session.apply(radius(3.0));
    assert!(draft(&session).kept_on_cancel(Some(&reopened)));

    session.apply(SessionChange::UndoDraft);
    session.apply(SessionChange::UndoDraft);
    assert!(!draft(&session).kept_on_cancel(None));
}

/// A part session with an edit draft of the committed fillet `id` open, its radius set to 5.
fn radius_draft(f: &mut Fixture, id: Uuid) {
    let kept = kept_radius_draft(f, id);
    f.session(SessionChange::OpenDraft(kept));
}

/// Accepts the open draft through the tool, like a dialog.
fn accept_with_tool(f: &mut Fixture) {
    use modeling_module::tool::{record, StepTool};
    f.commit(|data, cb| record(StepTool::of(data).accept(), data, cb));
}

fn rename(id: Uuid, name: &str) -> ModelingTransaction {
    ModelingTransaction::Rename(modeling_module::persistent_data::Rename {
        id,
        new_name: name.into(),
    })
}

#[test]
fn accept_writes_a_name_only_when_the_dialog_changed_it() {
    let id = Uuid::from_u128(2);
    for (typed, expected) in [(None, "Elsewhere"), (Some("Typed"), "Typed")] {
        let mut f = Fixture::new();
        radius_draft(&mut f, id);
        if let Some(name) = typed {
            f.session(SessionChange::RenameDraft(name.into()));
        }
        f.commit(|data, cb| data.apply_persistent(rename(id, "Elsewhere"), cb));

        accept_with_tool(&mut f);

        let step = f.steps().into_iter().find(|s| s.id == id).unwrap();
        assert_eq!(step.name, expected);
        assert_eq!(fillet_radius(&step), Some(5.0));
    }
}

#[test]
fn a_name_from_outside_reaches_the_undo_steps_the_dialog_did_not_name() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    radius_draft(&mut f, id);
    f.session(SessionChange::CheckpointDraft);
    f.session(SessionChange::RenameDraft("Typed".into()));

    f.session(SessionChange::TakeName("Elsewhere".into()));

    assert_eq!(f.draft().unwrap().item.name, "Typed");
    f.session(SessionChange::UndoDraft);
    assert_eq!(f.draft().unwrap().item.name, "Elsewhere");
}

/// Deletes step `id` under the open dialog, which keeps it as the part last held it.
fn delete_under_dialog(f: &mut Fixture, id: Uuid) {
    let last = DeletedStep::of(&f.steps(), id).unwrap();
    f.commit(|data, cb| {
        data.apply_persistent(
            ModelingTransaction::Delete(modeling_module::persistent_data::Delete {
                id,
                name: String::new(),
            }),
            cb,
        );
    });
    let placed = last.placed(&f.steps());
    f.session(SessionChange::SetDraftDeleted(Some(placed)));
}

/// What Accept of the open draft writes into the part.
fn accepted(f: &Fixture) -> Vec<ModelingTransaction> {
    use modeling_module::tool::StepTool;
    let view = f.project.create_view(&f.reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(f.data).unwrap();
    StepTool::of(&data)
        .accept()
        .into_iter()
        .filter_map(|write| match write {
            module::tool::Write::Persistent(tx) => Some(tx),
            module::tool::Write::Session(_) => None,
        })
        .collect()
}

#[test]
fn accept_adds_a_deleted_step_as_it_was_last_and_edits_it() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    radius_draft(&mut f, id);
    f.commit(|data, cb| {
        data.apply_persistent(rename(id, "Elsewhere"), cb);
        data.apply_persistent(
            ModelingTransaction::Suppress {
                step_id: id,
                suppressed: true,
            },
            cb,
        );
    });
    delete_under_dialog(&mut f, id);

    accept_with_tool(&mut f);

    let step = f.steps().into_iter().find(|s| s.id == id).unwrap();
    assert_eq!(fillet_radius(&step), Some(5.0));
    assert_eq!(step.name, "Elsewhere");
    assert!(step.suppressed);
}

#[test]
fn accepted_edits_stay_where_the_deletion_is_undone_or_another_accept_came_first() {
    let mut f = Fixture::new();
    let id = Uuid::from_u128(2);
    radius_draft(&mut f, id);
    let before = f.steps();
    delete_under_dialog(&mut f, id);
    let accepted = accepted(&f);
    let other = rename(id, "Other dialog");

    // The part of each log both windows end with, the deletion cancelled or still there.
    let with_step = before.iter().find(|s| s.id == id).unwrap().clone();
    let other_accept = [
        ModelingTransaction::Create(Create {
            id,
            before: None,
            name: with_step.name,
            operation: with_step.operation,
            part_number: None,
            joins_touching: true,
            folder: None,
        }),
        other,
    ];
    for first in [&other_accept[..1], &other_accept[..]] {
        let mut merged = PersistentData::default();
        for tx in first.iter().chain(&accepted) {
            merged.apply(tx.clone());
        }
        let [step] = merged.steps() else {
            panic!("one step stands for both");
        };
        assert_eq!(fillet_radius(step), Some(5.0));
        assert_eq!(step.name == "Other dialog", first.len() == 2);
    }
}

#[test]
fn accept_of_a_deleted_step_leaves_the_rollback_bar() {
    let mut f = Fixture::new();
    let (id, last) = (Uuid::from_u128(2), Uuid::from_u128(3));
    radius_draft(&mut f, id);
    f.commit(|data, cb| {
        data.apply_persistent(
            ModelingTransaction::Create(Create {
                id: last,
                before: None,
                name: "Fillet 2".into(),
                operation: ModelingOperation::Fillet(Fillet::default()),
                part_number: None,
                joins_touching: true,
                folder: None,
            }),
            cb,
        );
    });
    f.session(SessionChange::SetRollback(Rollback::After(last)));
    delete_under_dialog(&mut f, id);

    accept_with_tool(&mut f);

    let view = f.project.create_view(&f.reg).unwrap();
    let data = view.open_data_by_id::<ModelingModule>(f.data).unwrap();
    assert_eq!(data.session_data.rollback, Rollback::After(last));
    assert_eq!(f.steps()[1].id, id);
}

#[test]
fn the_timeline_borrows_committed_steps_until_a_draft_is_open() {
    let steps = [new_fillet_draft(Uuid::from_u128(1)).item];
    let mut session = SessionData::default();
    assert!(matches!(
        session.timeline_steps(&steps),
        std::borrow::Cow::Borrowed(_)
    ));
    let draft = new_fillet_draft(Uuid::from_u128(2));
    let mut expected = steps.to_vec();
    draft.splice_into(&mut expected);
    session.apply(SessionChange::OpenDraft(draft));
    assert_eq!(session.timeline_steps(&steps).as_ref(), expected);
}

#[test]
fn a_deleted_step_goes_back_behind_the_step_it_followed() {
    let step = |n: u128| {
        let mut step = new_fillet_draft(Uuid::from_u128(n)).item;
        step.name = n.to_string();
        step
    };
    let part = [step(1), step(2), step(3), step(4)];
    // The steps left in their order now, and the step the deleted third one goes before.
    for (left, before) in [
        (vec![1, 2, 4], Some(4)),
        (vec![1, 2], None),
        (vec![4, 1, 2], None),
        (vec![2, 4, 1], Some(4)),
        (vec![4], Some(4)),
        (vec![2, 5, 4], Some(4)),
        (vec![4, 2, 5], Some(5)),
    ] {
        let now: Vec<Step> = left.iter().copied().map(step).collect();
        let mut f = Fixture::new();
        let deleted = DeletedStep::of(&part, Uuid::from_u128(3))
            .unwrap()
            .placed(&now);
        f.session(SessionChange::OpenDraft(Draft {
            item: step(3),
            origin: DraftOrigin::Edit { edits: vec![] },
            ..new_fillet_draft(Uuid::from_u128(3))
        }));
        f.session(SessionChange::SetDraftDeleted(Some(deleted)));

        let view = f.project.create_view(&f.reg).unwrap();
        let data = view.open_data_by_id::<ModelingModule>(f.data).unwrap();
        let mut expected = now.clone();
        data.session_data
            .shown()
            .draft
            .unwrap()
            .splice_into(&mut expected);
        assert_eq!(data.session_data.timeline_steps(&now).as_ref(), expected);
        let origin = data.session_data.placed_draft().unwrap().origin;
        assert_eq!(
            origin,
            DraftOrigin::New(before.map(Uuid::from_u128)),
            "{left:?}"
        );
    }
}

/// Accepts `changes` drafted on a committed `operation` with an expression typed into `number`.
/// The step is as the draft showed it, `number` holding a plain value.
fn assert_accepts_as_shown(
    operation: ModelingOperation,
    number: Number,
    changes: Vec<ModelingChange>,
) {
    let mut f = Fixture::new();
    let step_id = Uuid::from_u128(2);
    f.commit(|data, cb| {
        for tx in [
            ModelingTransaction::SetParameter(Parameter::new("r", "7 mm")),
            ModelingTransaction::Create(Create {
                id: step_id,
                before: None,
                name: "Step 2".into(),
                operation,
                part_number: None,
                folder: None,
                joins_touching: true,
            }),
            ModelingTransaction::SetExpression {
                step_id,
                input: Input::Number(number),
                expression: Some(Expression::new("r", Units::default())),
                settled: None,
            },
        ] {
            data.apply_persistent(tx, cb);
        }
    });
    let committed = f.steps()[1].clone();
    assert_eq!(committed.expressions.len(), 1);
    f.session(SessionChange::OpenDraft(Draft {
        item: committed,
        origin: DraftOrigin::Edit { edits: vec![] },
        preview: true,
        history: vec![],
        redo: vec![],
    }));
    for change in changes {
        f.session(SessionChange::EditDraft(ModelingTransaction::Edit {
            step_id,
            change,
        }));
    }
    let shown = f.draft().expect("the draft is open").item;
    assert_eq!(shown.expressions, []);
    f.accept();
    assert_eq!(f.steps()[1], shown);
}

#[test]
fn a_coil_switched_there_and_back_accepts_as_the_draft_showed_it() {
    let size = |size| ModelingChange::Coil(CoilChange::SetSize(size));
    assert_accepts_as_shown(
        ModelingOperation::Coil(Coil::default()),
        Number::Pitch,
        vec![
            size(CoilSize::Height { height: 30.0 }),
            size(CoilSize::Pitch { pitch: 6.0 }),
        ],
    );
    let section = |section| ModelingChange::Coil(CoilChange::SetSection(section));
    assert_accepts_as_shown(
        ModelingOperation::Coil(Coil::default()),
        Number::SectionSize,
        vec![section(CoilSection::Sketch), section(CoilSection::Circle)],
    );
}

#[test]
fn a_chamfer_switched_there_and_back_accepts_as_the_draft_showed_it() {
    let uneven = |size| {
        Some(Box::new(Uneven {
            size,
            sides: vec![],
            flip: false,
        }))
    };
    let two = Chamfer {
        uneven: uneven(SecondSize::Distance(5.0)),
        ..Chamfer::default()
    };
    let switched = |to| ModelingChange::Chamfer(ChamferChange::SetUneven(to));
    for between in [None, uneven(SecondSize::Angle(1.0))] {
        assert_accepts_as_shown(
            ModelingOperation::Chamfer(two.clone()),
            Number::SecondDistance,
            vec![
                switched(between),
                switched(uneven(SecondSize::Distance(3.0))),
            ],
        );
    }
}
