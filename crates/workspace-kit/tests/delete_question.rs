//! What the question before a part goes says goes with it.
#![cfg(not(target_arch = "wasm32"))]

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::joint::{Joint, JointKind, Snap};
use assembly_module::motion_link::{LinkedMotion, LinkedValue, MotionLink};
use assembly_module::number::Number;
use assembly_module::{new_inline_part, AssemblyModule};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use uuid::Uuid;
use workspace_kit::documents::delete_part_question;

fn change<R>(
    project: &mut Project,
    reg: &ModuleRegistry,
    record: impl FnOnce(&ProjectView, &mut ChangeBuilder) -> R,
) -> R {
    let view = project.create_view(reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let made = record(&view, &mut cb);
    project.apply_changes(cb, reg).unwrap();
    made
}

#[test]
fn deleting_a_part_names_its_joints_and_their_motion_links() {
    let mut reg = ModuleRegistry::new();
    reg.register::<ModelingModule>();
    reg.register_references::<AssemblyModule>();
    let mut project = Project::new();
    let clock: DataId = change(&mut project, &reg, |view, cb| {
        let path = "/Clock".try_into().unwrap();
        view.create_document::<AssemblyModule>(cb, path).primary
    });
    let part = |project: &mut Project| {
        change(project, &reg, |view, cb| {
            new_inline_part(view, cb, clock, Placement::default()).unwrap()
        })
    };
    let [_, gear, wheel] = [(); 3].map(|()| part(&mut project));
    let joints = [1, 2].map(Uuid::from_u128);
    change(&mut project, &reg, |view, cb| {
        let clock = view.open_data_by_id::<AssemblyModule>(clock).unwrap();
        let part = |index: usize| clock.persistent.instances()[index].id;
        let snap = |index| {
            let at = SnapGeometry::Origin { axis: WorldAxis::Z };
            Some(Box::new(Snap::new(part(index), at, None)))
        };
        for (index, joint) in (1..).zip(joints) {
            clock.apply_persistent(
                AssemblyTransaction::AddJoint(Joint {
                    id: joint,
                    name: format!("Revolute {index}"),
                    kind: JointKind::Revolute,
                    first: snap(index),
                    second: snap(0),
                    together: true,
                    ..Joint::default()
                }),
                cb,
            );
        }
        let sides = joints.map(|joint| {
            Some(LinkedValue {
                joint,
                number: Number::Angle,
                per: 360.0,
                at: 0.0,
            })
        });
        let link = MotionLink {
            id: Uuid::from_u128(3),
            name: "Motion link 1".into(),
            motion: LinkedMotion {
                sides,
                reversed: true,
                teeth: None,
            },
        };
        clock.apply_persistent(AssemblyTransaction::AddMotionLink(link), cb);
    });

    let view = project.create_view(&reg).unwrap();
    for (index, part) in [(1, gear), (2, wheel)] {
        let question = delete_part_question(&view, clock, part, None);
        let with = format!("Revolute {index} and Motion link 1 go with it.");
        assert!(question.ends_with(&with), "{question}");
        let assembly = view.open_data_by_id::<AssemblyModule>(clock).unwrap();
        let assembly = assembly.persistent;
        let removal = assembly.removal(&[assembly.instances()[index].id], None);
        let joints = removal.joints.iter().map(|id| assembly.joint(*id).unwrap());
        let joints: Vec<&str> = joints.map(|joint| joint.name.as_str()).collect();
        assert_eq!(joints, [format!("Revolute {index}")]);
        let links = removal.links.iter();
        let links = links.map(|id| assembly.motion_link(*id).unwrap());
        let links: Vec<&str> = links.map(|link| link.name.as_str()).collect();
        assert_eq!(links, ["Motion link 1"]);
    }
}
