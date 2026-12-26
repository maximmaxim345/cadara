//! The thumbnail of a drawing while the project goes on without what it shows.

use drawing_workspace::DrawingWorkspace;
use iced::futures::future::FutureExt;
use model_cache::{Background, ModelCache};
use project::{DataId, Project, ProjectView};
use std::sync::{Arc, Mutex};
use storage::files::{deserialize_project, unarchive_project};
use workspace_kit::kinds::Kind;
use workspace_kit::ui::thumbnail::Rendered;

type Work = Box<dyn FnOnce() + Send>;

/// Holds the builds and lines it is given until the test runs them.
#[derive(Default)]
struct Held(Mutex<Vec<Work>>);

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Held")
    }
}

impl Background for Held {
    fn spawn(&self, work: Work) {
        self.0.lock().unwrap().push(work);
    }

    fn landed(&self) {
        workspace_kit::background::wake();
    }
}

/// The baseline `drawing`.
fn project() -> (Project, Arc<ProjectView>) {
    let archive = unarchive_project(include_bytes!("data/baselines/drawing.cadara")).unwrap();
    let reg = modules::registry();
    let project = deserialize_project(&archive.project_file, &reg).unwrap();
    let view = Arc::new(project.create_view(&reg).unwrap());
    (project, view)
}

fn document(view: &ProjectView, name: &str) -> DataId {
    let mut documents = view.documents();
    let found = documents.find(|document| document.name() == name);
    found.expect("the baseline has it").primary()
}

/// The project once the document of `data` is deleted.
fn without(mut project: Project, view: &Arc<ProjectView>, data: DataId) -> ProjectView {
    let mut cb = project::ChangeBuilder::from(&**view);
    let owner = view.owner_of(data).unwrap();
    view.open_document(owner).unwrap().delete(&mut cb);
    project.apply_changes(cb, &modules::registry()).unwrap();
    project.create_view(&modules::registry()).unwrap()
}

/// The thumbnail of `Plate drawing`, drawn while its part is deleted: before it looks at what
/// landed, the cache drops the models of the part, but not after the first `spared` landings.
fn drawn_while_deleted(spared: usize) -> Rendered {
    let (project, view) = project();
    let after = without(project, &view, document(&view, "Plate"));
    let held = Arc::new(Held::default());
    let cache = Arc::new(ModelCache::in_background(modules::kinds(), held.clone()));
    let mut thumbnail = Kind::of_workspace::<DrawingWorkspace>()
        .thumbnail(&cache, &view, document(&view, "Plate drawing"))
        .expect("a drawing draws its own thumbnail");
    for landed in 1..=20 {
        if let Some(rendered) = (&mut thumbnail).now_or_never() {
            return rendered;
        }
        let work = held.0.lock().unwrap().pop();
        work.expect("it waits for something")();
        if landed > spared {
            cache.retain(&after);
        }
    }
    panic!("the thumbnail never ends");
}

#[test]
fn a_thumbnail_gives_up_on_a_part_deleted_while_it_builds() {
    let rendered = drawn_while_deleted(0);
    assert!(matches!(rendered, Rendered::Failed), "{rendered:?}");
}

#[test]
fn a_thumbnail_is_drawn_of_a_part_deleted_while_its_lines_are_worked_out() {
    let rendered = drawn_while_deleted(1);
    assert!(matches!(rendered, Rendered::Image(_)), "{rendered:?}");
}
