//! The Export dialog of an Assembly warns about the parts its file holds and about no other, however
//! they got into it or out of it (`docs/specs/export.md`).
#![cfg(debug_driver)]

#[path = "common/damaged_pin.rs"]
mod damaged_pin;
#[allow(dead_code)]
#[path = "common/gift.rs"]
mod gift;

use assembly_module::assembly::AssemblyTransaction;
use assembly_module::number::Expressions;
use assembly_module::pattern::{InstancePattern, InstancePatternKind, PatternAxis};
use assembly_module::AssemblyModule;
use cadara_lib::harness::ShellHarness;
use damaged_pin::with_a_damaged_pin;
use gift::{assert_shows, open_a_part_of};
use model_cache::ModelCache;
use modeling_module::operation::hole::Hole;
use modeling_module::operation::pattern::{AxisRef, WorldAxis};
use modeling_module::operation::sketch::{Point2D, SketchPlane};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::topo::name::{RefSelector, TopoRef};
use modeling_module::topo::registry::NameRegistry;
use modeling_module::ModelingModule;
use occara::shape::Shape;
use project::DataId;
use uuid::Uuid;
use workspace_kit::ui::library::name_order;

const DAMAGED: &str = "Damaged in gift.step, so missing from the exported file: Pin. Replace gift.step with a repaired file to get them.";
const FAILS: &str = "Hole 1 of ";
const AXIS: &str = "Row 1 may follow the wrong axis. Check it in Parts before you make the file.";

// The parts of the Assembly, as Parts lists them.
const IMPORT: usize = 0;
const BLOCK: usize = 1;
const COPY: usize = 2;

/// An Assembly on screen with a part that imports a damaged file and a block whose Hole 1 fails.
fn assembly() -> ShellHarness {
    let mut shell = gift::shell();
    open_a_part_of(&mut shell, &with_a_damaged_pin());
    shell.driver_msg("cancel");
    shell.settle();
    let import = shell.tab_data().expect("the import is on screen");
    shell.msg("newdoc");
    for msg in ["add:sketch", "plane:xy", "tool:rect"] {
        shell.driver_msg(msg);
        shell.settle_page();
    }
    for (x, y) in [(0.0, 0.0), (40.0, 25.0)] {
        let at = shell.sketch_on_screen(x, y);
        shell.click_view(at);
        shell.settle_page();
    }
    for msg in ["accept", "add:extrude", "accept"] {
        shell.driver_msg(msg);
        shell.settle_page();
    }
    let block = shell.tab_data().expect("the block is on screen");
    shell.change_project(|view, cb| {
        let part = view.open_data_by_id::<ModelingModule>(block);
        let on_nothing = Hole {
            plane: SketchPlane::Datum(Uuid::from_u128(5)),
            centers: vec![Point2D::new(10.0, 10.0)],
            ..Hole::new(5.0)
        };
        let create = Create {
            id: Uuid::from_u128(6),
            before: None,
            name: "Hole 1".into(),
            operation: ModelingOperation::Hole(on_nothing),
            part_number: None,
            folder: None,
            joins_touching: true,
        };
        let part = part.expect("the project holds the block");
        part.apply_persistent(ModelingTransaction::Create(create), cb);
    });
    shell.settle();
    shell.msg("newassembly");
    insert(&mut shell, import);
    insert(&mut shell, block);
    shell
}

/// Places `source` in the Assembly on screen.
fn insert(shell: &mut ShellHarness, source: DataId) {
    let view = shell.project_view().expect("a tab is on screen");
    let documents = view.documents();
    let mut documents: Vec<_> = documents
        .map(|document| (document.name().into_owned(), document.primary()))
        .collect();
    documents.sort_by(|a, b| name_order(&a.0, &b.0).then(a.1.cmp(&b.1)));
    let place = documents.iter().position(|(_, data)| *data == source);
    let place = place.expect("the project holds it");
    shell.driver_msg(&format!("insertsrc:{place}"));
    shell.driver_msg("accept");
    shell.settle();
}

/// Adds a row of two blocks along `direction`.
fn add_row(shell: &mut ShellHarness, direction: PatternAxis) {
    let assembly = shell.tab_data().expect("the Assembly is on screen");
    let block = instances(shell)[BLOCK];
    let row = InstancePattern {
        id: Uuid::from_u128(7),
        name: "Row 1".into(),
        parts: vec![block],
        kind: InstancePatternKind::Linear {
            direction,
            count: 2,
            spacing: 90.0,
        },
        skipped: vec![],
        expressions: Expressions::default(),
    };
    shell.change_assembly(assembly, AssemblyTransaction::AddPattern(row));
    shell.settle();
}

fn instances(shell: &ShellHarness) -> Vec<Uuid> {
    let view = shell.project_view().expect("a tab is on screen");
    let data = shell.tab_data().expect("a tab is on screen");
    let assembly = view.open_data_by_id::<AssemblyModule>(data);
    let assembly = assembly.expect("it is an Assembly");
    assembly
        .persistent
        .instances()
        .iter()
        .map(|i| i.id)
        .collect()
}

/// An edge of the import whose name is gone, so it is found by its position.
fn edge_found_by_position(shell: &ShellHarness) -> PatternAxis {
    let view = shell.project_view().expect("a tab is on screen");
    let data = shell.tab_data().expect("a tab is on screen");
    let cache = ModelCache::new(modules::kinds());
    let shown = cache.shown(&view, data).expect("the Assembly builds");
    let import = &shown.model().occurrences[IMPORT];
    let source = &import.source;
    let edge = source.shape.edges().next().expect("it has edges");
    let edge = Shape::from_edge(&edge);
    let mut name = source.names.name_of(&edge).expect("it has a name").clone();
    name.step = Uuid::from_u128(8);
    let reference = TopoRef {
        name,
        selector: RefSelector::Single,
        fingerprint: NameRegistry::fingerprint(&edge),
        adjacency: vec![],
    };
    PatternAxis {
        on: Some(import.id),
        reference: AxisRef::Edge(Box::new(reference)),
        flip: false,
    }
}

/// Which of the parts the dialog names as damaged, as failing and as copied along a doubtful axis
/// while Export has exactly `parts` picked, `None` for those it starts with.
fn named(shell: &mut ShellHarness, parts: Option<&[usize]>) -> [bool; 3] {
    shell.driver_msg("export");
    shell.settle();
    if let Some(parts) = parts {
        shell.driver_msg("exportparts:none");
        for part in parts {
            shell.driver_msg(&format!("exportpart:{part}"));
        }
        shell.settle();
    }
    let dump = shell.dump().into_iter();
    let gaps = dump.filter_map(|l| l.strip_prefix("debug dump export gap: ").map(str::to_owned));
    let gaps: Vec<String> = gaps.collect();
    for gap in &gaps {
        assert_shows(shell, gap);
    }
    shell.driver_msg("cancel");
    shell.settle();
    let says = |what: &str| gaps.iter().any(|gap| gap.contains(what));
    let named = [says(DAMAGED), says(FAILS), says(AXIS)];
    let known = named.iter().filter(|named| **named).count();
    assert_eq!(gaps.len(), known, "each once and nothing else: {gaps:?}");
    named
}

#[test]
fn a_copy_exported_alone_names_the_step_that_fails_in_it() {
    let mut shell = assembly();
    let along = PatternAxis {
        on: None,
        reference: AxisRef::World(WorldAxis::Y),
        flip: false,
    };
    add_row(&mut shell, along);
    let named = [COPY, BLOCK, IMPORT].map(|part| named(&mut shell, Some(&[part])));
    assert_eq!(
        named,
        [
            [false, true, false],
            [false, true, false],
            [true, false, false],
        ]
    );
}

#[test]
fn only_the_copies_of_a_pattern_are_named_for_its_axis() {
    let mut shell = assembly();
    let along = edge_found_by_position(&shell);
    add_row(&mut shell, along);
    let named = [COPY, BLOCK, IMPORT].map(|part| named(&mut shell, Some(&[part]))[2]);
    assert_eq!(named, [true, false, false]);
}

#[test]
fn a_hidden_part_is_named_while_the_file_holds_it() {
    let mut shell = assembly();
    shell.driver_msg(&format!("parthide:{IMPORT}"));
    shell.settle();
    assert_eq!(named(&mut shell, None), [false, true, false]);
    let both = [IMPORT, BLOCK];
    assert_eq!(named(&mut shell, Some(&both)), [true, true, false]);
    assert_eq!(named(&mut shell, Some(&[IMPORT])), [true, false, false]);
    assert_eq!(named(&mut shell, Some(&[BLOCK])), [false, true, false]);
}

#[test]
fn the_only_part_is_named_also_while_it_is_hidden() {
    let mut shell = gift::shell();
    open_a_part_of(&mut shell, &with_a_damaged_pin());
    shell.driver_msg("cancel");
    let import = shell.tab_data().expect("the import is on screen");
    shell.msg("newassembly");
    insert(&mut shell, import);
    shell.driver_msg("parthide:0");
    shell.settle();
    assert_eq!(named(&mut shell, None), [true, false, false]);
}

#[test]
fn a_part_hidden_inside_a_placed_assembly_is_not_named() {
    let mut shell = assembly();
    let inner = shell.tab_data().expect("the Assembly is on screen");
    shell.msg("newassembly");
    insert(&mut shell, inner);
    assert_eq!(named(&mut shell, None), [true, true, false]);
    for (part, left) in [
        (IMPORT, [false, true, false]),
        (BLOCK, [true, false, false]),
    ] {
        let hide = format!("insidehide:0/{part}");
        shell.driver_msg(&hide);
        shell.settle();
        assert_eq!(named(&mut shell, None), left);
        let row = shell.dump().into_iter();
        let row = row.filter(|line| line.starts_with("debug dump instance:"));
        assert!(row.clone().any(|line| line.contains(FAILS)), "{row:?}");
        shell.driver_msg(&hide);
        shell.settle();
        assert_eq!(named(&mut shell, None), [true, true, false]);
    }
}
