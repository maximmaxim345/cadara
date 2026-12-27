//! Named views of the app's own kinds through the core crates: what a save, a reload, a
//! `.cadara` archive, a copy of the document and an older build do with them, and that view
//! changes build nothing (`docs/specs/named-views.md` sections 2, 3 and 7).

use model_cache::ModelCache;
use modeling_module::operation::extrude::{Extrude, ExtrudeExtent, ExtrudeMode, RegionSelection};
use modeling_module::operation::sketch::{
    Plane, Point2D, Sketch, SketchEntity, SketchPlane, SketchPoint,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::{Create, ModelingTransaction};
use modeling_module::persistent_user_data::UserChange;
use modeling_module::section_view::{SectionChange, SectionPlane, SectionView};
use modeling_module::ModelingModule;
use project::fixed::{RENDER_SETUP, RENDER_SETUP_MODULE};
use project::{ChangeBuilder, DataId, DocumentId, Project, ProjectView};
use render_setup::{kind_view, RenderSetupChange, SavedView, ViewContent};
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

/// A project with a part holding a 40 x 25 x 10 mm box, the part's document and data.
fn part() -> (project::ModuleRegistry, Project, DocumentId, DataId) {
    let reg = modules::registry();
    let mut project = Project::new();
    let view = project.create_view(&reg).unwrap();
    let mut cb = ChangeBuilder::from(&view);
    let planned = view.create_document::<ModelingModule>(&mut cb, "/Box".try_into().unwrap());
    let (document, data) = (planned.id, planned.primary);
    project.apply_changes(cb, &reg).unwrap();
    let corners = [(0.0, 0.0), (40.0, 0.0), (40.0, 25.0), (0.0, 25.0)];
    let sketch = ModelingOperation::Sketch(Sketch {
        plane: SketchPlane::World(Plane::XY),
        points: (0..4u128)
            .map(|i| {
                let (x, y) = corners[i as usize];
                (
                    Uuid::from_u128(100 + i),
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
                    Uuid::from_u128(110 + i),
                    SketchEntity::Line {
                        start: Uuid::from_u128(100 + i),
                        end: Uuid::from_u128(100 + (i + 1) % 4),
                    },
                )
            })
            .collect(),
        ..Sketch::default()
    });
    let extrude = ModelingOperation::Extrude(Extrude {
        sketch_id: Uuid::from_u128(1),
        extent: ExtrudeExtent::Blind { depth: 10.0 },
        picked_mode: Some(ExtrudeMode::Add),
        regions: RegionSelection::All,
        faces: Vec::new(),
        faces_oriented: true,
        ends_on_plane: true,
        owns_faces: false,
        taper: 0.0,
    });
    for (id, operation, part_number) in [(1, sketch, None), (2, extrude, Some(1))] {
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        view.open_data_by_id::<ModelingModule>(data)
            .unwrap()
            .apply_persistent(
                ModelingTransaction::Create(Create {
                    id: Uuid::from_u128(id),
                    before: None,
                    name: format!("Step {id}"),
                    operation,
                    part_number,
                    folder: None,
                    joins_touching: true,
                }),
                &mut cb,
            );
        project.apply_changes_in(cb, data, &reg).unwrap();
    }
    (reg, project, document, data)
}

fn content(project: &Project, view: &ProjectView, data: DataId, yaw: f32) -> ViewContent {
    let user = view.open_data_by_id::<ModelingModule>(data).unwrap();
    ViewContent {
        camera: SavedView {
            target: [20.0, 12.5, 5.0],
            yaw,
            pitch: 0.5,
            roll: 0.0,
            distance: 90.0,
            orthographic: false,
            window: Some([1440.0, 900.0]),
            face_view: false,
        },
        lens: ViewContent::default_lens(),
        frame: Some([292.0, 64.0, 1148.0, 776.0]),
        aim: None,
        shown: kind_view::<ModelingModule>(
            project,
            user.persistent,
            user.persistent_user,
            user.session_data,
        )
        .unwrap(),
    }
}

/// Saves two views of the part, returning their ids.
fn two_views(
    reg: &project::ModuleRegistry,
    project: &mut Project,
    document: DocumentId,
    data: DataId,
) -> [Uuid; 2] {
    [0.3, 1.2].map(|yaw| {
        let view = project.create_view(reg).unwrap();
        let content = content(project, &view, data, yaw);
        render_setup::save_view(project, reg, document, data, content)
            .unwrap()
            .0
    })
}

fn views(view: &ProjectView, document: DocumentId) -> Vec<render_setup::NamedView> {
    render_setup::setup(view, document)
        .map_or_else(Vec::new, |s| s.views().into_iter().cloned().collect())
}

#[test]
fn views_survive_a_reload_and_a_cadara_archive() {
    let (reg, mut project, document, data) = part();
    two_views(&reg, &mut project, document, data);
    let saved = views(&project.create_view(&reg).unwrap(), document);
    assert_eq!(saved.len(), 2);

    let reloaded = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &reg).unwrap();
    assert_eq!(views(&reloaded.create_view(&reg).unwrap(), document), saved);

    let archive = storage::files::archive_project(&project.to_bytes(&reg).unwrap(), []).unwrap();
    let unpacked = storage::files::unarchive_project(&archive).unwrap();
    let imported = Project::from_bytes(&unpacked.project_file, &reg).unwrap();
    let view = imported.create_view(&reg).unwrap();
    assert_eq!(views(&view, document), saved);
    assert_eq!(
        render_setup::setup_id(&view, document),
        Some(imported.fixed_id(Some(document), RENDER_SETUP))
    );
}

#[test]
fn a_copy_of_the_document_has_its_own_render_setup_with_the_views() {
    let (reg, mut project, document, data) = part();
    two_views(&reg, &mut project, document, data);
    let copy = project
        .duplicate_document(document, "/Box (2)".try_into().unwrap(), &reg)
        .unwrap();
    let view = project.create_view(&reg).unwrap();
    let setup = render_setup::setup_id(&view, copy).unwrap();
    assert_eq!(setup, project.fixed_id(Some(copy), RENDER_SETUP));
    assert_ne!(Some(setup), render_setup::setup_id(&view, document));
    assert_eq!(views(&view, copy), views(&view, document));

    let copied = view.open_document(copy).unwrap().primary();
    let first = views(&view, copy)[0].id;
    render_setup::change_view(
        &mut project,
        &reg,
        copy,
        copied,
        RenderSetupChange::Rename {
            id: first,
            name: "Copy only".into(),
        },
    )
    .unwrap();
    let view = project.create_view(&reg).unwrap();
    assert_eq!(views(&view, copy)[0].name, "Copy only");
    assert_eq!(
        views(&view, document)[0].name,
        "View 1",
        "the source keeps its own"
    );
}

#[test]
fn a_build_without_the_render_setup_refuses_the_project_cleanly() {
    let (reg, mut project, document, data) = part();
    let before = project.to_bytes(&reg).unwrap();
    two_views(&reg, &mut project, document, data);
    let mut older = project::ModuleRegistry::new();
    older.register::<ModelingModule>();
    older.register_references::<assembly_module::AssemblyModule>();
    assert!(Project::from_bytes(&before, &older).is_ok());
    let refused = Project::from_bytes(&project.to_bytes(&reg).unwrap(), &older).unwrap_err();
    assert!(
        matches!(
            refused,
            project::FromBytesError::Version(project::VersionError::Unknown(module))
                if module == RENDER_SETUP_MODULE
        ),
        "{refused:?}"
    );
    assert_eq!(
        refused.to_string(),
        "This project was saved by a newer Hinagata. Update Hinagata to open it."
    );
}

#[test]
fn saving_updating_renaming_and_deleting_views_build_nothing() {
    let (reg, mut project, document, data) = part();
    let assembly = {
        let view = project.create_view(&reg).unwrap();
        let mut cb = ChangeBuilder::from(&view);
        let planned = view.create_document::<assembly_module::AssemblyModule>(
            &mut cb,
            "/Assembly".try_into().unwrap(),
        );
        let ids = (planned.id, planned.primary);
        project.apply_changes(cb, &reg).unwrap();
        ids
    };
    let cache = ModelCache::new(modules::kinds());
    let built = |project: &Project| {
        let view = Arc::new(project.create_view(&reg).unwrap());
        (
            cache.built(&view, data).unwrap(),
            cache.built(&view, assembly.1).unwrap(),
        )
    };
    let (part_model, assembly_model) = built(&project);
    let [first, second] = two_views(&reg, &mut project, document, data);
    let view = project.create_view(&reg).unwrap();
    let assembly_content = {
        let user = view
            .open_data_by_id::<assembly_module::AssemblyModule>(assembly.1)
            .unwrap();
        ViewContent {
            shown: kind_view::<assembly_module::AssemblyModule>(
                &project,
                user.persistent,
                user.persistent_user,
                user.session_data,
            )
            .unwrap(),
            ..content(&project, &view, data, 0.0)
        }
    };
    render_setup::save_view(&mut project, &reg, assembly.0, assembly.1, assembly_content).unwrap();
    let changes = [
        RenderSetupChange::SetContent {
            id: first,
            content: content(&project, &view, data, 2.0),
        },
        RenderSetupChange::Rename {
            id: second,
            name: "Side".into(),
        },
        RenderSetupChange::Delete(first),
    ];
    for change in changes {
        render_setup::change_view(&mut project, &reg, document, data, change).unwrap();
        let (part_now, assembly_now) = built(&project);
        assert!(
            Arc::ptr_eq(&part_now, &part_model),
            "the part was not built again"
        );
        assert!(
            Arc::ptr_eq(&assembly_now, &assembly_model),
            "the assembly was not built again"
        );
    }
}

/// The user of a replica and the sections they keep of one part.
struct Eyes<'a> {
    reg: &'a project::ModuleRegistry,
    project: Project,
    document: DocumentId,
    data: DataId,
}

impl Eyes<'_> {
    fn view(&self) -> ProjectView {
        self.project.create_view(self.reg).unwrap()
    }

    fn sections(&self) -> Vec<SectionView> {
        let view = self.view();
        let user = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        user.persistent_user.sections.clone()
    }

    fn write(&mut self, changes: Vec<UserChange>) {
        let view = self.view();
        let mut cb = ChangeBuilder::from(&view);
        let data = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        for change in changes {
            data.apply_persistent_user(change, &mut cb);
        }
        self.project.apply_user_state(cb, self.reg).unwrap();
    }

    fn set(&mut self, section: SectionView) {
        self.write(vec![UserChange::Section(SectionChange::Set(section))]);
    }

    fn save(&mut self) -> Uuid {
        let content = content(&self.project, &self.view(), self.data, 0.3);
        render_setup::save_view(
            &mut self.project,
            self.reg,
            self.document,
            self.data,
            content,
        )
        .unwrap()
        .0
    }

    fn update(&mut self, id: Uuid) {
        let content = content(&self.project, &self.view(), self.data, 0.3);
        self.change(RenderSetupChange::SetContent { id, content });
    }

    fn change(&mut self, change: RenderSetupChange) {
        render_setup::change_view(
            &mut self.project,
            self.reg,
            self.document,
            self.data,
            change,
        )
        .unwrap();
    }

    fn recall(&mut self, id: Uuid) {
        let view = self.view();
        let named = render_setup::setup(&view, self.document)
            .unwrap()
            .view(id)
            .unwrap()
            .clone();
        let user = view.open_data_by_id::<ModelingModule>(self.data).unwrap();
        let changes = render_setup::recall_changes::<ModelingModule>(user.persistent_user, &named);
        self.write(changes.unwrap().user);
    }

    /// The name and offset of each section `id` holds.
    fn stored(&self, id: Uuid) -> Vec<(String, f64)> {
        named(&self.stored_sections(id))
    }

    fn stored_sections(&self, id: Uuid) -> Vec<SectionView> {
        let view = self.view();
        let setup = render_setup::setup(&view, self.document).unwrap();
        let state = &setup.view(id).unwrap().content.shown.state.0;
        serde_json::from_value(state["sections"].clone()).unwrap()
    }

    /// The name and offset of each section that cuts for the user.
    fn shown(&self) -> Vec<(String, f64)> {
        let shown: Vec<SectionView> = self.sections().into_iter().filter(|s| s.shown).collect();
        named(&shown)
    }

    /// Asserts that no content written in the log holds the copy a recall makes of `sections`.
    fn assert_no_copy_in_the_log(&self, views: &[Uuid], sections: &[SectionView]) {
        let copies: BTreeSet<String> = views
            .iter()
            .flat_map(|view| {
                sections
                    .iter()
                    .map(|s| render_setup::section_copy_id(*view, s.id).to_string())
            })
            .collect();
        for entry in self.project.log() {
            let project::LogPayload::Changes(changes) = entry.payload() else {
                continue;
            };
            let text = serde_json::to_string(changes).unwrap();
            assert!(copies.iter().all(|copy| !text.contains(copy)), "{text}");
        }
    }
}

fn named(sections: &[SectionView]) -> Vec<(String, f64)> {
    sections
        .iter()
        .map(|s| (s.name.clone(), s.offset))
        .collect()
}

fn section(n: u128, offset: f64) -> SectionView {
    SectionView {
        id: Uuid::from_u128(1000 + n),
        name: format!("Section {n}"),
        plane: SectionPlane::World(Plane::XY),
        offset,
        eye: [0.0, 0.0, 50.0],
        flip: false,
        shown: true,
    }
}

fn expect(sections: &[(&str, f64)]) -> Vec<(String, f64)> {
    sections
        .iter()
        .map(|(name, offset)| ((*name).to_owned(), *offset))
        .collect()
}

#[test]
fn recalling_and_updating_a_view_over_and_over_adds_no_section_and_keeps_the_names() {
    let (reg, project, document, data) = part();
    let mut user = Eyes {
        reg: &reg,
        project,
        document,
        data,
    };
    let own = [section(1, 2.0), section(2, 4.0)];
    own.iter().for_each(|s| user.set(s.clone()));
    let id = user.save();
    let name = "View 1";
    for round in 0..4 {
        user.recall(id);
        let copy = user.sections().into_iter().rfind(|s| s.shown).unwrap();
        let offset = 5.0 + f64::from(round);
        user.set(SectionView {
            offset,
            ..copy.clone()
        });
        user.update(id);
        assert_eq!(
            user.stored(id),
            expect(&[("Section 1", 2.0), ("Section 2", offset)]),
            "the edited copy is stored as the section it copies"
        );
        assert_eq!(user.sections().len(), 4, "round {round}");
        user.recall(id);
        assert_eq!(
            user.shown(),
            expect(&[
                (&format!("{name} (Section 1)"), 2.0),
                (&format!("{name} (Section 2)"), offset)
            ])
        );
    }

    // The view keeps its sections whatever the user does to the ones it was saved from.
    user.write(vec![UserChange::Section(SectionChange::Remove(own[0].id))]);
    user.set(SectionView {
        offset: 9.0,
        shown: false,
        ..own[1].clone()
    });
    user.update(id);
    user.recall(id);
    assert_eq!(
        user.stored(id),
        expect(&[("Section 1", 2.0), ("Section 2", 8.0)])
    );
    assert_eq!(user.sections().len(), 3);
    user.assert_no_copy_in_the_log(&[id], &own);
}

#[test]
fn a_view_saved_from_a_recalled_one_shares_its_section_and_not_the_copy() {
    let (reg, project, document, data) = part();
    let mut user = Eyes {
        reg: &reg,
        project,
        document,
        data,
    };
    user.set(section(1, 2.0));
    let first = user.save();
    user.recall(first);
    let second = user.save();
    assert_eq!(user.stored(second), expect(&[("Section 1", 2.0)]));
    for _ in 0..3 {
        for id in [first, second] {
            user.recall(id);
            user.update(first);
            user.update(second);
        }
    }
    user.recall(second);
    assert_eq!(user.shown(), expect(&[("View 2", 2.0)]));
    assert_eq!(user.sections().len(), 3, "its own and one copy per view");
    user.change(RenderSetupChange::Delete(first));
    user.recall(second);
    user.update(second);
    assert_eq!(user.stored(second), expect(&[("Section 1", 2.0)]));
    user.assert_no_copy_in_the_log(&[first, second], &[section(1, 0.0)]);
}

#[test]
fn copies_of_a_view_another_user_updated_since_are_stored_as_what_they_copy() {
    let (reg, project, document, data) = part();
    let mut a = Eyes {
        reg: &reg,
        project: project.fork_replica(project::UserId::new()),
        document,
        data,
    };
    a.set(section(1, 2.0));
    let id = a.save();
    a.recall(id);
    let mut b = Eyes {
        reg: &reg,
        project: a.project.fork_replica(project::UserId::new()),
        document,
        data,
    };
    b.set(section(7, 3.0));
    b.update(id);
    a.project.receive(b.project.log(), &reg);
    assert_eq!(a.stored(id), expect(&[("Section 7", 3.0)]));

    a.update(id);
    assert_eq!(a.stored(id), expect(&[("Section 1", 2.0)]));
    a.recall(id);
    assert_eq!(a.sections().len(), 2);

    b.project.receive(a.project.log(), &reg);
    b.recall(id);
    b.update(id);
    b.recall(id);
    assert_eq!(b.shown(), expect(&[("View 1", 2.0)]));
    assert_eq!(b.sections().len(), 2, "B's own section and one copy");
    b.assert_no_copy_in_the_log(&[id], &[section(1, 0.0), section(7, 0.0)]);
}

#[test]
fn a_section_shown_beside_its_copy_stays_a_section_of_its_own() {
    let (reg, project, document, data) = part();
    let mut user = Eyes {
        reg: &reg,
        project,
        document,
        data,
    };
    user.set(section(1, 2.0));
    let id = user.save();
    user.recall(id);
    user.set(section(1, 6.0));
    for _ in 0..3 {
        user.update(id);
        let mut stored = user.stored(id);
        stored.sort_by(|a, b| a.1.total_cmp(&b.1));
        assert_eq!(stored, expect(&[("Section 1", 2.0), ("Section 1", 6.0)]));
        let ids: BTreeSet<Uuid> = user.stored_sections(id).iter().map(|s| s.id).collect();
        assert_eq!(ids.len(), 2);
        user.recall(id);
        assert_eq!(user.shown().len(), 2, "both cut");
        assert_eq!(user.sections().len(), 3, "no copy piles up");
    }
}

#[test]
fn every_baseline_but_the_one_saved_with_views_opens_without_a_render_setup() {
    let reg = modules::registry();
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../cadara/tests/data/baselines"
    );
    let mut opened = 0;
    for file in std::fs::read_dir(dir).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|e| e != "cadara") {
            continue;
        }
        let unpacked = storage::files::unarchive_project(&std::fs::read(&path).unwrap()).unwrap();
        let project = Project::from_bytes(&unpacked.project_file, &reg).unwrap();
        let view = project.create_view(&reg).unwrap();
        let setups = view
            .data_ids()
            .filter(|id| view.module_of(*id) == Some(RENDER_SETUP_MODULE))
            .count();
        let with_views = path.file_stem().is_some_and(|stem| stem == "named-views");
        assert_eq!(setups, if with_views { 2 } else { 0 }, "{path:?}");
        opened += 1;
    }
    assert!(opened > 0, "no baseline found");
}

#[test]
fn the_baseline_saved_with_views_holds_two_views_in_each_document() {
    let reg = modules::registry();
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../cadara/tests/data/baselines/named-views.cadara"
    );
    let unpacked = storage::files::unarchive_project(&std::fs::read(path).unwrap()).unwrap();
    let project = Project::from_bytes(&unpacked.project_file, &reg).unwrap();
    let view = project.create_view(&reg).unwrap();
    let mut names: Vec<(String, Vec<String>)> = view
        .documents()
        .map(|document| {
            (
                document.name().into_owned(),
                views(&view, document.id)
                    .into_iter()
                    .map(|v| v.name)
                    .collect(),
            )
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            (
                "Untitled 1".to_owned(),
                vec!["Iso".to_owned(), "Section".to_owned()]
            ),
            (
                "Untitled 2".to_owned(),
                vec!["Iso".to_owned(), "Cut".to_owned()]
            ),
        ]
    );
}
