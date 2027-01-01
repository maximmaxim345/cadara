//! Work after every message: polls background work and lets the workspace catch up.

use crate::{App, Message};
use modeling_workspace::viewport::state::ModelingViewportState;
#[cfg(any(target_os = "macos", debug_driver))]
use viewport::gesture;
use workspace_kit::kinds::WorkspaceState;

impl App {
    /// Polls background work, then lets the workspace on screen catch up.
    pub(crate) fn refresh(&mut self) -> iced::Task<Message> {
        self.poll_autosave();
        self.tell_missing_worker();
        self.poll_library();
        self.poll_card_reads();
        self.pump_sessions();
        let arrived = self.take_arrivals();
        // After the changes that accept them.
        self.show_others_drafts();
        self.sync_read_only();
        self.sync_requests();
        self.close_lost_session_box();
        self.poll_step_reads();
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_archive_reads();
        self.poll_file_replaces();
        self.poll_thumbnails();
        self.renew_thumbnails();
        self.close_stale_submenu();
        self.expand_hovered_folder();
        self.show_held_tab();
        self.sync_in_place();
        self.close_vanished_tabs();
        self.let_hidden_scenes_go(iced::time::Instant::now());
        self.sync_scroll_input();
        self.sync_touch();
        self.sync_motion();
        self.drop_expired_notice();
        self.notice_failed_build();
        self.undo_for_tap();
        // The workspace on screen retains the cache itself, between its syncs.
        let refreshed = self.with_workspace(WorkspaceState::refresh);
        self.drop_stale_names();
        self.poll_export();
        self.sync_lesson();
        self.sync_goal();
        let Some(task) = refreshed else {
            self.model_cache.retain(&self.project_view);
            self.start_waiting_thumbnails();
            return arrived;
        };
        self.poll_history();
        self.show_kept_view();
        self.select_opened();
        self.frame_import();
        self.sync_retained_images();
        self.start_waiting_thumbnails();
        let workspace = arrived.chain(task.map(Message::Workspace));
        iced::Task::batch([workspace, self.reveal_branch_row()])
    }

    /// Says once when the build of the tab on screen failed, so the view keeps the model from before.
    fn notice_failed_build(&mut self) {
        let Some(tab) = self.tab() else {
            return;
        };
        if self
            .model_cache
            .take_failure_at(self.shown_view(), tab.data, tab.placed())
        {
            self.show_notice(
                "Building this change failed, so the view shows the model from before it.".into(),
            );
        }
    }

    /// Tells the view on screen whether the controls are at touch density and whether a finger was
    /// the last pointer, also one a button over the view took.
    fn sync_touch(&self) {
        let touch = icara::density::touch();
        let finger = icara::pointer::last_kind() == icara::pointer::Kind::Touch;
        let Some(tab) = self.tab() else {
            return;
        };
        let stale = tab
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.inbox.touch_density != touch || (finger && !s.view.pointer_touch));
        if stale {
            tab.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.touch_density = touch;
                    s.view.pointer_touch |= finger;
                });
        }
    }

    /// Tells the view on screen whether its camera jumps, as the system asks for less motion.
    fn sync_motion(&mut self) {
        let still = self.motion.reduced();
        let Some(tab) = self.tab() else {
            return;
        };
        let state = &tab.viewport.state;
        if state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.inbox.reduced_motion != still)
        {
            state.with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.reduced_motion = still;
            });
        }
    }

    /// Tells every tab the keys held now, as one left with Ctrl down never hears of its release.
    pub(crate) fn hold_modifiers(&self, held: iced::keyboard::Modifiers) {
        for tab in &self.tabs {
            tab.workspace.pointer(&tab.viewport, |pointer| {
                pointer.recognizer.set_modifiers(held);
            });
        }
    }

    /// Applies the Scroll input setting, the touchpad guess and the scale factor to the tab on
    /// screen.
    fn sync_scroll_input(&mut self) {
        let Some(tab) = self.tab() else {
            return;
        };
        let (input, touchpad_seen, scale_factor) =
            (self.scroll_input, self.touchpad_seen, self.scale_factor);
        let interface_scale = self.interface_scale;
        let seen = tab.workspace.pointer(&tab.viewport, |pointer| {
            let recognizer = pointer.recognizer;
            recognizer.set_scroll_input(input, touchpad_seen);
            if let Some(scale_factor) = scale_factor {
                recognizer.set_scale_factor(scale_factor);
            }
            recognizer.set_interface_scale(interface_scale);
            recognizer.touchpad_seen()
        });
        if let Some(seen) = seen {
            self.touchpad_seen = seen;
        }
    }

    /// Zooms the view on screen by a touchpad pinch, as the ctrl + pixel scroll a browser sends,
    /// while the pointer rests on the free part of the viewport.
    #[cfg(any(target_os = "macos", debug_driver))]
    pub(crate) fn pinch(&self, magnification: f32) {
        use iced::keyboard::{Event, Modifiers};
        if self.active_tab != crate::home::ActiveTab::Document {
            return;
        }
        let Some(tab) = self.tab() else {
            return;
        };
        let Some((cursor, modifiers)) = tab
            .workspace
            .pointer(&tab.viewport, |pointer| {
                Some((pointer.free_at?, pointer.recognizer.modifiers()))
            })
            .flatten()
        else {
            return;
        };
        let pixels = (1.0 + magnification).max(0.1).ln() / gesture::PIXEL_ZOOM
            * self.scale_factor.unwrap_or(1.0)
            / self.interface_scale;
        for event in [
            iced::Event::Keyboard(Event::ModifiersChanged(modifiers | Modifiers::CTRL)),
            iced::Event::Mouse(iced::mouse::Event::WheelScrolled {
                delta: iced::mouse::ScrollDelta::Pixels { x: 0.0, y: pixels },
            }),
            iced::Event::Keyboard(Event::ModifiersChanged(modifiers)),
        ] {
            tab.viewport.inject_event(event, cursor);
        }
    }

    /// Something waits for time to pass: an autosave, storing the user of the install, a menu or
    /// folder delay, what others wrote, or browser storage.
    pub(crate) fn waits_on_time(&self) -> bool {
        self.autosave
            .as_ref()
            .is_some_and(storage::files::Autosave::pending)
            || self
                .open_projects
                .iter()
                .any(|open| open.autosave.pending())
            || !self.user.stored()
            || !self.loading_attachments.is_empty()
            || (self.reads_cards() && !self.reads_cards_by_frame())
            || self.arrivals_wait()
            || self.others_drafts.waits()
            || self.passes_point()
            || self.lacks_words()
            || self.reads_history()
            || self.reviews_on_time()
            || storage::fs::store().busy()
            || self
                .home
                .menu
                .as_ref()
                .is_some_and(|m| m.submenu_closes.is_some())
            || self
                .home
                .drag
                .as_ref()
                .is_some_and(|d| d.moved && (d.over.is_some() || d.over_tab.is_some()))
    }
}
