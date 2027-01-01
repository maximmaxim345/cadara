//! The main assembly of a project comes first on its page and stands for it on its card.
#![cfg(debug_driver)]

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::AssemblyModule;
use cadara_lib::example::PROJECT_LOG;
use cadara_lib::harness::ShellHarness;
use drawing_module::DrawingModule;
use modeling_module::expression::ParameterOverrides;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use std::path::Path;
use uuid::Uuid;
use workspace_kit::document_order::Group;
use workspace_kit::ui::library::{scan, Listing, ProjectCard, Reads};

const NAME: &str = "Machine";

fn instance_of(source: DataId) -> Instance {
    Instance {
        id: Uuid::new_v4(),
        source,
        target: InstanceTarget::Whole,
        name: String::new(),
        number: 1,
        placement: Placement::default(),
        grounded: true,
        expressions: Default::default(),
        overrides: ParameterOverrides::new(),
        origin: None,
        flexible: None,
    }
}

struct Fixture {
    reg: ModuleRegistry,
    project: Project,
}

impl Fixture {
    fn new() -> Self {
        Self {
            reg: modules::registry(),
            project: Project::new(),
        }
    }

    fn change<T>(&mut self, plan: impl FnOnce(&ProjectView, &mut ChangeBuilder) -> T) -> T {
        let view = self.project.create_view(&self.reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let planned = plan(&view, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
        planned
    }

    fn document<M: module::Module>(&mut self, path: &str) -> DataId {
        self.change(|view, cb| {
            view.create_document::<M>(cb, path.try_into().unwrap())
                .primary
        })
    }

    fn part(&mut self, path: &str) -> DataId {
        self.document::<ModelingModule>(path)
    }

    fn assembly(&mut self, path: &str, sources: &[DataId]) -> DataId {
        let assembly = self.document::<AssemblyModule>(path);
        for source in sources {
            self.place(assembly, *source);
        }
        assembly
    }

    fn place(&mut self, assembly: DataId, source: DataId) {
        let instance = instance_of(source);
        self.change(|view, cb| {
            view.open_data_by_id::<AssemblyModule>(assembly)
                .unwrap()
                .apply_persistent(AssemblyTransaction::AddInstance(instance), cb);
        });
    }

    /// A part with the steps of one of the example project, so it has a picture.
    fn modeled_part(&mut self, path: &str) -> DataId {
        let part = self.part(path);
        let example = storage::files::deserialize_project(PROJECT_LOG, &self.reg).unwrap();
        let example = example.create_view(&self.reg).unwrap();
        let steps = example
            .documents()
            .filter_map(|d| {
                let part = example.open_data_by_id::<ModelingModule>(d.primary())?;
                Some(part.persistent.steps().to_vec())
            })
            .min_by_key(Vec::len)
            .expect("the example holds a part");
        self.change(|view, cb| {
            let part = view.open_data_by_id::<ModelingModule>(part).unwrap();
            for step in &steps {
                let create = Create {
                    id: step.id,
                    before: None,
                    name: step.name.clone(),
                    operation: step.operation.clone(),
                    part_number: step.part_number,
                    folder: None,
                    joins_touching: true,
                };
                part.apply_persistent(ModelingTransaction::Create(create), cb);
            }
        });
        part
    }

    fn write(&self, root: &Path) {
        let folder = root.join(NAME);
        std::fs::create_dir_all(&folder).unwrap();
        let log = storage::layout::log_path(&folder);
        storage::files::write_project(&log, &self.project, &self.reg).unwrap();
    }

    /// The card of the stored project as a listing reads it, without opening it.
    fn card(&self) -> ProjectCard {
        let root = std::env::temp_dir().join(format!("cadara-main-{}", Uuid::new_v4()));
        self.write(&root);
        let user = project::UserId::local();
        let list = || scan(&root, &self.reg, user, &Listing::default(), &[], Reads::Now);
        let read = list().projects.remove(0);
        assert_eq!(list().projects[0], read, "the kept card says the same");
        std::fs::remove_dir_all(&root).unwrap();
        read
    }

    /// The app on its first page, listing the project.
    fn shell(&self) -> ShellHarness {
        let root = std::env::temp_dir().join(format!("cadara-main-{}", Uuid::new_v4()));
        self.write(&root);
        let mut shell = ShellHarness::with_projects(&root);
        std::fs::remove_dir_all(&root).unwrap();
        shell.resize(1440.0, 900.0);
        shell
    }
}

fn main_of(card: &ProjectCard) -> &str {
    &card.main_document().expect("it holds documents").name
}

fn group(card: &ProjectCard, name: &str) -> Group {
    let document = card.documents.shown().iter().find(|d| d.name == name);
    document.expect("the project holds it").group
}

/// The names among `names` as the page lists them from the top.
fn listed(shell: &ShellHarness, names: &[&str]) -> Vec<String> {
    let texts = shell.texts().into_iter();
    texts
        .filter(|text| names.contains(&text.as_str()))
        .collect()
}

/// Four levels: Z line places M cell, which places A arm, which places parts.
fn nested() -> Fixture {
    let mut f = Fixture::new();
    let bolt = f.part("/Bolt");
    let plate = f.part("/plate");
    let arm = f.assembly("/A arm", &[bolt, plate]);
    let cell = f.assembly("/M cell", &[arm]);
    f.assembly("/Z line", &[cell]);
    f.document::<DrawingModule>("/A drawing");
    f
}

const NESTED: [&str; 6] = ["Z line", "A arm", "M cell", "Bolt", "plate", "A drawing"];

#[test]
fn the_assembly_no_other_places_is_the_main_one() {
    let card = nested().card();
    assert_eq!(main_of(&card), "Z line");
    assert_eq!(group(&card, "Z line"), Group::MainAssembly);
    assert_eq!(group(&card, "M cell"), Group::Assembly);
    assert_eq!(group(&card, "A arm"), Group::Assembly);
}

#[test]
fn the_page_lists_main_assemblies_then_assemblies_parts_and_drawings() {
    let f = nested();
    let mut shell = f.shell();
    shell.msg("openproject:0");
    assert_eq!(listed(&shell, &NESTED), NESTED);

    shell.msg("filter:a");
    let left = ["A arm", "plate", "A drawing"];
    assert_eq!(listed(&shell, &left), left, "the filter keeps the order");
}

#[test]
fn a_drawing_of_an_assembly_leaves_it_the_main_one() {
    let mut shell = nested().shell();
    shell.msg("openproject:0");
    shell.double_click_text("Z line");
    shell.settle();
    shell.msg("newdrawing");
    shell.settle();
    shell.msg("closetab:2");
    shell.msg("closetab:1");
    shell.msg("home");
    shell.msg("openproject:0");
    assert_eq!(listed(&shell, &NESTED), NESTED);
}

#[test]
fn of_two_main_assemblies_the_one_that_holds_more_stands_for_the_project() {
    let mut f = Fixture::new();
    let [a, b, c] = ["/A", "/B", "/C"].map(|path| f.part(path));
    let inner = f.assembly("/Inner", &[a, b, c]);
    f.assembly("/Outer", &[inner]);
    f.assembly("/Jig", &[a, b]);
    let card = f.card();
    assert_eq!(group(&card, "Jig"), Group::TopAssembly);
    assert_eq!(main_of(&card), "Outer", "it holds more through another");

    let mut shell = f.shell();
    shell.msg("openproject:0");
    let all = ["Outer", "Jig", "Inner", "A", "B", "C"];
    assert_eq!(listed(&shell, &all), all, "the page lists it first");
}

#[test]
fn a_part_placed_many_times_counts_once() {
    let mut f = Fixture::new();
    let [a, b] = ["/A", "/B"].map(|path| f.part(path));
    f.assembly("/Row of one", &[a, a, a, a]);
    f.assembly("/Two kinds", &[a, b]);
    assert_eq!(main_of(&f.card()), "Two kinds");
}

#[test]
fn of_equal_main_assemblies_the_first_by_name_stands_for_the_project_after_any_edit() {
    let mut f = Fixture::new();
    let part = f.part("/Part");
    let b = f.assembly("/B", &[part]);
    f.assembly("/A", &[part]);
    assert_eq!(main_of(&f.card()), "A");
    // Edits are told apart by the second.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    f.place(b, part);
    assert_eq!(main_of(&f.card()), "A");
}

#[test]
fn an_assembly_placed_only_on_another_branch_stays_a_main_one() {
    let mut f = Fixture::new();
    let part = f.part("/Part");
    let arm = f.assembly("/Arm", &[part]);
    let robot = f.assembly("/Robot", &[]);
    let other = project::BranchId::new();
    f.project.create_branch(other, "Other", &f.reg).unwrap();
    f.place(robot, arm);
    f.project.open_branch(project::BranchId::main());

    let card = f.card();
    assert_eq!(group(&card, "Arm"), Group::MainAssembly);
    assert_eq!(main_of(&card), "Arm");

    f.project.open_branch(other);
    let card = f.card();
    assert_eq!(group(&card, "Arm"), Group::Assembly);
    assert_eq!(main_of(&card), "Robot");
}

#[test]
fn assemblies_placing_each_other_leave_the_part_edited_last_to_stand_for_the_project() {
    let mut f = Fixture::new();
    let a = f.assembly("/A", &[]);
    let b = f.assembly("/B", &[a]);
    f.place(a, b);
    let card = f.card();
    assert_eq!(group(&card, "A"), Group::Assembly);
    assert!(card.main_assembly().is_none() && card.main_document().is_some());
}

#[test]
fn a_finished_picture_or_an_edit_moves_no_row() {
    let mut shell = nested().shell();
    shell.msg("openproject:0");
    shell.render_thumbnails();
    assert_eq!(listed(&shell, &NESTED), NESTED, "after the pictures");
    shell.double_click_text("plate");
    shell.workspace_msg("addparam:height=5");
    shell.msg("closetab:1");
    shell.msg("home");
    shell.msg("openproject:0");
    assert_eq!(listed(&shell, &NESTED), NESTED, "after an edit");
}

/// What the card shows while its thumbnails render, each picture once in a row.
fn pictures_while_rendering(shell: &mut ShellHarness, name: &str) -> Vec<Option<String>> {
    let mut seen = vec![shell.card_picture(name)];
    while shell.render_next_thumbnail().is_some() {
        seen.push(shell.card_picture(name));
    }
    seen.dedup();
    seen
}

#[test]
fn the_card_of_the_example_changes_its_picture_once_on_the_first_launch() {
    for parts_first in [false, true] {
        let mut shell = ShellHarness::first_launch();
        shell.resize(1440.0, 900.0);
        if parts_first {
            shell.build_parts_first();
        }
        let seen = pictures_while_rendering(&mut shell, "Examples");
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert_eq!(seen[0], None);
        let reg = modules::registry();
        let user = project::UserId::local();
        let listing = scan(
            shell.projects_dir(),
            &reg,
            user,
            &Listing::default(),
            &[],
            Reads::Now,
        );
        let main = listing.projects[0].main_assembly();
        let main = main.expect("the example holds an assembly");
        assert_eq!(seen[1].as_ref(), Some(&main.name));
    }
}

#[test]
fn the_main_document_gets_the_first_picture_of_a_project() {
    let mut shell = ShellHarness::first_launch();
    shell.resize(1440.0, 900.0);
    shell.render_next_thumbnail().expect("one waits");
    let shown = shell.card_picture("Examples");
    assert!(shown.is_some(), "it was the picture the card waits for");
}

#[test]
fn the_card_of_a_project_of_parts_changes_its_picture_once() {
    let mut f = Fixture::new();
    for path in ["/A", "/B", "/C"] {
        f.modeled_part(path);
    }
    let mut shell = f.shell();
    shell.msg("openproject:0");
    shell.msg("home");
    let seen = pictures_while_rendering(&mut shell, NAME);
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!(seen[0], None);
}

#[test]
fn a_main_assembly_without_a_picture_leaves_the_card_to_a_part_once_that_is_known() {
    let mut f = Fixture::new();
    f.modeled_part("/Older");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    f.modeled_part("/Newer");
    f.assembly("/Nothing", &[]);
    let mut shell = f.shell();
    shell.msg("openproject:0");
    shell.msg("home");
    let seen = pictures_while_rendering(&mut shell, NAME);
    assert_eq!(seen, [None, Some("Newer".to_owned())]);

    shell.restart();
    shell.resize(1440.0, 900.0);
    assert_eq!(shell.card_picture(NAME).as_deref(), Some("Newer"));
    assert_eq!(shell.render_next_thumbnail(), None, "all of it is known");
}

#[test]
fn a_first_assembly_takes_the_card_over_once_its_picture_is_there() {
    let mut f = Fixture::new();
    let part = f.modeled_part("/Part");
    let mut shell = f.shell();
    shell.render_next_thumbnail();
    assert_eq!(shell.card_picture(NAME).as_deref(), Some("Part"));

    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    let mut assembly = None;
    shell.change_project(|view, cb| {
        let whole = view.create_document::<AssemblyModule>(cb, "/Whole".try_into().unwrap());
        assembly = Some(whole.primary);
    });
    let place = AssemblyTransaction::AddInstance(instance_of(part));
    shell.change_assembly(assembly.expect("it was made"), place);
    shell.msg("home");
    assert_eq!(
        shell.card_picture(NAME).as_deref(),
        Some("Part"),
        "the last picture stays until the new one is there"
    );
    shell.quit();
    shell.restart();
    shell.resize(1440.0, 900.0);
    assert_eq!(
        shell.card_picture(NAME).as_deref(),
        Some("Part"),
        "also after a restart"
    );
    while shell.render_next_thumbnail().is_some() {}
    assert_eq!(shell.card_picture(NAME).as_deref(), Some("Whole"));
}

#[test]
fn the_search_lists_a_whole_name_first_and_then_assemblies_before_parts() {
    let mut f = Fixture::new();
    let part = f.part("/Arm bolt");
    f.part("/Frame arm");
    let arm = f.assembly("/Robot arm", &[part]);
    f.assembly("/Zero arm", &[arm]);
    f.part("/Arm");
    let mut shell = f.shell();
    shell.msg("search:arm");
    let found = ["Arm", "Zero arm", "Robot arm", "Arm bolt", "Frame arm"];
    assert_eq!(listed(&shell, &found), found);
}

#[test]
fn the_search_lists_an_inline_part_first_when_its_whole_name_was_typed() {
    let mut f = Fixture::new();
    let host = f.assembly("/Cabinet", &[]);
    let data = serde_json::from_value(serde_json::json!(Uuid::new_v4())).unwrap();
    let part = assembly_module::assembly::InlinePart {
        data,
        name: "Arm".into(),
    };
    f.change(|view, cb| {
        let host = view.open_data_by_id::<AssemblyModule>(host).unwrap();
        host.apply_persistent(AssemblyTransaction::AddInlinePart(part), cb);
    });
    let frames = ["Arm A", "Arm B", "Arm C", "Arm D", "Arm E"];
    for name in frames {
        f.assembly(&format!("/{name}"), &[]);
    }
    let mut shell = f.shell();
    shell.msg("search:arm");
    let all = [
        "Arm in Cabinet",
        "Arm A",
        "Arm B",
        "Arm C",
        "Arm D",
        "Arm E",
    ];
    assert_eq!(listed(&shell, &all), all[..5]);
}
