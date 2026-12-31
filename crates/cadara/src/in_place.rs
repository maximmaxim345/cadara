//! Editing a placed part in place, inside its Assembly's tab, and going back to the Assembly.

use crate::tabs::Host;
use crate::App;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;
use nalgebra::Isometry3;
use workspace_kit::documents;
use workspace_kit::kinds::WorkspaceState;

/// How far the instance may move before the view of the part follows it, in millimeters.
const MOVED: f64 = 1e-9;

impl App {
    /// Edits the part that the instances of `way` lead to from the Assembly on screen in place,
    /// inside its tab: the part's workspace takes the tab, the Assembly's waits in
    /// [`crate::tabs::Tab::host`] as it was left.
    pub(crate) fn edit_in_place(&mut self, way: &[uuid::Uuid]) {
        let Some(index) = self.active_doc else {
            return;
        };
        let tab = &self.tabs[index];
        if tab.host.is_some() {
            return;
        }
        let path = tab.path.clone();
        let (Some(view), Some(cache)) = (
            self.project_view_of(&path).cloned(),
            self.model_cache_of(&path).cloned(),
        ) else {
            return;
        };
        let Ok(place) = Place::of(&view, tab.data, way) else {
            return;
        };
        let source = place.source();
        let (Some(document), Some(part)) = (
            view.owner_of(source),
            crate::workspaces::kinds().workspace(&view, &cache, source),
        ) else {
            return;
        };
        // An instance its overrides keep from building has no drawn place: it opens where it
        // is stored, so the Design tree can show why it fails.
        let (placement, camera) = shown_placement(&tab.viewport, way)
            .unwrap_or_else(|| (place.stored, shown_camera(&tab.viewport)));
        let (names, sources) = (place.names(&view), place.sources);
        let drafted = crate::workspaces::kinds().has_draft(&view, source);
        self.close_drawer();
        self.with_workspace(WorkspaceState::leave);
        self.keep_export(index, true);
        self.refresh_shown_thumbnail();
        let tab = &mut self.tabs[index];
        let in_place = place.at;
        let mut viewport = viewport::Viewport::new(std::sync::Arc::clone(&view));
        viewport.set_bounds(tab.viewport.bounds());
        viewport.pipeline = part.embedded_pipeline(
            &tab.workspace,
            in_place.hosting(source),
            in_place.clone(),
            placement,
        );
        #[cfg(not(target_arch = "wasm32"))]
        viewport
            .state
            .set_spawner(workspace_kit::background::spawner());
        let workspace = std::mem::replace(&mut tab.workspace, part);
        let host_viewport = std::mem::replace(&mut tab.viewport, viewport);
        tab.host = Some(Box::new(Host {
            document: tab.document,
            at: in_place,
            workspace,
            viewport: host_viewport,
            placement,
            camera,
            names,
            sources,
            drafted,
            explained: std::collections::BTreeSet::new(),
        }));
        tab.document = document;
        tab.data = source;
        tab.menu = None;
        tab.doc_rename = None;
        self.with_workspace(WorkspaceState::enter);
        let view = self.project_view.clone();
        self.tabs[index].viewport.update(view);
    }

    /// Selects `placed` of the assembly `data` in the tab on screen, which was opened for it, once
    /// its view exists. A tab editing another of its parts in place goes back to the assembly.
    pub(crate) fn select_once_open(&mut self, data: project::DataId, placed: uuid::Uuid) {
        let Some(tab) = self.tab().filter(|tab| tab.home().1 == data) else {
            return;
        };
        match tab.in_place() {
            Some(at) if *at.way == [placed] => return,
            Some(_) => self.back_to_host(),
            None => {}
        }
        if let Some(tab) = self.tab_mut() {
            tab.selects = Some(placed);
        }
    }

    /// Selects what the tab on screen was opened for.
    pub(crate) fn select_opened(&mut self) {
        let ready = self.tab().is_some_and(|tab| {
            tab.selects.is_some()
                && tab
                    .viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .is_some_and(|state| state.view.model.is_some())
        });
        if !ready {
            return;
        }
        let Some(placed) = self.tab_mut().and_then(|tab| tab.selects.take()) else {
            return;
        };
        let object = serde_json::json!({ "instance": placed });
        self.with_workspace(|workspace, lend| workspace.select_object(lend, Some(&object)));
    }

    /// Ends editing in place in the tab on screen, showing the Assembly as it was left.
    pub(crate) fn back_to_host(&mut self) {
        if let Some(index) = self.active_doc {
            self.close_drawer();
            self.end_in_place(index, None);
        }
    }

    /// Ends editing in place in the tab at `index`, which says `notice` once it is on screen.
    fn end_in_place(&mut self, index: usize, notice: Option<String>) {
        if self.tabs.get(index).is_none_or(|tab| tab.host.is_none()) {
            return;
        }
        let shown = self.active_doc == Some(index);
        let tab = &self.tabs[index];
        // A part deleted meanwhile has no data left for its workspace to save from.
        let part_left = self
            .project_view_of(&tab.path)
            .is_some_and(|view| view.module_of(tab.data).is_some());
        if part_left {
            self.close_workspace(index);
            if shown {
                self.with_workspace(WorkspaceState::leave);
            }
        }
        self.keep_export(index, true);
        if shown {
            self.refresh_shown_thumbnail();
        }
        let tab = &mut self.tabs[index];
        let host = *tab.host.take().expect("checked above");
        let part = tab.data;
        tab.document = host.document;
        tab.data = host.at.around;
        tab.workspace = host.workspace;
        host.viewport.set_bounds(tab.viewport.bounds());
        tab.viewport = host.viewport;
        tab.menu = None;
        tab.doc_rename = None;
        let path = tab.path.clone();
        if let Some(cache) = self.model_cache_of(&path) {
            cache.release_hosting(host.at.around, &host.at.way, host.at.host);
        }
        if shown {
            self.with_workspace(WorkspaceState::enter);
            let view = self.project_view.clone();
            self.tabs[index].viewport.update(view);
        }
        self.tabs[index].notice = notice;
        self.show_tab_notice();
        log::debug!("editing {part:?} in place ended");
    }

    /// Ends editing in place where the instance or its part is gone, and in the tab on screen
    /// hands the Assembly's camera to the part's view and follows the instance where it moves.
    pub(crate) fn sync_in_place(&mut self) {
        for index in 0..self.tabs.len() {
            if let Some(notice) = self.in_place_gone(index) {
                self.end_in_place(index, Some(notice));
            }
            let Some(view) = self.project_view_of(&self.tabs[index].path).cloned() else {
                continue;
            };
            let data = self.tabs[index].data;
            if let Some(host) = self.tabs[index].host.as_deref_mut() {
                if let Ok(place) = Place::of(&view, host.at.around, &host.at.way) {
                    host.names = place.names(&view);
                }
                host.drafted = crate::workspaces::kinds().has_draft(&view, data);
            }
        }
        self.show_tab_notice();
        let Some(index) = self.active_doc else {
            return;
        };
        self.explain_around_click(index);
        let cache = self.model_cache_of(&self.tabs[index].path).cloned();
        let tab = &mut self.tabs[index];
        let Some(host) = tab.host.as_deref_mut() else {
            return;
        };
        if let Some((camera, orthographic)) = &host.camera {
            let (rotation, translation) = glam_of(&host.placement.inverse());
            let adopted =
                tab.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.adopt_view(camera, *orthographic, rotation, translation);
                    });
            if adopted.is_some() {
                host.camera = None;
            }
        }
        let placed =
            cache.and_then(|cache| cache.hosted_placement(host.at.around, &host.at.way, tab.data));
        if let Some(placement) = placed.filter(|placed| moved(&host.placement, placed)) {
            // The part's view moves with the instance, so the Assembly around it stays put.
            let (rotation, translation) = glam_of(&(placement.inverse() * host.placement));
            tab.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.move_view(rotation, translation);
                });
            host.placement = placement;
            tab.viewport.pipeline = tab.workspace.embedded_pipeline(
                &host.workspace,
                host.at.hosting(tab.data),
                host.at.clone(),
                placement,
            );
        }
    }

    /// Says why a click on a part around the one edited in place picks nothing, once for each part.
    fn explain_around_click(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        let clicked = tab
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.outbox.take(|request| match request {
                    ViewRequest::AroundClicked(way) => Some(way.clone()),
                    _ => None,
                })
            })
            .and_then(|mut clicked| clicked.pop());
        let Some((mut clicked, host)) = clicked.zip(tab.host.as_deref_mut()) else {
            return;
        };
        // What it lies in together with the edited part is not what was clicked.
        let shared = host.at.way.iter().zip(&clicked);
        let shared = shared.take_while(|(on_way, id)| on_way == id).count();
        clicked.truncate(shared + 1);
        if !host.explained.insert(clicked.clone()) {
            return;
        }
        let tab = &self.tabs[index];
        let Some((view, host)) = self.project_view_of(&tab.path).zip(tab.host.as_deref()) else {
            return;
        };
        let name = shown_name(view, host, &clicked);
        self.show_notice(format!(
            "{name} is only shown. A part can't use the faces of other parts, so type the size or use a parameter of the assembly."
        ));
    }

    /// Shows the notice the tab on screen keeps for when it shows again.
    fn show_tab_notice(&mut self) {
        if self.active_tab != crate::home::ActiveTab::Document {
            return;
        }
        if let Some(notice) = self.tab_mut().and_then(|tab| tab.notice.take()) {
            self.show_notice(notice);
        }
    }

    /// What ends editing in place in the tab at `index`: its part or what leads to it gone.
    fn in_place_gone(&self, index: usize) -> Option<String> {
        let tab = self.tabs.get(index)?;
        let host = tab.host.as_ref()?;
        let view = self.project_view_of(&tab.path)?;
        view.module_of(host.at.around)?;
        let Names { placed, part } = &host.names;
        if view.module_of(tab.data).is_none() {
            return Some(if host.drafted {
                format!(
                    "{part} was deleted, so editing in place ended. Its unfinished edit comes back if the deletion is undone."
                )
            } else {
                format!("{part} was deleted, so editing in place ended.")
            });
        }
        let (gone, how) = way_ends(view, &host.at, &host.sources)?;
        let how = match how {
            Ended::Removed => "removed",
            Ended::Replaced => "replaced",
            Ended::Deleted => "deleted",
        };
        let name = placed.get(gone).or_else(|| placed.last())?;
        Some(format!("{name} was {how}, so editing in place ended."))
    }
}

/// Why an instance leads to the part edited in place no more.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Removed,
    /// It places something else.
    Replaced,
    /// The assembly it placed is gone.
    Deleted,
}

/// The first of the instances of `at` that leads to the part no more, by its index, `None` while
/// all of them do. `sources` is what each of them placed when editing it began.
pub fn way_ends(
    view: &project::ProjectView,
    at: &workspace::InPlace,
    sources: &[project::DataId],
) -> Option<(usize, Ended)> {
    match Place::of(view, at.around, &at.way) {
        // Another assembly in its place may hold an instance with the id of the next one.
        Ok(place) => Some((place.replaced(sources)?, Ended::Replaced)),
        // What took the place of an assembly on the way may lack the next instance.
        Err(Gone::Instance(index)) => {
            let before = Place::of(view, at.around, &at.way[..index]).ok();
            let replaced = before.and_then(|before| before.replaced(sources));
            Some(replaced.map_or((index, Ended::Removed), |index| (index, Ended::Replaced)))
        }
        Err(Gone::Assembly(index)) => Some((index, Ended::Deleted)),
    }
}

/// The names of the instances leading to a part edited in place, the outermost first, and of the
/// part, as their Parts rows show them.
pub struct Names {
    placed: Vec<String>,
    part: String,
}

impl Names {
    /// The instances, the outermost first.
    pub(crate) fn placed(&self) -> &[String] {
        &self.placed
    }

    /// The instance and the placed assemblies around it, like "Bolt 2 in Gearbox".
    pub(crate) fn instance(&self) -> String {
        let around = self.placed.iter().cloned();
        let named = around.reduce(|around, name| documents::placed_in(&name, &around));
        named.unwrap_or_default()
    }
}

/// What leads to a part no more: the instance at an index of the way, or the assembly it placed.
enum Gone {
    Instance(usize),
    Assembly(usize),
}

/// What the instances of a way lead to, as the project holds them.
struct Place {
    at: workspace::InPlace,
    /// What each of the instances places, the part last.
    sources: Vec<project::DataId>,
    /// Where it lies in the outermost assembly by the placements the instances store.
    stored: Isometry3<f64>,
}

impl Place {
    /// What the instances of `way` lead to from the assembly `around`. An empty way leads nowhere.
    fn of(
        view: &project::ProjectView,
        around: project::DataId,
        way: &[uuid::Uuid],
    ) -> Result<Self, Gone> {
        let mut host = around;
        let mut sources = Vec::with_capacity(way.len());
        let mut stored = Isometry3::identity();
        for (index, id) in way.iter().enumerate() {
            host = sources.last().copied().unwrap_or(around);
            let assembly = view
                .open_data_by_id::<assembly_module::AssemblyModule>(host)
                .ok_or_else(|| Gone::Assembly(index.saturating_sub(1)))?;
            let instance = (assembly.persistent.instance(*id)).ok_or(Gone::Instance(index))?;
            stored *= modeling_module::occurrence::isometry(&instance.placement);
            sources.push(instance.source);
        }
        if sources.is_empty() {
            return Err(Gone::Instance(0));
        }
        let at = workspace::InPlace::at(around, way, host);
        Ok(Self {
            at,
            sources,
            stored,
        })
    }

    /// The part itself.
    fn source(&self) -> project::DataId {
        *self.sources.last().expect("checked in `Self::of`")
    }

    /// The first of the instances that places something else than `before`.
    fn replaced(&self, before: &[project::DataId]) -> Option<usize> {
        let mut placed = self.sources.iter().zip(before);
        placed.position(|(now, before)| now != before)
    }

    fn names(&self, view: &project::ProjectView) -> Names {
        let mut host = self.at.around;
        let mut placed = Vec::new();
        for id in self.at.way.iter() {
            placed.push(instance_name(view, host, *id));
            let assembly = view.open_data_by_id::<assembly_module::AssemblyModule>(host);
            let instance = assembly.and_then(|a| a.persistent.instance(*id).cloned());
            let Some(instance) = instance else {
                break;
            };
            host = instance.source;
        }
        Names {
            placed,
            part: documents::source_name(view, self.source()),
        }
    }
}

/// Where the Assembly on `viewport` drew what the instances of `way` lead to, and its camera with
/// whether it is orthographic, `None` before it drew that.
fn shown_placement(
    viewport: &viewport::Viewport,
    way: &[uuid::Uuid],
) -> Option<(Isometry3<f64>, Option<crate::tabs::HostCamera>)> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    let model = state.view.model.as_ref()?;
    let placement = model.0.placed_at(way)?.placement;
    Some((placement, shown_camera(viewport)))
}

/// The camera of the Assembly on `viewport`, with whether it is orthographic.
fn shown_camera(viewport: &viewport::Viewport) -> Option<crate::tabs::HostCamera> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    Some((state.view.camera.clone(), state.view.orthographic))
}

/// The name of the part or the copy of a pattern the instances of `way` lead to from the assembly
/// of `host`, as its view shows it.
fn shown_name(view: &project::ProjectView, host: &Host, way: &[uuid::Uuid]) -> String {
    let state = host.viewport.state.plugin_state::<ModelingViewportState>();
    let model = state.as_ref().and_then(|state| state.view.model.as_ref());
    let placed = model.and_then(|model| model.0.placed_at(way));
    let Some(placed) = placed else {
        return "This part".into();
    };
    let within = match placed.path[..] {
        [.., within, _] => within.data,
        _ => host.at.around,
    };
    let assembly = view.open_data_by_id::<assembly_module::AssemblyModule>(within);
    let instances = assembly.map_or_default(|a| a.persistent.instances());
    documents::occurrence_name(view, instances, placed.occurrence())
}

/// The name of `instance` of the assembly `host`, as its Parts row shows it.
fn instance_name(
    view: &project::ProjectView,
    host: project::DataId,
    instance: uuid::Uuid,
) -> String {
    let assembly = view.open_data_by_id::<assembly_module::AssemblyModule>(host);
    let instances = assembly.map_or_default(|a| a.persistent.instances());
    documents::instance_name(view, instances, instance)
}

/// Whether `placed` lies elsewhere than `placement`.
fn moved(placement: &Isometry3<f64>, placed: &Isometry3<f64>) -> bool {
    (placement.inverse() * placed).translation.vector.norm() > MOVED
        || (placement.rotation.angle_to(&placed.rotation)) > MOVED
}

/// `isometry` as the rotation and translation the view state takes.
#[allow(clippy::cast_possible_truncation, reason = "the view works in f32")]
fn glam_of(isometry: &Isometry3<f64>) -> (glam::Quat, glam::Vec3) {
    let q = isometry.rotation.into_inner().coords;
    let t = isometry.translation.vector;
    (
        glam::Quat::from_xyzw(q.x as f32, q.y as f32, q.z as f32, q.w as f32).normalize(),
        glam::Vec3::new(t.x as f32, t.y as f32, t.z as f32),
    )
}
