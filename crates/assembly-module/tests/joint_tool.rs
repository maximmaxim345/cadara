//! The Joint dialog driven through its tool, without a UI: seeding from a selection, snap
//! picks and their refusal, the motion axis and type, the preview and its status, what blocks
//! Accept, Accept, Cancel and Undo inside the draft.

mod common;
use assembly_module::assembly::{Assembly, AssemblyTransaction};
use assembly_module::build::{BuiltAssembly, JointError};
use assembly_module::joint::{Joint, JointAxis, JointChange, JointKind, JointLimits, Limits, Snap};
use assembly_module::number::Number;
use assembly_module::session::{DraftItem, SessionChange};
use assembly_module::swing::Swing;
use assembly_module::tool::joint::{edit_joint, JointBlocker, JointDialog, SnapField, SnapRefusal};
use assembly_module::tool::{self, ItemTool, Writes};
use assembly_module::AssemblyModule;
use common::{ball, cube, edge_at, face_at, instance, reference, source_cube, Fixed};
use modeling_module::expression::{Expression, Units};
use modeling_module::operation::extrude::ExtrudeMode;
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::sketch::Plane;
use modeling_module::persistent_data::{BuiltModel, PersistentData};
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use module::tool::Batches;
use nalgebra::Vector3;
use occara::shape::Shape;
use std::sync::Arc;
use uuid::Uuid;

const GROUNDED: Uuid = Uuid::from_u128(1);
const FREE: Uuid = Uuid::from_u128(2);
const JOINT: Uuid = Uuid::from_u128(10);

/// The top face center and the middle of the front top edge of the unit cube.
const TOP: [f64; 3] = [0.5, 0.5, 1.0];
const BOTTOM: [f64; 3] = [0.5, 0.5, 0.0];
const FRONT_TOP_EDGE: [f64; 3] = [0.5, 0.0, 1.0];

/// What one typing batch of the test's dialog groups.
type Batch = u8;

/// An assembly placing a unit cube twice, as a dialog's caller holds it.
struct Assy {
    reg: project::ModuleRegistry,
    project: project::Project,
    data: project::DataId,
    sources: Fixed,
    source: Arc<BuiltModel>,
    batches: Batches<Batch>,
    dialog: JointDialog,
}

impl Assy {
    /// The cube grounded at the origin and a free one at x 5, unless `both_grounded`.
    fn new(both_grounded: bool) -> Self {
        Self::of(source_cube(), both_grounded)
    }

    /// The same with `source` in place of the cube.
    fn of(source: Arc<BuiltModel>, both_grounded: bool) -> Self {
        let mut reg = project::ModuleRegistry::new();
        reg.register::<ModelingModule>();
        reg.register::<AssemblyModule>();
        let mut project = project::Project::new();
        let view = project.create_view(&reg).unwrap();
        let mut cb = project::ChangeBuilder::from(&view);
        let source_data = view
            .create_document::<ModelingModule>(&mut cb, "/Cube".try_into().unwrap())
            .primary;
        let data = view
            .create_document::<AssemblyModule>(&mut cb, "/Assembly".try_into().unwrap())
            .primary;
        project.apply_changes(cb, &reg).unwrap();
        let mut assy = Self {
            reg,
            project,
            data,
            sources: Fixed::of(&[(source_data, Arc::clone(&source))]),
            source,
            batches: Batches::default(),
            dialog: JointDialog::default(),
        };
        let mut writes = Writes::new();
        writes.persistent(AssemblyTransaction::AddInstance(instance(
            1,
            source_data,
            0.0,
            true,
        )));
        writes.persistent(AssemblyTransaction::AddInstance(instance(
            2,
            source_data,
            5.0,
            both_grounded,
        )));
        assy.act(|_, _| writes);
        assy
    }

    /// Runs one action of the tool and records what it writes as one change batch, returning
    /// the log entries it added.
    fn act(&mut self, action: impl FnOnce(&ItemTool, &mut Self) -> Writes) -> usize {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<AssemblyModule>(self.data).unwrap();
        let writes = action(&ItemTool::of(&data), self);
        let before = self.project.log_len();
        let mut cb = project::ChangeBuilder::from(&data);
        tool::record(writes, &data, &mut cb);
        self.project
            .apply_changes_in(cb, self.data, &self.reg)
            .unwrap();
        self.project.log_len() - before
    }

    /// Makes `edits` to the draft in `batch`, as the dialog does.
    fn edit(
        &mut self,
        batch: Option<Batch>,
        edits: impl FnOnce(&ItemTool) -> Vec<AssemblyTransaction>,
    ) {
        self.act(|tool, me| {
            let edits = edits(tool);
            tool.edit(&mut me.batches, batch, edits, None)
        });
    }

    fn read<R>(&self, read: impl FnOnce(&ItemTool) -> R) -> R {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<AssemblyModule>(self.data).unwrap();
        read(&ItemTool::of(&data))
    }

    fn assembly(&self) -> Assembly {
        self.read(|tool| tool.assembly().clone())
    }

    fn joint(&self) -> Joint {
        self.read(|tool| tool.joint().cloned())
            .expect("a Joint dialog is open")
    }

    /// The build the view shows, with the open draft while its preview is on.
    fn build(&self) -> BuiltAssembly {
        let view = self.project.create_view(&self.reg).unwrap();
        let data = view.open_data_by_id::<AssemblyModule>(self.data).unwrap();
        data.persistent
            .build(Some(data.session_data), &self.sources)
    }

    /// Opens a new joint as the toolbar does with the instances `selected` selected.
    fn open_joint(&mut self, selected: &[Uuid]) {
        self.act(|tool, me| {
            me.dialog = JointDialog::default();
            let joint = Joint {
                id: JOINT,
                ..tool.new_joint(selected).expect("a joint can be added")
            };
            ItemTool::open(DraftItem::Joint(joint), true, false)
        });
    }

    fn face_snap(&self, instance: Uuid, center: [f64; 3]) -> Snap {
        Snap::new(
            instance,
            SnapGeometry::FaceCenter(face_at(&self.source, center)),
            None,
        )
    }

    fn pick(&mut self, field: SnapField, snap: Snap) -> Result<(), SnapRefusal> {
        let model = self.build().model;
        let mut dialog = self.dialog;
        let edits = self.read(|tool| tool.pick_snap(&mut dialog, Some(&model), field, snap))?;
        self.dialog = dialog;
        self.edit(None, |_| edits);
        Ok(())
    }

    /// Presses Flip.
    fn flip(&mut self) {
        let mut dialog = self.dialog;
        let edits = self.read(|tool| tool.flipped(&mut dialog));
        self.dialog = dialog;
        self.edit(None, |_| edits);
    }

    /// Stacks the free cube's bottom onto the grounded cube's top.
    fn stack(&mut self) {
        self.pick(SnapField::First, self.face_snap(FREE, BOTTOM))
            .unwrap();
        self.pick(SnapField::Second, self.face_snap(GROUNDED, TOP))
            .unwrap();
    }

    fn placed(built: &BuiltAssembly, id: Uuid) -> [f64; 3] {
        let occurrence = built
            .model
            .occurrences
            .iter()
            .find(|o| o.id == id)
            .expect("the instance is placed");
        let t = occurrence.placement.translation.vector;
        [t.x, t.y, t.z]
    }
}

#[test]
fn a_joint_of_two_selected_parts_joins_their_origins_moving_the_free_one() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[GROUNDED, FREE]);
    let joint = assy.joint();
    let origin = |instance| Snap::new(instance, SnapGeometry::Origin { axis: WorldAxis::Z }, None);
    assert_eq!(
        joint.first.as_deref(),
        Some(&origin(FREE)),
        "the free part moves"
    );
    assert_eq!(joint.second.as_deref(), Some(&origin(GROUNDED)));
    assert!(joint.flip, "a seeded joint turns the first part around");
    assert_eq!(joint.name, "Rigid 1");
    assert_eq!(joint.kind, JointKind::Rigid);
}

#[test]
fn a_joint_without_a_selection_starts_with_no_snaps() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[FREE]);
    let joint = assy.joint();
    assert!(joint.first.is_none() && joint.second.is_none());
    assert!(!joint.flip);
    assert_eq!(
        assy.read(|tool| tool.new_joint(&[])),
        None,
        "no second joint while a dialog is open"
    );
}

#[test]
fn a_snap_on_the_part_of_the_other_snap_is_refused() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[]);
    assy.pick(SnapField::First, assy.face_snap(FREE, BOTTOM))
        .unwrap();
    let refusal = assy.pick(SnapField::Second, assy.face_snap(FREE, TOP));
    assert_eq!(refusal, Err(SnapRefusal::SamePart { instance: FREE }));
    assert_eq!(
        refusal.unwrap_err().message("Cube 2"),
        "Both snaps would be on Cube 2. Pick this one on another part."
    );
    assert!(
        assy.joint().second.is_none(),
        "the refused snap is not taken"
    );
}

#[test]
fn the_axis_follows_the_second_snap_until_the_user_chooses_one() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[]);
    let edge = Snap::new(
        GROUNDED,
        SnapGeometry::EdgeMidpoint(edge_at(&assy.source, FRONT_TOP_EDGE)),
        None,
    );
    assy.pick(SnapField::First, assy.face_snap(FREE, BOTTOM))
        .unwrap();
    assy.edit(None, |tool| {
        vec![edit_joint(
            tool.joint().unwrap(),
            JointChange::SetOffset([0.0, 0.0, 3.0]),
        )]
    });
    assy.pick(SnapField::Second, edge.clone()).unwrap();
    let joint = assy.joint();
    assert_eq!(
        joint.axis,
        JointAxis::Y,
        "an edge snap runs the joint along the edge"
    );
    assert_eq!(
        joint.offset,
        [0.0, 3.0, 0.0],
        "the offset moves to the new axis"
    );

    let mut dialog = assy.dialog;
    let edits = assy.read(|tool| tool.with_axis(&mut dialog, JointAxis::Z));
    assy.dialog = dialog;
    assy.edit(None, |_| edits);
    assert!(assy.dialog.axis_chosen);
    assy.pick(SnapField::Second, edge).unwrap();
    assert_eq!(assy.joint().axis, JointAxis::Z, "a chosen axis stays");
}

/// Where the balls and sockets of [`knobbed`] lie along X.
const BALL: f64 = 0.15;
const SOCKET: f64 = 0.5;
const SOCKET_DRAWN_LEFT: f64 = 0.85;

/// The unit cube with a ball and two sockets on its front, the half disk of the last one drawn on
/// the other side of its line.
fn knobbed() -> Arc<BuiltModel> {
    let mut pd = PersistentData::default();
    cube(&mut pd, 0.0, 1);
    for (step, x, radius, mode) in [
        (3, BALL, 0.1, ExtrudeMode::Add),
        (5, SOCKET, 0.1, ExtrudeMode::Subtract),
        (7, SOCKET_DRAWN_LEFT, -0.1, ExtrudeMode::Subtract),
    ] {
        ball(&mut pd, step, Plane::XZ, (x, 0.5), radius, mode);
    }
    let built = pd.build();
    assert!(built.errors.is_empty(), "{:?}", built.errors);
    Arc::new(built)
}

impl Assy {
    fn sphere_snap(&self, instance: Uuid, x: f64) -> Snap {
        let center = |axes: occara::shape::SphereAxes| (axes.center[0] - x).abs() < 1e-9;
        let mut faces = self.source.shape.faces();
        let face = faces
            .find(|f| f.sphere_axes().is_some_and(center))
            .expect("the source has a sphere there");
        let face = reference(&self.source, &Shape::from_face(&face));
        Snap::new(instance, SnapGeometry::SphereCenter(face), None)
    }

    /// How far up the free part's own Z points.
    fn upright(&self) -> f64 {
        let built = self.build();
        assert!(built.joint_errors.is_empty(), "{:?}", built.joint_errors);
        let mut parts = built.model.occurrences.iter();
        let free = parts.find(|o| o.id == FREE).expect("the part is placed");
        (free.placement * Vector3::z()).z
    }
}

#[test]
fn a_ball_in_a_socket_is_flipped_to_stand_as_both_were_drawn() {
    for (first, second, flip) in [
        (BALL, SOCKET, false),
        (BALL, SOCKET_DRAWN_LEFT, true),
        (SOCKET, BALL, false),
        (SOCKET_DRAWN_LEFT, BALL, true),
    ] {
        let mut assy = Assy::of(knobbed(), false);
        assy.open_joint(&[]);
        assy.pick(SnapField::First, assy.sphere_snap(FREE, first))
            .unwrap();
        assert!(!assy.joint().flip, "one snap decides nothing");
        assy.pick(SnapField::Second, assy.sphere_snap(GROUNDED, second))
            .unwrap();
        assert_eq!(assy.joint().flip, flip, "{first} on {second}");
        assert!((assy.upright() - 1.0).abs() < 1e-9, "{first} on {second}");
    }
}

#[test]
fn picks_decide_the_flip_of_a_ball_in_a_socket_only_until_the_user_does() {
    let mut assy = Assy::of(knobbed(), false);
    assy.open_joint(&[]);
    assy.pick(SnapField::First, assy.sphere_snap(FREE, BALL))
        .unwrap();
    let socket = |assy: &Assy, x| assy.sphere_snap(GROUNDED, x);
    for (x, flip) in [
        (SOCKET_DRAWN_LEFT, true),
        (SOCKET, false),
        (SOCKET_DRAWN_LEFT, true),
        (BALL, false),
        (SOCKET_DRAWN_LEFT, true),
    ] {
        assy.pick(SnapField::Second, socket(&assy, x)).unwrap();
        assert_eq!(assy.joint().flip, flip, "socket at {x}");
    }
    assy.pick(SnapField::Second, assy.face_snap(GROUNDED, TOP))
        .unwrap();
    assert!(!assy.joint().flip, "a face takes the flip back");

    assy.pick(SnapField::Second, socket(&assy, SOCKET_DRAWN_LEFT))
        .unwrap();
    assy.flip();
    assert!(!assy.joint().flip);
    assy.pick(SnapField::Second, socket(&assy, SOCKET)).unwrap();
    assy.pick(SnapField::Second, socket(&assy, SOCKET_DRAWN_LEFT))
        .unwrap();
    assert!(!assy.joint().flip, "the user's own press stays");
}

#[test]
fn the_flip_of_two_selected_parts_stays_with_other_snaps() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[GROUNDED, FREE]);
    assy.stack();
    assert!(assy.joint().flip);
}

#[test]
fn the_default_name_follows_the_type_until_the_user_renames_the_joint() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[]);
    assy.edit(None, |tool| tool.with_kind(JointKind::Revolute));
    assert_eq!(assy.joint().kind, JointKind::Revolute);
    assert_eq!(assy.joint().name, "Revolute 1");

    assy.edit(None, |tool| {
        vec![edit_joint(
            tool.joint().unwrap(),
            JointChange::Rename("Hinge".into()),
        )]
    });
    assy.edit(None, |tool| tool.with_kind(JointKind::Slider));
    assert_eq!(assy.joint().kind, JointKind::Slider);
    assert_eq!(assy.joint().name, "Hinge");
}

#[test]
fn returning_to_rigid_keeps_the_angle_and_offset_held_by_the_other_motion() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[GROUNDED, FREE]);
    assy.edit(None, |tool| {
        [
            JointChange::SetLimits(JointLimits {
                angle: Limits {
                    min: None,
                    max: Some(30.0),
                },
                offset: Limits {
                    min: Some(-2.0),
                    max: None,
                },
                ..JointLimits::default()
            }),
            JointChange::SetAngle(90.0),
            JointChange::SetOffset([0.0, 0.0, -5.0]),
        ]
        .map(|change| edit_joint(tool.joint().unwrap(), change))
        .into()
    });
    assy.act(|tool, _| tool.accept(None));

    let built = assy.build();
    assy.act(|tool, _| tool.open_joint(JOINT, Some(&built)).unwrap());
    assy.edit(None, |tool| tool.with_kind(JointKind::Cylindrical));
    assy.edit(None, |tool| tool.with_kind(JointKind::Rigid));
    let preview = assy.joint();
    assert_eq!((preview.angle_deg, preview.offset[2]), (30.0, -2.0));
    let built = assy.build();
    assy.act(|tool, _| tool.accept(Some(&built)));
    assert_eq!(assy.assembly().joint(JOINT), Some(&preview));
}

#[test]
fn leaving_planar_drops_the_shifts_across_the_axis() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[GROUNDED, FREE]);
    let typed = Expression::new("reach", Units::default());
    assy.edit(None, |tool| {
        [
            JointChange::SetKind(JointKind::Planar),
            JointChange::SetOffset([4.0, 5.0, 6.0]),
            JointChange::SetExpression(Number::Across(1), Some(typed)),
        ]
        .map(|change| edit_joint(tool.joint().unwrap(), change))
        .into()
    });
    assy.edit(None, |tool| tool.with_kind(JointKind::Slider));

    let joint = assy.joint();
    assert_eq!(joint.offset, [0.0, 0.0, 6.0]);
    assert!(joint.expressions.is_empty());
}

#[test]
fn leaving_ball_drops_the_tilt() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[GROUNDED, FREE]);
    let typed = Expression::new("lean", Units::default());
    assy.edit(None, |tool| {
        [
            JointChange::SetKind(JointKind::Ball),
            JointChange::SetSwing(Swing {
                tilt_deg: 30.0,
                direction_deg: 45.0,
            }),
            JointChange::SetExpression(Number::Direction, Some(typed)),
        ]
        .map(|change| edit_joint(tool.joint().unwrap(), change))
        .into()
    });
    assy.edit(None, |tool| tool.with_kind(JointKind::Revolute));

    let joint = assy.joint();
    assert_eq!(joint.swing, Swing::default());
    assert!(joint.expressions.is_empty());
}

#[test]
fn a_committed_joint_the_user_renamed_keeps_its_name_when_its_type_changes() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[]);
    assy.stack();
    assy.act(|tool, _| tool.accept(None));
    assy.act(|_, _| {
        let mut writes = Writes::new();
        writes.persistent(AssemblyTransaction::EditJoint {
            id: JOINT,
            change: JointChange::Rename("Hinge".into()),
        });
        writes
    });

    assy.act(|tool, _| {
        let joint = tool.joint_to_edit(JOINT).expect("no dialog is open");
        ItemTool::open(DraftItem::Joint(joint), false, false)
    });
    assy.edit(None, |tool| tool.with_kind(JointKind::Slider));

    assert_eq!(assy.joint().kind, JointKind::Slider);
    assert_eq!(assy.joint().name, "Hinge");
}

#[test]
fn accept_is_blocked_until_both_snaps_are_on_two_parts() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[]);
    let blocker = |assy: &Assy| assy.read(|tool| tool.joint_blocker(Some(&assy.build())));
    assert_eq!(blocker(&assy), Some(JointBlocker::FirstSnap));
    assy.pick(SnapField::First, assy.face_snap(FREE, BOTTOM))
        .unwrap();
    assert_eq!(blocker(&assy), Some(JointBlocker::SecondSnap));
    let same_part = assy.face_snap(FREE, TOP);
    assy.edit(None, |tool| {
        let change = SnapField::Second.change(Some(same_part));
        vec![edit_joint(tool.joint().unwrap(), change)]
    });
    assert_eq!(blocker(&assy), Some(JointBlocker::SamePart));
    assy.pick(SnapField::Second, assy.face_snap(GROUNDED, TOP))
        .unwrap();
    assert_eq!(blocker(&assy), None);
}

#[test]
fn a_joint_the_build_cannot_make_blocks_accept_and_shows_its_error() {
    let mut assy = Assy::new(true);
    assy.open_joint(&[]);
    assy.stack();
    let built = assy.build();
    assert_eq!(
        assy.read(|tool| tool.joint_blocker(Some(&built))),
        Some(JointBlocker::Failed)
    );
    assert_eq!(
        JointBlocker::Failed.message(),
        "",
        "the status names the error"
    );
    let status = assy.read(|tool| {
        tool.status(&built)
            .joint_errors
            .into_iter()
            .cloned()
            .collect::<Vec<_>>()
    });
    assert_eq!(status, [JointError::BothGrounded]);
}

#[test]
fn the_preview_moves_the_free_part_onto_the_grounded_one() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[]);
    assy.stack();
    assert_eq!(Assy::placed(&assy.build(), FREE), [0.0, 0.0, 1.0]);
    assert!(
        assy.assembly().joints().is_empty(),
        "the assembly keeps nothing of it"
    );

    assy.act(|_, _| {
        let mut writes = Writes::new();
        writes.session(SessionChange::SetDraftPreview(false));
        writes
    });
    assert_eq!(
        Assy::placed(&assy.build(), FREE),
        [5.0, 0.0, 0.0],
        "with its preview off the build leaves the draft out"
    );
}

#[test]
fn accept_writes_the_joint_as_one_undo_step_and_closes_the_dialog() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[]);
    assy.stack();
    assy.flip();

    let entries = assy.act(|tool, _| tool.accept(None));

    assert_eq!(entries, 1, "one log entry");
    assert!(assy.read(|tool| tool.draft().is_none()));
    let joints = assy.assembly().joints().to_vec();
    assert_eq!(joints.len(), 1);
    assert!(joints[0].flip);
    assert_eq!(
        joints[0].second.as_deref(),
        Some(&assy.face_snap(GROUNDED, TOP))
    );
    assy.project.undo_in(assy.data);
    assert!(
        assy.assembly().joints().is_empty(),
        "undo takes the whole joint back"
    );
}

#[test]
fn cancel_closes_the_dialog_and_writes_nothing_to_the_log() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[]);
    assy.stack();
    let entries = assy.project.log_len();

    assy.act(|tool, _| tool.cancel());

    assert_eq!(assy.project.log_len(), entries);
    assert!(assy.read(|tool| tool.draft().is_none()));
    assert!(assy.assembly().joints().is_empty());
}

#[test]
fn undo_inside_the_draft_steps_back_one_batch_and_redo_steps_forward() {
    let mut assy = Assy::new(false);
    assy.open_joint(&[]);
    let angle = |value| {
        move |tool: &ItemTool| {
            vec![edit_joint(
                tool.joint().unwrap(),
                JointChange::SetAngle(value),
            )]
        }
    };
    assy.edit(Some(1), angle(10.0));
    assy.edit(Some(1), angle(20.0));
    assy.edit(Some(2), angle(30.0));
    let undo = |assy: &mut Assy, redo| {
        assy.act(|_, me| ItemTool::undo(&mut me.batches, redo));
    };

    undo(&mut assy, false);
    assert_eq!(assy.joint().angle_deg, 20.0, "the last batch goes back");
    undo(&mut assy, false);
    assert_eq!(assy.joint().angle_deg, 0.0, "typing 10 then 20 is one step");
    undo(&mut assy, true);
    assert_eq!(assy.joint().angle_deg, 20.0);
    assert_eq!(
        assy.batches.current(),
        None,
        "the next edit starts its own step"
    );
}
