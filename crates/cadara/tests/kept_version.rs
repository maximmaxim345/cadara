//! Keeping an inserted part at the version it has (`docs/specs/assembly.md` section 12), in the
//! project `tests/data/edit-in-place-values`: the Assembly places the Part `Untitled 1`, a block
//! extruded by its parameter `length` of 60 mm, as its first and fourth instance without overrides.
#![cfg(debug_driver)]

use assembly_module::build::SourceError;
use cadara_lib::harness::{Kinds, ShellHarness, WorkspaceHarness};
use model_cache::{Kind, KindBuild, PartKind, Shown};
use modeling_module::transfer::{Reader, Writer};
use project::{DataId, ModuleId, ProjectView, TrackedProjectView};
use std::sync::{Arc, Mutex};

const KEPT: usize = 0;
const FOLLOWING: usize = 3;

/// The shell showing the Assembly, built and drawn.
fn assembly() -> ShellHarness {
    let projects =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/edit-in-place-values");
    let mut shell = ShellHarness::with_projects(&projects);
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    open_assembly(&mut shell);
    shell
}

fn open_assembly(shell: &mut ShellHarness) {
    shell.msg("opendoc:1");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
}

/// Sets the parameter `length` of the Part in its own tab and goes back to the Assembly.
fn set_length(shell: &mut ShellHarness, text: &str) {
    shell.msg("opendoc:0");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Part"));
    shell.workspace_msg("editparamvalue:length");
    shell.workspace_msg(&format!("paramexpr:{text}"));
    shell.workspace_msg("paramcommit");
    shell.settle();
    open_assembly(shell);
}

/// What `field=` says in the dump of the `n`-th instance, up to the next field.
fn field(shell: &ShellHarness, n: usize, field: &str) -> String {
    let dump = shell.dump();
    let line = dump
        .iter()
        .filter(|line| line.contains("debug dump instance: "))
        .nth(n)
        .expect("the assembly holds the instance");
    let (_, rest) = line.split_once(&format!(" {field}=")).expect("a field");
    rest.split(" overrides=").next().unwrap().to_string()
}

fn version(shell: &ShellHarness, n: usize) -> String {
    field(shell, n, "version")
}

fn bounds(shell: &ShellHarness, n: usize) -> String {
    field(shell, n, "bounds")
}

#[test]
fn a_kept_part_stays_until_the_row_updates_it() {
    let mut shell = assembly();
    assert!(!shell.shows_text("Update"));
    let short = [KEPT, FOLLOWING].map(|n| bounds(&shell, n));
    shell.workspace_msg("partkeep:0");
    shell.settle();
    assert_eq!(version(&shell, KEPT), "kept");
    assert_eq!(version(&shell, FOLLOWING), "latest");
    assert!(!shell.shows_text("Update"), "nothing changed since");

    set_length(&mut shell, "90 mm");
    assert_eq!(bounds(&shell, KEPT), short[0]);
    assert_ne!(bounds(&shell, FOLLOWING), short[1]);
    assert_eq!(version(&shell, KEPT), "kept, changed since");

    shell.page_hidden();
    shell.restart();
    shell.resize(1440.0, 900.0);
    shell.msg("openproject:0");
    open_assembly(&mut shell);
    assert_eq!(bounds(&shell, KEPT), short[0], "also opened again");

    shell.click_text("Update");
    shell.settle();
    let long = bounds(&shell, KEPT);
    assert_ne!(long, short[0]);
    assert_eq!(version(&shell, KEPT), "kept");
    set_length(&mut shell, "60 mm");
    assert_eq!(bounds(&shell, KEPT), long);

    shell.workspace_msg("partfollow:0");
    shell.settle();
    assert_eq!(bounds(&shell, KEPT), short[0]);
    assert_eq!(version(&shell, KEPT), "latest");
    shell.msg("undo");
    shell.settle();
    assert_eq!(bounds(&shell, KEPT), long, "Undo keeps the version again");
}

#[test]
fn the_menu_says_why_a_kept_version_can_not_be_updated_or_edited_in_place() {
    let reasons = ["No changes since", "Follow changes first"];
    let mut shell = assembly();
    shell.workspace_msg("partmenu:0");
    shell.settle();
    assert_eq!(reasons.map(|r| shell.shows_text(r)), [false; 2]);

    shell.workspace_msg("partkeep:0");
    shell.workspace_msg("partmenu:0");
    shell.settle();
    assert_eq!(reasons.map(|r| shell.shows_text(r)), [true; 2]);
    shell.workspace_msg("partinplace:0");
    shell.settle();
    assert!(shell.in_place().is_none());

    set_length(&mut shell, "90 mm");
    shell.workspace_msg("partmenu:0");
    shell.settle();
    assert_eq!(reasons.map(|r| shell.shows_text(r)), [false, true]);
}

#[test]
fn an_inline_part_can_not_be_kept() {
    let mut shell = assembly();
    shell.workspace_msg("partkeep:4");
    shell.settle();
    assert_eq!(version(&shell, 4), "latest");
}

/// In the project `joint-conflict` a loop of joints on Floor, two Walls and a Shelf closes only
/// while the parameter `length` of the Shelf is 100 mm. It opens at 98 mm.
#[test]
fn joints_hold_the_faces_of_a_kept_part_through_an_update() {
    const SHELF: usize = 2;
    let set_length = |shell: &mut ShellHarness, text: &str| {
        shell.msg("opendoc:1");
        shell.workspace_msg("editparamvalue:length");
        shell.workspace_msg(&format!("paramexpr:{text}"));
        shell.workspace_msg("paramcommit");
        shell.settle();
        shell.msg("opendoc:2");
        shell.settle();
    };
    let joints_with_errors = |shell: &ShellHarness| {
        let dump = shell.dump().into_iter();
        let mut joints: Vec<_> = dump.filter(|l| l.contains("debug dump joint: ")).collect();
        assert_eq!(joints.len(), 4);
        joints.retain(|joint| !joint.contains(" error=None "));
        joints
    };
    let mut shell = ShellHarness::new();
    let archive = include_bytes!("data/baselines/joint-conflict.cadara");
    shell.add_project("Loop", archive);
    shell.resize(1440.0, 900.0);
    shell.click_text("Loop");
    set_length(&mut shell, "100 mm");
    assert_eq!(joints_with_errors(&shell), [""; 0]);

    shell.workspace_msg("partkeep:2");
    set_length(&mut shell, "98 mm");
    assert_eq!(version(&shell, SHELF), "kept, changed since");
    assert_eq!(joints_with_errors(&shell), [""; 0], "the Shelf kept fits");

    shell.click_text("Update");
    shell.settle();
    assert_eq!(version(&shell, SHELF), "kept");
    let errors = joints_with_errors(&shell);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("conflicts with"), "{errors:?}");

    set_length(&mut shell, "100 mm");
    shell.click_text("Update");
    shell.settle();
    assert_eq!(joints_with_errors(&shell), [""; 0]);
}

/// Builds parts as the app does, noting the data of each build.
#[derive(Debug, Default)]
struct CountedParts(Arc<Mutex<Vec<DataId>>>);

impl Kind for CountedParts {
    fn module(&self) -> ModuleId {
        PartKind.module()
    }

    fn build(&self, build: &KindBuild<'_>) -> Result<Shown, SourceError> {
        self.0.lock().unwrap().push(build.data());
        PartKind.build(build)
    }

    fn plain_session(&self, view: &ProjectView, data: DataId) -> Option<bool> {
        PartKind.plain_session(view, data)
    }

    fn same_session(&self, built: &ProjectView, view: &ProjectView, data: DataId) -> bool {
        PartKind.same_session(built, view, data)
    }

    fn read(&self, view: &TrackedProjectView, data: DataId, session: bool) {
        PartKind.read(view, data, session);
    }

    fn empty(&self) -> Shown {
        PartKind.empty()
    }

    fn write(&self, shown: &Shown, writer: &mut Writer) -> serde_json::Value {
        PartKind.write(shown, writer)
    }

    fn read_written(&self, written: serde_json::Value, reader: &Reader) -> Option<Shown> {
        PartKind.read_written(written, reader)
    }
}

fn data_id(id: &str) -> DataId {
    serde_json::from_value(serde_json::json!(id)).expect("a data id")
}

#[test]
fn instances_kept_and_updated_one_after_the_other_share_one_build() {
    let part = data_id("894f1259-b408-4e71-a8ab-2cf764473855");
    let table = data_id("82799979-2291-4fa1-b960-d926961a2512");
    let counted = CountedParts::default();
    let builds = Arc::clone(&counted.0);
    let mut kinds = Kinds::default();
    kinds.builds = kinds.builds.with(counted);
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/edit-in-place-values/Legs");
    let mut shell = WorkspaceHarness::load_with(kinds, &folder, table);
    for _ in 0..2 {
        shell.msg("insertsrc:0");
        shell.msg("accept");
    }
    // Without overrides, which build a part of their own: the first, the fourth and both new ones.
    let legs = [0, 3, 6, 7];
    let versions = |shell: &WorkspaceHarness| -> Vec<DataId> {
        let view = shell.view();
        let table = view
            .open_data_by_id::<assembly_module::AssemblyModule>(table)
            .unwrap();
        legs.map(|n| {
            let leg = &table.persistent.instances()[n];
            assert_eq!(leg.source, part);
            assert!(leg.overrides.is_empty());
            leg.placed()
        })
        .to_vec()
    };
    // The bounds of each instance in the dump take its model.
    let build = |shell: &WorkspaceHarness| assert!(!shell.dump().is_empty());
    let keep_all = |shell: &mut WorkspaceHarness| {
        for n in legs {
            shell.msg(&format!("partkeep:{n}"));
            build(shell);
        }
    };
    build(&shell);
    assert_eq!(versions(&shell), [part; 4]);
    builds.lock().unwrap().clear();

    keep_all(&mut shell);
    let kept = versions(&shell);
    assert_ne!(kept[0], part);
    assert_eq!(kept, [kept[0]; 4]);
    assert_eq!(*builds.lock().unwrap(), [kept[0]]);

    shell.open_tab(part);
    shell.msg("editparamvalue:length");
    shell.msg("paramexpr:90 mm");
    shell.msg("paramcommit");
    shell.show_tab_of(table);
    build(&shell);
    assert_eq!(versions(&shell), kept);
    builds.lock().unwrap().clear();
    keep_all(&mut shell);
    let updated = versions(&shell);
    assert_ne!(updated[0], kept[0]);
    assert_eq!(updated, [updated[0]; 4]);
    assert_eq!(*builds.lock().unwrap(), [updated[0]]);
}

#[test]
fn a_row_whose_document_was_deleted_says_so_wherever_it_needs_it() {
    const DELETED: &str = "Its document was deleted";
    let mut shell = assembly();
    shell.workspace_msg("partkeep:0");
    shell.settle();
    let entries = |shell: &mut ShellHarness, n: usize| {
        shell.workspace_msg(&format!("partmenu:{n}"));
        shell.settle();
        shell.texts().iter().filter(|t| *t == DELETED).count()
    };
    assert_eq!([KEPT, FOLLOWING].map(|n| entries(&mut shell, n)), [0, 0]);

    shell.msg("deldoc:0");
    shell.msg("confirmdel");
    shell.msg("openproject:0");
    shell.msg("opendoc:0");
    shell.settle();
    assert_eq!(shell.tab_kind(), Some("Assembly"));
    // Open and Edit in place, then Update to latest and Follow changes or Keep this version.
    assert_eq!([KEPT, FOLLOWING].map(|n| entries(&mut shell, n)), [4, 3]);
    for n in [KEPT, FOLLOWING] {
        shell.workspace_msg(&format!("partopen:{n}"));
        shell.settle();
        assert_eq!(shell.notice().as_deref(), Some(DELETED));
        assert_eq!(shell.tab_kind(), Some("Assembly"));
    }
    shell.workspace_msg(&format!("partkeep:{FOLLOWING}"));
    shell.settle();
    assert_eq!(version(&shell, FOLLOWING), "latest");
}
