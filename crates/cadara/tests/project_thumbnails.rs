//! Every row of the Projects page shows what its document builds to, also after deletes and
//! their Undo there.
#![cfg(debug_driver)]

use assembly_module::assembly::{AssemblyTransaction, Instance, InstanceTarget};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use modeling_module::expression::ParameterOverrides;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::placement::Placement;
use modeling_module::ModelingModule;
use project::{ChangeBuilder, DataId, ModuleRegistry, Project, ProjectView};
use uuid::Uuid;

struct Fixture {
    reg: ModuleRegistry,
    project: Project,
}

impl Fixture {
    fn change<T>(&mut self, plan: impl FnOnce(&ProjectView, &mut ChangeBuilder) -> T) -> T {
        let view = self.project.create_view(&self.reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let planned = plan(&view, &mut cb);
        self.project.apply_changes(cb, &self.reg).unwrap();
        planned
    }

    /// A Part document holding a block of `width` by 1 by 1.
    fn block(&mut self, path: &str, width: f64) -> DataId {
        let part = self.change(|view, cb| {
            view.create_document::<ModelingModule>(cb, path.try_into().unwrap())
                .primary
        });
        self.model_block(part, width);
        part
    }

    /// Models a block of `width` by 1 by 1 in the empty `part`.
    fn model_block(&mut self, part: DataId, width: f64) {
        let corners = [(0.0, 0.0), (width, 0.0), (width, 1.0), (0.0, 1.0)];
        let sketch = Sketch {
            plane: SketchPlane::World(Plane::XY),
            points: corners
                .iter()
                .zip(100u128..)
                .map(|((x, y), id)| {
                    let point = SketchPoint {
                        pos: Point2D::new(*x, *y),
                        fixed: false,
                    };
                    (Uuid::from_u128(id), point)
                })
                .collect(),
            entities: (0..4u128)
                .map(|i| {
                    let line = SketchEntity::Line {
                        start: Uuid::from_u128(100 + i),
                        end: Uuid::from_u128(100 + (i + 1) % 4),
                    };
                    (Uuid::from_u128(110 + i), line)
                })
                .collect(),
            ..Sketch::default()
        };
        let extrude = Extrude {
            sketch_id: Uuid::from_u128(1),
            extent: ExtrudeExtent::Blind { depth: 1.0 },
            picked_mode: Some(ExtrudeMode::Add),
            regions: RegionSelection::All,
            faces: Vec::new(),
            faces_oriented: true,
            ends_on_plane: true,
            owns_faces: false,
            taper: 0.0,
        };
        for (id, operation) in [
            (1, ModelingOperation::Sketch(sketch)),
            (2, ModelingOperation::Extrude(extrude)),
        ] {
            self.change(|view, cb| {
                let create = ModelingTransaction::Create(Create {
                    id: Uuid::from_u128(id),
                    before: None,
                    name: format!("Step {id}"),
                    operation,
                    part_number: None,
                    folder: None,
                    joins_touching: false,
                });
                view.open_data_by_id::<ModelingModule>(part)
                    .unwrap()
                    .apply_persistent(create, cb);
            });
        }
    }

    /// An Assembly document placing `sources` one above the other.
    fn assembly(&mut self, path: &str, sources: &[DataId]) -> DataId {
        let assembly = self.change(|view, cb| {
            view.create_document::<AssemblyModule>(cb, path.try_into().unwrap())
                .primary
        });
        for (source, number) in sources.iter().zip(1u8..) {
            self.change(|view, cb| {
                let instance = Instance {
                    id: Uuid::from_u128(number.into()),
                    source: *source,
                    target: InstanceTarget::Whole,
                    name: String::new(),
                    number: 1,
                    placement: Placement {
                        translation: [0.0, 0.0, 2.0 * f64::from(number)],
                        rotation_deg: [0.0; 3],
                    },
                    grounded: true,
                    expressions: Default::default(),
                    overrides: ParameterOverrides::new(),
                    origin: None,
                    flexible: None,
                };
                view.open_data_by_id::<AssemblyModule>(assembly)
                    .unwrap()
                    .apply_persistent(AssemblyTransaction::AddInstance(instance), cb);
            });
        }
        assembly
    }
}

/// The documents of [`table`], in the order the driver counts them.
const ALL: [&str; 5] = ["Foot", "Holder", "Stand", "Table", "Top"];

/// The page of a project whose `Table` places `Top` and the assembly `Stand` of the folder
/// `Legs`, which places `Holder`, `Foot` of that folder and an inline part.
fn table() -> ShellHarness {
    let mut f = Fixture {
        reg: modules::registry(),
        project: Project::new(),
    };
    let top = f.block("/Top", 4.0);
    let holder = f.block("/Holder", 1.0);
    let foot = f.block("/Legs/Foot", 2.0);
    let stand = f.assembly("/Legs/Stand", &[holder, foot]);
    f.assembly("/Table", &[top, stand]);
    let beside = Placement {
        translation: [5.0, 0.0, 0.0],
        rotation_deg: [0.0; 3],
    };
    let inline =
        f.change(|view, cb| assembly_module::new_inline_part(view, cb, stand, beside).unwrap());
    f.model_block(inline, 3.0);

    let mut shell = ShellHarness::new();
    shell.resize(1440.0, 900.0);
    shell.msg("newproject:Personal");
    shell.msg("save");
    let folder = shell.projects_dir().join("New project");
    storage::files::write_project(&storage::layout::log_path(&folder), &f.project, &f.reg).unwrap();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    shows(&mut shell, &ALL, "at the start");
    shell
}

/// Renders what the shell asked for and checks that the page lists `documents`, each with the
/// thumbnail of what it builds to.
fn shows(shell: &mut ShellHarness, documents: &[&str], when: &str) {
    shell.render_thumbnails();
    let expected = documents.iter().map(|name| ((*name).to_owned(), true));
    assert_eq!(shell.thumbnails(), expected.collect(), "{when}");
}

/// Runs `delete`, which leaves the documents `left`, then its Undo and Redo.
fn delete_undo_redo(shell: &mut ShellHarness, delete: &str, left: &[&str]) {
    shell.msg(delete);
    shell.msg("confirmdel");
    shows(shell, left, "after the delete");
    shell.msg("undo");
    shows(shell, &ALL, "after its Undo");
    shell.msg("redo");
    shows(shell, left, "after its Redo");
}

#[test]
fn deleting_a_part_updates_the_assemblies_placing_it_directly_and_through_another() {
    delete_undo_redo(&mut table(), "deldoc:1", &["Foot", "Stand", "Table", "Top"]);
}

#[test]
fn deleting_a_folder_updates_the_assembly_placing_a_document_in_it() {
    delete_undo_redo(&mut table(), "delfolder:Legs", &["Holder", "Table", "Top"]);
}

#[test]
fn deleting_an_inline_part_updates_its_assembly_and_the_one_placing_that() {
    delete_undo_redo(&mut table(), "delinline:0", &ALL);
}

#[test]
fn an_assembly_left_with_nothing_loses_its_thumbnail() {
    let mut shell = table();
    shell.msg("deldoc:4");
    shell.msg("confirmdel");
    shell.msg("delfolder:Legs");
    shell.msg("confirmdel");
    shows(&mut shell, &["Holder", "Table"], "with nothing to place");
    shell.msg("undo");
    shell.msg("undo");
    shows(&mut shell, &ALL, "after both Undos");
}

#[test]
fn an_assembly_in_a_tab_behind_the_page_updates_too() {
    let mut shell = table();
    shell.msg("opendoc:3");
    shell.msg("tab:0");
    shell.msg("opendoc:1");
    shell.msg("tab:0");
    shows(&mut shell, &ALL, "with both tabs open");
    delete_undo_redo(&mut shell, "deldoc:1", &["Foot", "Stand", "Table", "Top"]);
}

#[test]
fn a_delete_in_another_window_updates_the_rows_once_joined() {
    let mut shell = table();
    let mut other = shell.another_window();
    other.resize(1440.0, 900.0);
    other.msg("openproject:0");
    other.msg("deldoc:1");
    other.msg("confirmdel");
    other.msg("save");

    shell.msg("newfolder:Drawings");
    shell.msg("save");

    shows(
        &mut shell,
        &["Foot", "Stand", "Table", "Top"],
        "once joined",
    );
}

/// Clicks the Projects tab.
fn click_projects(shell: &mut ShellHarness) {
    let tab = shell.text_bounds("Projects").expect("the tab shows");
    shell.page_click(tab.center());
}

#[test]
fn a_new_branch_renders_every_document_once_its_page_shows() {
    let mut shell = table();
    // The project page counts documents by name: Table, then Top.
    for document in [3, 4] {
        shell.msg(&format!("opendoc:{document}"));
        shell.settle_page();
        click_projects(&mut shell);
    }
    shell.msg("tab:1");
    shell.settle_page();
    shell.msg("branch:new:Tall");
    shell.settle_page();
    click_projects(&mut shell);
    shows(&mut shell, &ALL, "on the new branch");
}

#[test]
fn closing_the_only_tab_renders_every_document_of_a_new_branch() {
    let mut shell = table();
    shell.msg("tab:1");
    shell.settle_page();
    shell.msg("branch:new:Tall");
    shell.settle_page();
    shell.msg("closetab:1");
    shows(&mut shell, &ALL, "after closing the tab");
}
