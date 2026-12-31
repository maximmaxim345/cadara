//! A new file for an imported Assembly: parts and placements the files share follow it, what the
//! user moved, joined or changed stays, and what is gone goes only when it is checked.

use assembly_module::assembly::{Assembly, AssemblyTransaction, Instance, InstanceChange};
use assembly_module::joint::{Joint, Snap};
use assembly_module::AssemblyModule;
use model_io::step_import::replace::{Gone, GoneItem, Picks, Plan, PlanError, Use};
use model_io::step_import::{add_assembly, add_instance};
use modeling_module::operation::import::{
    FileFormat, FilePart, Import, ImportChange, Outline, OutlineContent, OutlineProduct,
    PlacedProduct, Revision, Scale,
};
use modeling_module::operation::pattern::WorldAxis;
use modeling_module::operation::{ModelingChange, ModelingOperation};
use modeling_module::persistent_data::{ModelingTransaction, Rename};
use modeling_module::placement::Placement;
use modeling_module::snap::SnapGeometry;
use modeling_module::ModelingModule;
use occara::step::{Location, IDENTITY};
use project::{Attachment, AttachmentId, ChangeBuilder, DataId, FolderPath, Project, ProjectView};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use uuid::Uuid;

const fn at(x: f64) -> Location {
    let mut at = IDENTITY;
    at[0][3] = x;
    at
}

fn part(name: &str) -> OutlineProduct {
    product(
        name,
        OutlineContent::Part {
            solids: 1,
            damaged: 0,
        },
    )
}

fn product(name: &str, content: OutlineContent) -> OutlineProduct {
    OutlineProduct {
        name: name.into(),
        nth: 0,
        content,
    }
}

/// An assembly placing products by index at X.
fn assembly(name: &str, places: &[(usize, &str, f64)]) -> OutlineProduct {
    let places = places.iter().map(|(product, name, x)| PlacedProduct {
        name: (*name).into(),
        product: *product,
        location: at(*x),
        scale: Scale::default(),
    });
    product(name, OutlineContent::Assembly(places.collect()))
}

/// A file whose first product is its top.
fn file(products: Vec<OutlineProduct>) -> Outline {
    let roots = vec![PlacedProduct {
        name: String::new(),
        product: 0,
        location: IDENTITY,
        scale: Scale::default(),
    }];
    Outline {
        products,
        roots,
        size: [100.0; 3],
        corner: [0.0; 3],
        skipped: 0,
        missing_files: Vec::new(),
        misplaced: Vec::new(),
        damaged: Vec::new(),
        format: FileFormat::Step,
        bodies: 1,
        faces: 0,
    }
}

/// A rig of a plate and three screws.
fn rig() -> Outline {
    file(vec![
        assembly(
            "Rig",
            &[(1, "", 0.0), (2, "", 10.0), (2, "", 20.0), (2, "", 30.0)],
        ),
        part("Plate"),
        part("Screw"),
    ])
}

struct Imported {
    project: Project,
    top: DataId,
    outlines: HashMap<AttachmentId, Outline>,
    revision: u8,
}

impl Imported {
    fn new(outline: Outline) -> Self {
        let mut project = Project::new();
        let reg = modules::registry();
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let contents = Arc::new(Attachment::new(b"revision A".to_vec()));
        let file = Path::new("rig.step");
        let (_, top) = add_assembly(
            &view,
            &mut cb,
            &FolderPath::Root,
            file,
            contents,
            &outline,
            modeling_module::expression::LengthUnit::Millimeter,
        )
        .unwrap();
        project.apply_changes(cb, &reg).unwrap();
        Self {
            project,
            top,
            outlines: HashMap::from([(AttachmentId::of(b"revision A"), outline)]),
            revision: b'A',
        }
    }

    fn view(&self) -> ProjectView {
        self.project.create_view(&modules::registry()).unwrap()
    }

    fn change(&mut self, record: impl FnOnce(&ProjectView, &mut ChangeBuilder)) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        record(&view, &mut cb);
        let reg = modules::registry();
        self.project.apply_changes_in(cb, self.top, &reg).unwrap();
    }

    fn edit(&mut self, data: DataId, change: AssemblyTransaction) {
        self.change(|view, cb| {
            let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
            assembly.apply_persistent(change, cb);
        });
    }

    fn assembly(&self) -> Assembly {
        self.assembly_of(self.top)
    }

    fn assembly_of(&self, data: DataId) -> Assembly {
        let view = self.view();
        let assembly = view.open_data_by_id::<AssemblyModule>(data).unwrap();
        assembly.persistent.clone()
    }

    /// The instances of the document `name` in the top Assembly.
    fn placed(&self, name: &str) -> Vec<Instance> {
        let source = self.primary(name);
        let instances = self.assembly().instances().to_vec().into_iter();
        instances.filter(|i| i.source == source).collect()
    }

    fn primary(&self, name: &str) -> DataId {
        let view = self.view();
        let mut documents = view.documents();
        documents.find(|d| d.name() == name).expect(name).primary()
    }

    fn names(&self) -> Vec<String> {
        let view = self.view();
        let mut names: Vec<_> = view.documents().map(|d| d.name().into_owned()).collect();
        names.sort();
        names
    }

    fn plan(&self, new: &Outline, bytes: &[u8]) -> Result<Plan, PlanError> {
        let id = Attachment::new(bytes.to_vec()).id();
        Plan::of(&self.view(), self.top, &self.outlines, new, id)
    }

    /// Replaces the file, removing what `removes` picks, and returns what was planned.
    fn replace(&mut self, new: Outline, removes: impl Fn(&Gone) -> bool) -> Plan {
        self.replace_taking(new, removes, false)
    }

    /// Like [`Self::replace`], with the new file also for parts that `take` it over their own.
    fn replace_taking(
        &mut self,
        new: Outline,
        removes: impl Fn(&Gone) -> bool,
        take: bool,
    ) -> Plan {
        self.revision += 1;
        let bytes = [b"revision ".as_slice(), &[self.revision]].concat();
        let id = AttachmentId::of(&bytes);
        let plan = self.plan(&new, &bytes).unwrap();
        let gone = plan.gone.iter().filter(|gone| removes(gone));
        let own = plan.kept.iter().filter(|_| take);
        let picks = Picks {
            removed: gone.map(|gone| gone.what).collect(),
            taken: own.map(|k| (k.step.part, k.step.step)).collect(),
        };
        let kept = Revision::default();
        let revisions = vec![&kept; plan.steps(&picks.taken).count()];
        let contents = Arc::new(Attachment::new(bytes));
        self.change(|view, cb| {
            plan.record(view, cb, "rig_b.step", contents, &new, &revisions, &picks)
                .unwrap();
        });
        self.outlines.insert(id, new);
        plan
    }

    fn import(&self, name: &str) -> (String, Import) {
        let view = self.view();
        let data = view.open_data_by_id::<ModelingModule>(self.primary(name));
        let step = data.unwrap().persistent.steps()[0].clone();
        let ModelingOperation::Import(import) = step.operation else {
            panic!("the first step of {name} is no import");
        };
        (step.name, import)
    }
}

fn unused(gone: &Gone) -> bool {
    gone.used.is_none()
}

fn x_of(instances: &[Instance]) -> Vec<f64> {
    instances
        .iter()
        .map(|i| i.placement.translation[0])
        .collect()
}

fn moved_to(id: Uuid, x: f64) -> AssemblyTransaction {
    AssemblyTransaction::EditInstance {
        id,
        change: InstanceChange::SetPlacement(Placement {
            translation: [x, 5.0, 0.0],
            ..Placement::default()
        }),
    }
}

/// A joint with one snap picked, on the origin of `instance`.
fn joint_on(instance: Uuid) -> AssemblyTransaction {
    let origin = SnapGeometry::Origin { axis: WorldAxis::Z };
    AssemblyTransaction::AddJoint(Joint {
        id: Uuid::new_v4(),
        first: Some(Box::new(Snap::new(instance, origin, None))),
        ..Joint::default()
    })
}

#[test]
fn untouched_instances_follow_the_file_while_moved_and_joined_ones_stay() {
    let mut rig = Imported::new(rig());
    let screws = rig.placed("Screw");
    rig.edit(rig.top, moved_to(screws[1].id, 77.0));
    rig.edit(rig.top, joint_on(screws[2].id));
    let new = file(vec![
        assembly(
            "Rig",
            &[(1, "", 0.0), (2, "", 11.0), (2, "", 21.0), (2, "", 31.0)],
        ),
        part("Plate"),
        part("Screw"),
    ]);

    let plan = rig.replace(new, unused);

    assert_eq!((plan.moved, plan.stay), (1, 2));
    assert_eq!((plan.new_places, plan.new_parts), (0, 0));
    assert!(plan.gone.is_empty());
    let after = rig.placed("Screw");
    assert_eq!(x_of(&after), [11.0, 77.0, 30.0]);
    let ids = |instances: &[Instance]| instances.iter().map(|i| i.id).collect::<Vec<_>>();
    assert_eq!(ids(&after), ids(&screws));
    assert_eq!(rig.assembly().joints().len(), 1);
    let noted: Vec<f64> = after
        .iter()
        .map(|i| i.origin.as_ref().unwrap().placement.translation[0])
        .collect();
    assert_eq!(noted, [11.0, 21.0, 31.0], "what the file says is noted");
}

#[test]
fn every_part_and_the_assembly_read_the_new_file_and_one_undo_takes_it_back() {
    let mut rig = Imported::new(rig());
    let (step, old) = rig.import("Plate");
    assert_eq!(
        (step.as_str(), old.file_name.as_str()),
        ("rig.step", "rig.step")
    );
    let renamed = rig.primary("Screw");
    rig.change(|view, cb| {
        let screw = view.open_data_by_id::<ModelingModule>(renamed).unwrap();
        let rename = Rename {
            id: screw.persistent.steps()[0].id,
            new_name: "From the supplier".into(),
        };
        screw.apply_persistent(ModelingTransaction::Rename(rename), cb);
    });

    let plan = rig.replace(self::rig(), unused);

    assert_eq!(plan.replaced.len(), 2);
    let new = Attachment::new(b"revision B".to_vec()).id();
    let (step, import) = rig.import("Plate");
    assert_eq!(
        (step.as_str(), import.file_name.as_str()),
        ("rig_b.step", "rig_b.step")
    );
    assert_eq!((import.attachment, import.part), (new, old.part.clone()));
    assert_eq!(rig.import("Screw").0, "From the supplier");
    let assembly = rig.assembly();
    let [noted] = assembly.files() else {
        panic!("one file is noted");
    };
    assert_eq!(
        (noted.attachment, noted.file_name.as_str()),
        (new, "rig_b.step")
    );

    rig.project.undo_in(rig.top);
    assert_eq!(rig.import("Plate"), ("rig.step".into(), old.clone()));
    assert_eq!(rig.assembly().files()[0].attachment, old.attachment);
}

#[test]
fn a_new_part_gets_a_document_and_a_new_placement_an_instance() {
    let mut rig = Imported::new(rig());
    let new = file(vec![
        assembly(
            "Rig",
            &[
                (3, "", 5.0),
                (1, "", 0.0),
                (2, "", 10.0),
                (2, "", 20.0),
                (2, "", 30.0),
                (2, "", 40.0),
                (4, "", 50.0),
            ],
        ),
        part("Plate"),
        part("Screw"),
        part("Cover"),
        assembly("Hinge", &[(5, "", 0.0), (2, "", 1.0)]),
        part("Leaf"),
    ]);

    let plan = rig.replace(new, unused);

    assert_eq!((plan.new_parts, plan.new_places), (2, 3));
    assert_eq!((plan.moved, plan.stay), (0, 0), "nothing else moved");
    assert_eq!(
        rig.names(),
        ["Cover", "Hinge", "Leaf", "Plate", "Rig", "Screw"]
    );
    let screws = rig.placed("Screw");
    assert_eq!(x_of(&screws), [10.0, 20.0, 30.0, 40.0]);
    assert_eq!(screws[3].number, 4);
    assert!(screws[3].grounded);
    let hinge = rig.assembly_of(rig.primary("Hinge"));
    assert_eq!(hinge.instances()[1].source, rig.primary("Screw"));
    let view = rig.view();
    let folder = |name| {
        let owner = view.owner_of(rig.primary(name)).unwrap();
        view.open_document(owner).unwrap().path().unwrap().parent()
    };
    assert_eq!(folder("Cover"), folder("Plate"));
}

#[test]
fn a_placement_that_is_gone_goes_unless_it_was_moved_or_joined() {
    for joined in [false, true] {
        let mut rig = Imported::new(rig());
        let screws = rig.placed("Screw");
        if joined {
            rig.edit(rig.top, joint_on(screws[1].id));
        }
        // The one in the middle is gone, which shifts the others in the list.
        let new = file(vec![
            assembly("Rig", &[(1, "", 0.0), (2, "", 10.0), (2, "", 30.0)]),
            part("Plate"),
            part("Screw"),
        ]);

        let plan = rig.replace(new.clone(), unused);

        let [gone] = plan.gone.as_slice() else {
            panic!("one screw is gone: {:?}", plan.gone);
        };
        assert_eq!(
            gone.what,
            GoneItem::Instance {
                assembly: rig.top,
                instance: screws[1].id,
            }
        );
        assert_eq!(gone.used, joined.then_some(Use::MovedOrJoined));
        assert_eq!(plan.gone_parts(), 0);
        let left: &[f64] = if joined {
            &[10.0, 20.0, 30.0]
        } else {
            &[10.0, 30.0]
        };
        assert_eq!(x_of(&rig.placed("Screw")), left);
        if joined {
            assert_eq!(rig.placed("Screw")[1].origin, None);
            let again = rig.plan(&new, b"revision C").unwrap();
            assert!(again.gone.is_empty(), "it is the user's own now");
        }
    }
}

/// The rig without its screws.
fn plate_only() -> Outline {
    file(vec![assembly("Rig", &[(1, "", 0.0)]), part("Plate")])
}

#[test]
fn a_part_that_is_gone_goes_with_its_instances() {
    let mut rig = Imported::new(rig());
    let plan = rig.replace(plate_only(), unused);
    let [gone] = plan.gone.as_slice() else {
        panic!("the screw is gone: {:?}", plan.gone);
    };
    assert_eq!((gone.name.as_str(), gone.placed), ("Screw", 3));
    assert_eq!((gone.part, plan.gone_parts()), (true, 1));
    assert_eq!(rig.names(), ["Plate", "Rig"]);
    assert_eq!(rig.assembly().instances().len(), 1);
}

#[test]
fn a_part_that_is_gone_stays_while_the_user_needs_it() {
    type Need = (&'static str, fn(&mut Imported), Use);
    let needs: [Need; 3] = [
        (
            "placed elsewhere",
            |rig| {
                let screw = rig.primary("Screw");
                rig.change(|view, cb| {
                    let path = project::Path::new("/Winch".into()).unwrap();
                    let mut winch = view.create_document::<AssemblyModule>(cb, path);
                    let _ = winch.primary_data::<AssemblyModule>();
                });
                let winch = rig.primary("Winch");
                rig.change(|view, cb| {
                    add_instance(view, cb, winch, screw, Placement::default()).unwrap();
                });
            },
            Use::Placed(vec!["Winch".into()]),
        ),
        (
            "changed",
            |rig| {
                let screw = rig.primary("Screw");
                rig.change(|view, cb| {
                    let part = view.open_data_by_id::<ModelingModule>(screw).unwrap();
                    let mut second = part.persistent.steps()[0].clone();
                    second.id = Uuid::new_v4();
                    part.apply_persistent(
                        ModelingTransaction::Create(modeling_module::persistent_data::Create {
                            id: second.id,
                            before: None,
                            name: second.name,
                            operation: second.operation,
                            part_number: None,
                            folder: None,
                            joins_touching: true,
                        }),
                        cb,
                    );
                });
            },
            Use::Changed,
        ),
        (
            "moved",
            |rig| {
                let screw = rig.placed("Screw")[0].id;
                rig.edit(rig.top, moved_to(screw, 90.0));
            },
            Use::MovedOrJoined,
        ),
    ];
    for (need, change, used) in needs {
        let mut rig = Imported::new(rig());
        change(&mut rig);
        let plan = rig.replace(plate_only(), unused);
        let listed: Vec<_> = plan.gone.iter().map(|gone| gone.used.clone()).collect();
        assert_eq!(listed, [Some(used)], "{need}");
        assert!(rig.names().contains(&"Screw".into()), "{need}");
        assert_eq!(rig.placed("Screw").len(), 3, "{need}");
        let origins = rig.placed("Screw").into_iter().filter_map(|i| i.origin);
        assert_eq!(origins.count(), 0, "{need}: the file no longer places them");
        assert_eq!(
            rig.import("Screw").1.file_name,
            "rig.step",
            "{need}: it keeps its file"
        );
    }
}

#[test]
fn a_renamed_part_is_one_gone_and_one_new() {
    let mut rig = Imported::new(rig());
    let new = file(vec![
        assembly(
            "Rig",
            &[(1, "", 0.0), (2, "", 10.0), (2, "", 20.0), (2, "", 30.0)],
        ),
        part("Plate"),
        part("Bolt"),
    ]);
    let plan = rig.replace(new, unused);
    assert_eq!((plan.new_parts, plan.gone_parts()), (1, 1));
    assert_eq!(rig.names(), ["Bolt", "Plate", "Rig"]);
    assert_eq!(x_of(&rig.placed("Bolt")), [10.0, 20.0, 30.0]);
}

/// A rig placing a leg of a foot and a bolt twice.
fn with_legs(foot: f64) -> Outline {
    file(vec![
        assembly("Rig", &[(1, "left", 0.0), (1, "right", 100.0)]),
        assembly("Leg", &[(2, "", foot), (3, "", 5.0)]),
        part("Foot"),
        part("Bolt"),
    ])
}

#[test]
fn a_nested_assembly_follows_too_and_can_be_replaced_alone() {
    let mut rig = Imported::new(with_legs(0.0));
    let leg = rig.primary("Leg");
    let plan = rig.replace(with_legs(7.0), unused);
    assert_eq!((plan.moved, plan.replaced.len()), (1, 2));
    assert_eq!(x_of(rig.assembly_of(leg).instances()), [7.0, 5.0]);

    rig.top = leg;
    let plan = rig.replace(with_legs(9.0), unused);
    assert_eq!(plan.moved, 1);
    assert_eq!(x_of(rig.assembly().instances()), [9.0, 5.0]);

    let lacks = rig.plan(&plate_only(), b"revision C").unwrap_err();
    assert_eq!(lacks, PlanError::NoAssembly("Leg".into()));
}

#[test]
fn what_the_user_removed_stays_removed() {
    let mut rig = Imported::new(rig());
    let screw = rig.placed("Screw")[1].id;
    rig.edit(rig.top, AssemblyTransaction::RemoveInstance(screw));
    let plan = rig.replace(self::rig(), unused);
    assert_eq!((plan.new_places, plan.gone.len()), (0, 0));
    assert_eq!(x_of(&rig.placed("Screw")), [10.0, 30.0]);
}

#[test]
fn a_part_whose_last_instance_the_user_removed_does_not_come_back() {
    let mut rig = Imported::new(rig());
    let plate = rig.placed("Plate")[0].id;
    rig.edit(rig.top, AssemblyTransaction::RemoveInstance(plate));
    let plan = rig.replace(self::rig(), unused);
    assert_eq!((plan.new_places, plan.new_parts), (0, 0));
    assert_eq!(rig.names(), ["Plate", "Rig", "Screw"]);
    assert!(rig.placed("Plate").is_empty());

    let mut rig = Imported::new(with_legs(0.0));
    let leg = rig.primary("Leg");
    let foot = rig.assembly_of(leg).instances()[0].id;
    rig.edit(leg, AssemblyTransaction::RemoveInstance(foot));
    let plan = rig.replace(with_legs(7.0), unused);
    assert_eq!((plan.new_places, plan.new_parts), (0, 0));
    assert_eq!(rig.names(), ["Bolt", "Foot", "Leg", "Rig"]);
    assert_eq!(x_of(rig.assembly_of(leg).instances()), [5.0]);
}

/// The rig with legs, each with a toe at X.
fn with_toes(toe: f64) -> Outline {
    file(vec![
        assembly("Rig", &[(1, "left", 0.0), (1, "right", 100.0)]),
        assembly("Leg", &[(2, "", 0.0), (3, "", 5.0), (4, "", toe)]),
        part("Foot"),
        part("Bolt"),
        part("Toe"),
    ])
}

#[test]
fn a_nested_assembly_replaced_alone_is_compared_with_its_own_file() {
    let mut rig = Imported::new(with_legs(0.0));
    let (top, leg) = (rig.top, rig.primary("Leg"));
    rig.top = leg;
    let plan = rig.replace(with_toes(9.0), unused);
    assert_eq!((plan.new_places, plan.new_parts), (1, 1));

    rig.top = top;
    let plan = rig.replace(with_toes(11.0), unused);
    assert_eq!((plan.new_places, plan.new_parts), (0, 0));
    assert_eq!((plan.moved, plan.gone.len()), (1, 0));
    assert_eq!(rig.names(), ["Bolt", "Foot", "Leg", "Rig", "Toe"]);
    assert_eq!(x_of(rig.assembly_of(leg).instances()), [0.0, 5.0, 11.0]);
    let files = [rig.assembly(), rig.assembly_of(leg)].map(|a| a.files()[0].attachment);
    assert_eq!(files[0], files[1]);
    assert_eq!(rig.import("Toe").1.attachment, files[0]);
}

#[test]
fn a_part_with_a_file_that_names_it_differently_keeps_it_unless_the_user_says_so() {
    for take in [false, true] {
        let mut rig = Imported::new(rig());
        let plate = rig.primary("Plate");
        rig.change(|view, cb| {
            let part = view.open_data_by_id::<ModelingModule>(plate).unwrap();
            let new = Import {
                attachment: cb.add_attachment(b"plate".to_vec()),
                file_name: "plate_v2.step".into(),
                placed_as_written: true,
                part: Some(FilePart {
                    product: "Plate v2".into(),
                    nth: 0,
                    scale: Scale::default(),
                }),
                names: None,
                format: FileFormat::Step,
            };
            let edit = ModelingTransaction::Edit {
                step_id: part.persistent.steps()[0].id,
                change: ModelingChange::Import(ImportChange::ReplaceFile(new)),
            };
            part.apply_persistent(edit, cb);
        });

        let plan = rig.replace_taking(self::rig(), unused, take);

        let [kept] = plan.kept.as_slice() else {
            panic!("the plate has a file of its own: {:?}", plan.kept);
        };
        let own = &kept.step.replacement.import.file_name;
        assert_eq!(
            (kept.name.as_str(), own.as_str()),
            ("Plate", "plate_v2.step")
        );
        assert_eq!(plan.replaced.len(), 1, "the screw follows");
        let import = rig.import("Plate").1;
        let part = import.part.unwrap().product;
        let expected = if take {
            ("rig_b.step", "Plate")
        } else {
            ("plate_v2.step", "Plate v2")
        };
        assert_eq!((import.file_name.as_str(), part.as_str()), expected);
        assert_eq!(rig.names(), ["Plate", "Rig", "Screw"]);
    }
}

#[test]
fn a_nested_assembly_with_a_file_of_its_own_takes_its_name_from_a_whole_rig() {
    let mut rig = Imported::new(with_legs(0.0));
    rig.top = rig.primary("Leg");
    let alone = file(vec![
        assembly("Leg", &[(1, "", 3.0), (2, "", 5.0)]),
        part("Foot"),
        part("Bolt"),
    ]);
    assert_eq!(rig.replace(alone, unused).moved, 1);

    let plan = rig.replace(with_toes(9.0), unused);

    assert_eq!((plan.new_places, plan.new_parts), (1, 1));
    assert_eq!((plan.moved, plan.gone.len()), (1, 0));
    assert_eq!(x_of(rig.assembly().instances()), [0.0, 5.0, 9.0]);
    assert_eq!(rig.names(), ["Bolt", "Foot", "Leg", "Rig", "Toe"]);
    let part = rig.assembly().files()[0].part.clone();
    assert_eq!(part.unwrap().product, "Leg");
}

#[test]
fn a_whole_file_with_another_name_takes_the_place_of_the_whole_one() {
    let mut rig = Imported::new(rig());
    let mut renamed = self::rig();
    renamed.products[0].name = "Rig B".into();
    let plan = rig.replace(renamed, unused);
    assert_eq!((plan.new_places, plan.moved, plan.gone.len()), (0, 0, 0));
    let part = rig.assembly().files()[0].part.clone();
    assert_eq!(part.unwrap().product, "Rig B");
}

#[test]
fn what_two_assemblies_place_stays_while_one_of_them_does() {
    let rig = Imported::new(file(vec![
        assembly("Rig", &[(1, "", 0.0), (2, "", 50.0), (4, "", 90.0)]),
        assembly("Leg", &[(3, "", 0.0)]),
        assembly("Arm", &[(3, "", 0.0)]),
        part("Foot"),
        part("Beam"),
    ]));
    let beam = file(vec![assembly("Rig", &[(1, "", 90.0)]), part("Beam")]);
    let plan = rig.plan(&beam, b"beam").unwrap();
    let item = |name: &str| plan.gone.iter().find(|gone| gone.name == name).unwrap();
    let [leg, arm, foot] = ["Leg", "Arm", "Foot"].map(|name| item(name).what);
    let removed = |chosen: &[(GoneItem, bool)]| {
        let removed = plan.removed(chosen);
        [leg, arm, foot].map(|item| removed.contains(&item))
    };

    assert_eq!(removed(&[]), [true; 3]);
    assert_eq!(removed(&[(arm, false)]), [true, false, false]);
    assert_eq!(removed(&[(arm, false), (leg, true)]), [true, false, false]);
    assert_eq!(removed(&[(arm, false), (foot, true)]), [true, false, true]);
    assert_eq!(removed(&[(foot, true), (arm, false)]), [true, false, false]);
    assert_eq!(removed(&[(arm, true), (leg, true)]), [true; 3]);
    assert_eq!(removed(&[(foot, false)]), [true, true, false]);
}

#[test]
fn a_renamed_instance_counts_as_changed() {
    let mut rig = Imported::new(rig());
    let screw = rig.placed("Screw")[0].id;
    let change = InstanceChange::Rename("Set screw".into());
    rig.edit(
        rig.top,
        AssemblyTransaction::EditInstance { id: screw, change },
    );
    let plan = rig.plan(&plate_only(), b"plate").unwrap();
    assert_eq!(plan.gone[0].used, Some(Use::Changed));
}

/// The first of two screws without names had a number no placement can have, which was read as it
/// was once and as the origin now, where the other one lies.
#[test]
fn a_repaired_placement_is_not_taken_for_the_one_it_was_read_at() {
    let screws = |x: f64| {
        file(vec![
            assembly("Rig", &[(1, "", x), (1, "", 0.0)]),
            part("Screw"),
        ])
    };
    let mut rig = Imported::new(screws(2e11));
    for outline in rig.outlines.values_mut() {
        *outline = screws(0.0);
    }
    let before = rig.assembly();
    let [first, second] = before.instances() else {
        panic!("the file places two screws");
    };
    rig.edit(rig.top, joint_on(second.id));

    let plan = rig.replace(screws(20.0), unused);

    assert_eq!((plan.moved, plan.stay, plan.new_places), (1, 0, 0));
    let moved = rig.assembly();
    assert_eq!(x_of(moved.instances()), [20.0, 0.0]);
    let ids: Vec<_> = moved.instances().iter().map(|i| i.id).collect();
    assert_eq!(ids, [first.id, second.id]);
    let noted = moved.instances().iter().map(|i| {
        let origin = i.origin.as_ref().unwrap();
        (origin.nth, origin.placement.translation[0])
    });
    assert_eq!(noted.collect::<Vec<_>>(), [(0, 20.0), (1, 0.0)]);
    rig.project.undo_in(rig.top);
    assert_eq!(x_of(rig.assembly().instances()), [2e11, 0.0]);
}

/// The new file still has the number the first screw was left at the origin for, where the second
/// one lies.
#[test]
fn a_placement_damaged_in_both_files_keeps_its_instance_apart_from_the_one_at_the_origin() {
    let screws = |x: f64| {
        file(vec![
            assembly("Rig", &[(1, "", x), (1, "", 0.0)]),
            part("Screw"),
        ])
    };
    let mut rig = Imported::new(screws(2e11));
    for outline in rig.outlines.values_mut() {
        *outline = screws(0.0);
    }
    let ids = |rig: &Imported| -> Vec<(Uuid, u32)> {
        let assembly = rig.assembly();
        let instances = assembly.instances().iter();
        let nth = |i: &Instance| i.origin.as_ref().unwrap().nth;
        instances.map(|i| (i.id, nth(i))).collect()
    };
    let before = ids(&rig);

    rig.replace(screws(0.0), unused);
    assert_eq!(ids(&rig), before);
    assert_eq!(x_of(rig.assembly().instances()), [0.0, 0.0]);

    rig.replace(screws(20.0), unused);
    assert_eq!(ids(&rig), before);
    assert_eq!(x_of(rig.assembly().instances()), [20.0, 0.0]);
}
