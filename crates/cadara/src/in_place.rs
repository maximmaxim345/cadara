//! Editing a placed part in place, inside its Assembly's tab, and going back to the Assembly.

use crate::tabs::Host;
use crate::App;
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::state::ModelingViewportState;
use nalgebra::Isometry3;
use workspace_kit::kinds::WorkspaceState;

/// How far the instance may move before the view of the part follows it, in millimeters.
const MOVED: f64 = 1e-9;

impl App {
    /// Edits the source of `instance` of the Assembly on screen in place, inside its tab: the
    /// part's workspace takes the tab, the Assembly's waits in [`crate::tabs::Tab::host`] as
    /// it was left.
    pub(crate) fn edit_in_place(&mut self, instance: uuid::Uuid) {
        let Some(index) = self.active_doc else {
            return;
        };
        let tab = &self.tabs[index];
        if tab.host.is_some() {
            return;
        }
        let (path, host) = (tab.path.clone(), tab.data);
        let (Some(view), Some(cache)) = (
            self.project_view_of(&path).cloned(),
            self.model_cache_of(&path).cloned(),
        ) else {
            return;
        };
        let Some((source, stored)) = view
            .open_data_by_id::<assembly_module::AssemblyModule>(host)
            .and_then(|assembly| {
                let instance = assembly.persistent.instance(instance)?;
                Some((
                    instance.source,
                    modeling_module::occurrence::isometry(&instance.placement),
                ))
            })
        else {
            return;
        };
        let (Some(document), Some(part)) = (
            view.owner_of(source),
            crate::workspaces::kinds().workspace(&view, &cache, source),
        ) else {
            return;
        };
        // An instance its overrides keep from building has no drawn place: it opens where it
        // is stored, so the Design tree can show why it fails.
        let (placement, camera) = shown_placement(&tab.viewport, instance)
            .unwrap_or_else(|| (stored, shown_camera(&tab.viewport)));
        let names = instance_names(&view, host, instance);
        let drafted = crate::workspaces::kinds().has_draft(&view, source);
        self.close_drawer();
        self.with_workspace(WorkspaceState::leave);
        self.keep_export(index, true);
        self.refresh_shown_thumbnail();
        let tab = &mut self.tabs[index];
        let in_place = workspace::InPlace { host, instance };
        let mut viewport = viewport::Viewport::new(std::sync::Arc::clone(&view));
        viewport.set_bounds(tab.viewport.bounds());
        viewport.pipeline = part.embedded_pipeline(
            &tab.workspace,
            workspace::Hosting { instance, source },
            in_place,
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
            Some(at) if at.instance == placed => return,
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
        tab.data = host.at.host;
        tab.workspace = host.workspace;
        host.viewport.set_bounds(tab.viewport.bounds());
        tab.viewport = host.viewport;
        tab.menu = None;
        tab.doc_rename = None;
        let path = tab.path.clone();
        if let Some(cache) = self.model_cache_of(&path) {
            cache.release_hosting(host.at.host, host.at.instance);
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
                host.names = instance_names(&view, host.at.host, host.at.instance);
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
        let placed = cache
            .and_then(|cache| cache.hosted_placement(host.at.host, host.at.instance, tab.data));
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
                workspace::Hosting {
                    instance: host.at.instance,
                    source: tab.data,
                },
                workspace::InPlace {
                    host: host.at.host,
                    instance: host.at.instance,
                },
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
                    ViewRequest::AroundClicked(instance) => Some(*instance),
                    _ => None,
                })
            })
            .and_then(|clicked| clicked.last().copied());
        let Some((clicked, host)) = clicked.zip(tab.host.as_deref_mut()) else {
            return;
        };
        if !host.explained.insert(clicked) {
            return;
        }
        let tab = &self.tabs[index];
        let Some((view, host)) = self.project_view_of(&tab.path).zip(tab.host.as_deref()) else {
            return;
        };
        let name = shown_name(view, host, clicked);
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

    /// What ends editing in place in the tab at `index`: its instance or its part gone.
    fn in_place_gone(&self, index: usize) -> Option<String> {
        let tab = self.tabs.get(index)?;
        let host = tab.host.as_ref()?;
        let view = self.project_view_of(&tab.path)?;
        let assembly = view.open_data_by_id::<assembly_module::AssemblyModule>(host.at.host)?;
        let (instance, part) = &host.names;
        if view.module_of(tab.data).is_none() {
            return Some(if host.drafted {
                format!(
                    "{part} was deleted, so editing in place ended. Its unfinished edit comes back if the deletion is undone."
                )
            } else {
                format!("{part} was deleted, so editing in place ended.")
            });
        }
        (assembly.persistent.instance(host.at.instance).is_none())
            .then(|| format!("{instance} was removed, so editing in place ended."))
    }
}

/// Where the Assembly on `viewport` drew `instance`, and its camera with whether it is
/// orthographic, `None` before it drew the instance.
fn shown_placement(
    viewport: &viewport::Viewport,
    instance: uuid::Uuid,
) -> Option<(Isometry3<f64>, Option<crate::tabs::HostCamera>)> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    let model = state.view.model.as_ref()?;
    let placement = model
        .0
        .occurrences
        .iter()
        .find(|occurrence| occurrence.id == instance)?
        .placement;
    Some((placement, shown_camera(viewport)))
}

/// The camera of the Assembly on `viewport`, with whether it is orthographic.
fn shown_camera(viewport: &viewport::Viewport) -> Option<crate::tabs::HostCamera> {
    let state = viewport.state.plugin_state::<ModelingViewportState>()?;
    Some((state.view.camera.clone(), state.view.orthographic))
}

/// The name of the part or the copy of a pattern `placed` in the assembly of `host`, as its view
/// shows it.
fn shown_name(view: &project::ProjectView, host: &Host, placed: uuid::Uuid) -> String {
    let state = host.viewport.state.plugin_state::<ModelingViewportState>();
    let model = state.as_ref().and_then(|state| state.view.model.as_ref());
    let occurrence = model.and_then(|m| m.0.occurrences.iter().find(|o| o.id == placed));
    let assembly = view.open_data_by_id::<assembly_module::AssemblyModule>(host.at.host);
    match (occurrence, assembly) {
        (Some(occurrence), Some(assembly)) => workspace_kit::documents::occurrence_name(
            view,
            assembly.persistent.instances(),
            occurrence,
        ),
        _ => instance_names(view, host.at.host, placed).0,
    }
}

/// The names of `instance` of the assembly `host` and of its part, as its Parts row shows them.
fn instance_names(
    view: &project::ProjectView,
    host: project::DataId,
    instance: uuid::Uuid,
) -> (String, String) {
    let Some(assembly) = view.open_data_by_id::<assembly_module::AssemblyModule>(host) else {
        return (String::new(), String::new());
    };
    let instances = assembly.persistent.instances();
    let part = instances
        .iter()
        .find(|i| i.id == instance)
        .map_or_default(|i| workspace_kit::documents::source_name(view, i.source));
    (
        workspace_kit::documents::instance_name(view, instances, instance),
        part,
    )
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
