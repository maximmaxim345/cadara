//! How far the view is in drawing what a tab in History shows: a point of the timeline, or a
//! state of a merge.

use drawing_workspace::sheet_view::SheetState;
use model_cache::ModelCache;
use modeling_workspace::viewport::state::ModelingViewportState;
use project::{DataId, ProjectView};
use std::sync::Arc;

/// How far the view is in drawing what the tab shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landing {
    /// The model on screen is the shown one's.
    Landed,
    /// The workspace has not taken up the shown copy yet.
    Taking,
    /// The workspace took up the copy with this viewport version.
    Drawing(u64),
    /// The build of the copy taken up with this viewport version was stopped or failed, so the
    /// model on screen stays.
    Missing(u64),
}

/// Follows the view from one copy of the project to the next.
#[derive(Debug)]
pub struct Follow<P> {
    /// What the model on screen belongs to.
    pub on_screen: P,
    /// What was taken up since, with the views of the copies: the model of one passed on the way
    /// can land and show before the shown one's.
    pub asked: Vec<(P, Arc<ProjectView>)>,
    pub landing: Landing,
}

impl<P: Copy> Follow<P> {
    pub const fn new(on_screen: P) -> Self {
        Self {
            on_screen,
            asked: Vec::new(),
            landing: Landing::Landed,
        }
    }

    /// Waits for the model of `view`, the copy of `what`.
    pub fn take(&mut self, what: P, view: &Arc<ProjectView>) {
        self.asked.push((what, Arc::clone(view)));
        self.landing = Landing::Taking;
    }

    /// Waits for nothing, where there is nothing to show.
    pub fn stop(&mut self) {
        self.asked.clear();
        self.landing = Landing::Landed;
    }

    /// Notes which copy the model of `data` that `viewport` drew belongs to. Gives back whether
    /// it is the newest one the view asked for, `None` before the first.
    pub fn note_drawn(
        &mut self,
        viewport: &viewport::Viewport,
        cache: &ModelCache,
        data: DataId,
    ) -> Option<bool> {
        let state = viewport.state.plugin_state::<ModelingViewportState>()?;
        let model = state.view.model.clone()?;
        let mut asked = self.asked.iter();
        let drawn = asked.rposition(|(_, view)| cache.is_shown(&model.0, view, data));
        if let Some(drawn) = drawn {
            self.on_screen = self.asked[drawn].0;
            self.asked.drain(..drawn);
        }
        Some(model.1)
    }

    /// Looks at what `viewport` drew of `data` for `shown`, whose copy has the view `view`.
    pub fn go_on(
        &mut self,
        shown: P,
        view: &Arc<ProjectView>,
        viewport: &viewport::Viewport,
        cache: &ModelCache,
        data: DataId,
    ) {
        if self.landing == Landing::Landed {
            return;
        }
        // A sheet has no model of its own and says itself what of it is missing.
        let sheet = viewport.state.plugin_state::<SheetState>().is_some();
        let newest = self.note_drawn(viewport, cache, data) == Some(true) || sheet;
        match self.landing {
            Landing::Taking => self.landing = Landing::Drawing(viewport.project_view_version),
            Landing::Drawing(version) | Landing::Missing(version) => {
                let state = &viewport.state;
                let builds =
                    state.computed_version() < version || state.pending() || cache.building(data);
                self.landing = if builds {
                    Landing::Drawing(version)
                } else if newest {
                    self.on_screen = shown;
                    self.asked.clear();
                    Landing::Landed
                } else if cache.shown_landed(view, data) {
                    // The next frame draws it.
                    Landing::Drawing(version)
                } else {
                    Landing::Missing(version)
                };
            }
            Landing::Landed => {}
        }
    }
}
