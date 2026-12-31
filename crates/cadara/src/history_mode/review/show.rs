//! Which state and document the tab of a review shows, and the way back to the point from before.

use super::super::follow::Follow;
use super::super::{copy_at, read_only, taken_over, HistoryMode, USER_STATE};
use super::{review_in, State};
use crate::App;
use drawing_workspace::sheet_view::SheetState;
use modeling_workspace::viewport::state::{FitIfCovered, ModelingViewportState};
use workspace_kit::kinds::WorkspaceState;

impl App {
    /// Selects the object of the selected item once the view of the tab at `index` can.
    pub(super) fn select_reviewed(&mut self, index: usize) {
        let layout = self.page().layout();
        let tab = &mut self.tabs[index];
        let shown = &tab.viewport.state;
        let ready = shown.plugin_state::<ModelingViewportState>().is_some()
            || shown.plugin_state::<SheetState>().is_some();
        let Some(review) = tab.history.as_deref_mut().and_then(HistoryMode::review_mut) else {
            return;
        };
        if review.listed.is_none() || review.absent {
            review.selects = false;
        }
        if !review.selects || !ready {
            return;
        }
        review.selects = false;
        if std::mem::take(&mut review.frames) {
            frame_clear(&tab.viewport, &layout);
        }
        let object = review
            .selected
            .as_ref()
            .and_then(|place| place.object.clone());
        let found =
            self.with_workspace(|workspace, lend| workspace.select_object(lend, object.as_ref()));
        if let Some(review) = review_in(&mut self.tabs, index) {
            review.missing = object.is_some() && found == Some(false);
        }
    }

    /// Shows `state` in the tab at `index`, keeping the model on screen until its own lands, with
    /// the same camera. Another document takes the tab over with a view of its own.
    pub(super) fn show_state(&mut self, index: usize, state: State) {
        let tab = &mut self.tabs[index];
        let Some(history) = tab.history.as_deref_mut() else {
            return;
        };
        let own = history.home().map(|(_, data)| data);
        let Some(review) = history.review.as_deref_mut() else {
            return;
        };
        review.state = state;
        let Some(listed) = &review.listed else {
            return;
        };
        let copy = listed.states[state as usize].read_only_at(&self.reg, None, USER_STATE);
        let from = Some((&history.project, history.since));
        let Some((project, view, since)) =
            copy.ok().and_then(|copy| taken_over(copy, &self.reg, from))
        else {
            return;
        };
        // A saved view has no workspace of its own, and nothing in that of its document to select.
        let data = view.home_of(review.data);
        review.selects = review.selected.is_some() && data == review.data;
        review.missing = false;
        let owner = view.owner_of(data);
        review.absent = owner.is_none();
        let Some(document) = owner else {
            review.follow.stop();
            return;
        };
        let other = tab.data != data;
        if other {
            let Some((workspace, viewport)) = read_only(&view, &self.model_cache, data) else {
                review.absent = true;
                return;
            };
            viewport.set_bounds(tab.viewport.bounds());
            let left = std::mem::replace(&mut tab.viewport, viewport);
            if !history.carry {
                let left = history.back.take().unwrap_or(left);
                review.left.insert(tab.data, left);
            }
            tab.document = document;
            tab.data = data;
            tab.workspace = workspace;
            tab.menu = None;
            history.back = review.left.remove(&data);
            history.carry = own == Some(data) && history.back.is_none();
            review.frames = !history.carry && history.back.is_none();
            review.follow = Follow::new(None);
        }
        review.follow.take(Some(state), &view);
        history.project = project;
        history.view = view;
        history.since = since;
        self.with_workspace(if other {
            WorkspaceState::enter
        } else {
            WorkspaceState::point_changed
        });
    }

    /// Closes the review of the tab at `index` without a trace and shows the selected point again.
    pub(super) fn close_review(&mut self, index: usize) {
        let log_mark = self.log_mark();
        let tab = &mut self.tabs[index];
        let Some(history) = tab.history.as_deref_mut() else {
            return;
        };
        let Some(mut review) = history.review.take() else {
            return;
        };
        // The choices written since lie past the point that was the present.
        let at_present = history.selected == history.present() && history.preview().is_none();
        let refresh = review.of_left() && at_present;
        if review.of_left() && history.log_mark != log_mark {
            // What is being read by now lacks the choices.
            history.reading = None;
            history.left = 0;
        }
        let point = &history.points[history.selected];
        let from = Some((&history.project, history.since));
        let present = || {
            let present = self.project.read_only_at(&self.reg, None, USER_STATE);
            taken_over(present.ok()?, &self.reg, from)
        };
        let copy = if !point.exists {
            None
        } else if refresh {
            present()
        } else {
            copy_at(&self.project, &self.reg, point, from)
        };
        let exists = copy.is_some();
        // The workspace needs its document also where the view of a point without it is empty.
        let copy = copy.or_else(present);
        let home = history.home().filter(|(_, data)| *data != tab.data);
        if let Some((document, data)) = home {
            let view = copy
                .as_ref()
                .map_or(&self.project_view, |(_, view, _)| view);
            if let Some((workspace, viewport)) = read_only(view, &self.model_cache, data) {
                viewport.set_bounds(tab.viewport.bounds());
                tab.document = document;
                tab.data = data;
                tab.workspace = workspace;
                tab.viewport = viewport;
                history.back = review.left.remove(&data);
                history.carry = history.back.is_none();
            }
        }
        tab.menu = None;
        let selected = history.selected;
        match copy {
            Some(copy) => history.take(selected, copy),
            None => history.leave_view(selected),
        }
        if !exists {
            history.leave_view(selected);
        }
        if self.active_doc == Some(index) {
            self.with_workspace(if home.is_some() {
                WorkspaceState::enter
            } else {
                WorkspaceState::point_changed
            });
        }
        if refresh {
            self.show_lines(index, true);
        }
    }
}

/// Moves the scene of `viewport` out from under the panels of `layout`, zooming out only where it
/// is too large.
fn frame_clear(viewport: &viewport::Viewport, layout: &workspace::Layout) {
    let fit = FitIfCovered {
        covers: workspace_kit::view_frame::idle_covers(viewport, layout, true),
        zoom_out: true,
        pan_first: true,
        ..FitIfCovered::default()
    };
    viewport
        .state
        .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.fit_if_covered = Some(fit));
}
