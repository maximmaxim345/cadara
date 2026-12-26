//! The part's free view frame, its saved camera, and the shared analysis tools and view controls.

use crate::toolbar::words;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use assembly_module::interference::PieceId;
use modeling_module::body::PartId;
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_user_data::UserChange;
use modeling_module::section_view::SectionPlane;
use modeling_module::session_data::DraftOrigin;
use modeling_module::ModelingModule;
use modeling_workspace::viewport::plane_pick::PlaneCandidate;
use modeling_workspace::viewport::state::{FitIfCovered, ModelingViewportState};
use workspace_kit::analysis::{AnalysisMessage, Hold, InterferenceMessage};
use workspace_kit::view_frame::Framing;

/// Which dialog shows: the step's, the sketch's or its pattern's, the Section panel's, the Material dialog, or Export over any of them.
// The dialogs are independent of each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct DialogKey {
    step: Option<uuid::Uuid>,
    sketching: bool,
    pattern: bool,
    polygon: bool,
    section: Option<uuid::Uuid>,
    measure: bool,
    /// Whether the Flat pattern dialog shows a result, which it frames beside itself.
    flat_pattern: Option<bool>,
    /// Whether the open Interference panel shows the first result of its opening.
    interference: Option<bool>,
    material: bool,
    export: bool,
    /// The comment on a sheet.
    comment: Option<u64>,
}

impl PartWorkspace {
    /// Viewport margins under the floating header, the left column, the
    /// parameter dialog, the Section or Measure panel or Export, the view cube, and the suggestion bar.
    pub(crate) fn viewport_insets(&self, cx: &ViewCx<'_>) -> Option<iced::Padding> {
        let bar = self.bar_shown(cx);
        if self.selected_step.is_none()
            && !self.side_dialog_open()
            && self.export.is_none()
            && self.flat_pattern.is_none()
            && !self.comment_sheet_shown(cx)
            && !self.interfering(cx)
            && !self.measures(cx)
        {
            let insets = workspace_kit::view_frame::column_insets(cx.viewport, &cx.layout);
            return Some(if bar {
                iced::Padding {
                    bottom: workspace_kit::view_frame::bottom_with_suggestion_bar(
                        &cx.layout,
                        insets.bottom,
                        false,
                    ),
                    ..insets
                }
            } else {
                insets
            });
        }
        let layout = self.shown_layout(cx);
        let insets = workspace_kit::view_frame::dialog_insets(
            cx.viewport,
            &layout,
            cx.shared.dialog_height,
        )?;
        Some(if bar {
            iced::Padding {
                bottom: workspace_kit::view_frame::bottom_with_suggestion_bar(
                    &layout,
                    insets.bottom,
                    true,
                ),
                ..insets
            }
        } else {
            insets
        })
    }

    /// [`Self::dialog_layout`], or the plain one while Export or the import dialog takes its place.
    fn shown_layout(&self, cx: &ViewCx<'_>) -> workspace::Layout {
        if self.export.is_some() || self.open_drawing().is_some() {
            cx.layout
        } else {
            Self::dialog_layout(cx)
        }
    }

    /// The layout with the open dialog where the shell shows it, a sketch as a chip on Phone
    /// with the tool strip on the suggestion bar.
    pub(crate) fn dialog_layout(cx: &ViewCx<'_>) -> workspace::Layout {
        let sketch = Self::draft(cx)
            .is_some_and(|d| matches!(d.item.operation, ModelingOperation::Sketch(_)))
            && Self::pattern_draft(cx).is_none()
            && Self::fillet_draft(cx).is_none()
            && Self::transform_draft(cx).is_none()
            && Self::text_draft(cx).is_none();
        if sketch {
            cx.layout.chipped().with_strip()
        } else {
            cx.layout
        }
    }

    /// The floating panels over the sketch: the header, the left column, the sketch dialog, the view cube and the suggestion bar.
    fn sketch_covers(cx: &ViewCx<'_>, layout: &workspace::Layout) -> Vec<iced::Rectangle> {
        let mut covers =
            workspace_kit::view_frame::covers(cx.viewport, layout, cx.shared.dialog_height);
        covers.push(workspace_kit::view_frame::suggestion_bar_cover(
            cx.viewport,
            layout,
            Some(cx.shared.dialog_height),
        ));
        covers
    }

    /// Frames the scene beside the open dialog when the sketch reaches under a panel or out of the view, with `zoom_in` also when it shows small.
    pub(crate) fn request_sketch_fit(&self, cx: &ViewCx<'_>, zoom_in: bool) {
        let fit = FitIfCovered {
            draft: Self::draft(cx).map(|d| d.item.id),
            covers: Self::sketch_covers(cx, &self.shown_layout(cx)),
            zoom_out: true,
            zoom_in,
            ..FitIfCovered::default()
        };
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.fit_if_covered = Some(fit);
            });
    }

    /// Pans `focus` into the free area beside the open dialog when it reaches under a panel or out of the view.
    pub(crate) fn request_sketch_focus(cx: &ViewCx<'_>, focus: Vec<glam::Vec3>) {
        let fit = FitIfCovered {
            covers: Self::sketch_covers(cx, &Self::dialog_layout(cx)),
            zoom_out: true,
            focus,
            ..FitIfCovered::default()
        };
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.fit_if_covered = Some(fit);
            });
    }

    /// Tells the viewport which part of it fits, where the view cube goes and which panels cover the sketch.
    pub(crate) fn sync_free_frame(&self, cx: &ViewCx<'_>) {
        workspace_kit::view_frame::sync_free_frame(
            cx.viewport,
            &cx.layout,
            self.viewport_insets(cx),
        );
        let sketching = Self::session(cx).active_sketch.is_some();
        let covers = if sketching {
            Self::sketch_covers(cx, &self.shown_layout(cx))
        } else {
            vec![]
        };
        let (layout, dialog_height) = (Self::dialog_layout(cx), cx.shared.dialog_height);
        let floor = (sketching && self.bar_shown(cx)).then(|| {
            workspace_kit::view_frame::suggestion_bar_cover(
                cx.viewport,
                &layout,
                Some(dialog_height),
            )
        });
        let ceiling = workspace_kit::view_frame::header_cover(cx.viewport, &layout, dialog_height);
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.panel_covers = covers;
                s.inbox.value_floor = floor;
                s.inbox.value_ceiling = ceiling;
            });
    }

    /// Saves the camera of the document on screen for this user when it moved since it opened.
    pub(crate) fn save_view(cx: &mut Cx<'_>) {
        workspace_kit::view_frame::save_view::<ModelingModule, _>(
            cx,
            |user| user.view,
            UserChange::SetView,
        );
    }

    /// Shows the saved camera and the open draft of a newly shown document once its view exists.
    pub(crate) fn restore_document(&mut self, cx: &mut Cx<'_>) {
        if !self.restore_pending
            || cx
                .viewport
                .state
                .with_plugin_state_mut(|_: &mut ModelingViewportState| ())
                .is_none()
        {
            return;
        }
        self.restore_pending = false;
        let data = cx.view.open_data_by_id::<ModelingModule>(cx.data);
        // In place the view stays where the assembly showed it, which the shell hands over.
        let saved = data
            .and_then(|d| d.persistent_user.view)
            .filter(|_| cx.in_place.is_none());
        if let Some(saved) = saved {
            let cx = &cx.read();
            self.sync_free_frame(cx);
            workspace_kit::view_frame::restore_view(
                cx.viewport,
                &cx.layout,
                &saved,
                self.bar_shown(cx),
            );
        }
        self.show_reopened_draft(cx);
    }

    /// Shows the dialog of a draft opened again, picking the plane of a sketch outside sketch mode.
    pub(crate) fn show_reopened_draft(&mut self, cx: &mut Cx<'_>) {
        let Some(draft) = Self::draft(&cx.read()).cloned() else {
            return;
        };
        self.show_draft_dialog(cx);
        let sketching = Self::session(&cx.read()).active_sketch == Some(draft.item.id);
        if !sketching && matches!(draft.item.operation, ModelingOperation::Sketch(_)) {
            self.start_plane_pick(
                cx,
                match draft.origin {
                    DraftOrigin::New(_) => crate::sketch_plane::PlanePick::First,
                    DraftOrigin::Edit { .. } => crate::sketch_plane::PlanePick::Change,
                },
            );
        }
    }

    /// The dialog on screen, which its size sensor is keyed by.
    pub(crate) fn dialog_key(&self, cx: &ViewCx<'_>) -> DialogKey {
        DialogKey {
            step: self.selected_step,
            sketching: Self::session(cx).active_sketch.is_some(),
            pattern: Self::pattern_draft(cx).is_some()
                || Self::fillet_draft(cx).is_some()
                || Self::transform_draft(cx).is_some()
                || Self::text_draft(cx).is_some(),
            polygon: Self::polygon_draft(cx).is_some() || self.open_drawing().is_some(),
            section: self.analysis.section_edited(),
            measure: self.measures(cx),
            flat_pattern: self.laying_out(),
            material: self.material.is_some(),
            export: self.export.is_some(),
            comment: self
                .comment_sheet_shown(cx)
                .then(|| self.comments.card_key()),
            interference: self
                .analysis
                .interference_framed()
                .filter(|_| self.interfering(cx)),
        }
    }

    /// Whether the Measure panel shows, which a step's dialog and a sketch hide.
    fn measures(&self, cx: &ViewCx<'_>) -> bool {
        self.analysis.measuring() && !self.step_covers_analysis(cx)
    }

    /// Whether the Interference panel shows, which a step's dialog and a sketch hide.
    pub(crate) fn interfering(&self, cx: &ViewCx<'_>) -> bool {
        self.analysis.interfering() && !self.step_covers_analysis(cx)
    }

    fn step_covers_analysis(&self, cx: &ViewCx<'_>) -> bool {
        self.selected_step.is_some()
            || Self::draft(cx).is_some()
            || Self::session(cx).active_sketch.is_some()
    }

    /// Checks for interference again once the shown model changed and no step is edited.
    pub(crate) fn sync_interference(&mut self, cx: &ViewCx<'_>) {
        let covered = self.step_covers_analysis(cx);
        self.analysis.sync_interference(
            cx.viewport,
            &Self::session(cx).hidden_parts,
            covered.then_some(Hold::Drafting),
        );
    }

    /// Keeps the dialog's height, unless the Interference panel was drawn before the first result
    /// of its opening landed.
    pub(crate) fn dialog_resized(&self, cx: &mut Cx<'_>, size: iced::Size, framed: Option<bool>) {
        if framed.is_none() || self.analysis.interference_framed() == framed {
            cx.shared.dialog_height = size.height;
        }
    }

    /// The panel of the Interference tool, unless a step is edited.
    pub(crate) fn interference_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<workspace::Dialog<'a, Message>> {
        let panel = self
            .analysis
            .interference_panel(
                &cx.layout,
                Self::units(cx),
                self.cache.building(cx.data),
                |piece| Self::piece_name(cx, piece),
            )
            .filter(|_| self.interfering(cx))?;
        let framed = self.analysis.interference_framed() == Some(true);
        Some(workspace::Dialog::measured(
            panel.map(Message::Analysis),
            &(self.analysis.interference_layout(), framed),
            move |size| Message::DialogResized(size, Some(framed)),
        ))
    }

    /// What Measure or Interference draws over the view.
    pub(crate) fn inspect_overlay<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        let units = Self::units(cx);
        self.analysis
            .measure_overlay(cx.viewport, units)
            .or_else(|| {
                self.analysis
                    .interference_overlay(cx.viewport, units)
                    .filter(|_| self.interfering(cx))
            })
            .map(|overlay| overlay.map(Message::Analysis))
    }

    /// The name of what an Interference check compares, which in a Part are its bodies.
    pub(crate) fn piece_name(cx: &ViewCx<'_>, piece: &PieceId) -> String {
        match piece {
            PieceId::Body(body) => Self::part_title(cx, &PartId::Body(body.clone())),
            PieceId::Instance(_) => texts::untranslated("Part").into(),
        }
    }

    /// Syncs the free view frame and frames the scene beside a newly shown dialog once it has its size.
    pub(crate) fn sync_dialog_frame(&mut self, cx: &mut Cx<'_>) {
        let key = self.dialog_key(&cx.read());
        let frames = key.step.is_some()
            || key.section.is_some()
            || key.flat_pattern == Some(true)
            || key.material
            || key.export
            || key.interference == Some(true);
        let framing = if frames {
            Framing::Scene
        } else if key.measure {
            Framing::KeepCloseUp
        } else {
            Framing::None
        };
        let layout = self.shown_layout(&cx.read());
        self.dialog_frame
            .show(key, &layout, framing, &mut cx.shared.dialog_height);
        if key.interference == Some(false) {
            self.dialog_frame.shows_unframed();
        }
        let cx = &cx.read();
        self.sync_free_frame(cx);
        self.dialog_frame.request(
            cx.viewport,
            &layout,
            Self::draft(cx).map(|d| d.item.id),
            cx.shared.dialog_height,
            self.bar_shown(cx),
        );
    }

    /// Frames the scene beside the dialog after a typed draft number, if what it changes reaches under a panel or out of the view, or after a sketch pattern pick, if the sketch does.
    pub(crate) fn request_typed_fit(&mut self, cx: &ViewCx<'_>) {
        if Self::session(cx).active_sketch.is_some() || Self::draft(cx).is_none() {
            self.typed_fit_pending = false;
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.fit_if_covered.take_if(|r| r.changed);
                });
            let drawing = std::mem::take(&mut self.drawing_fit_pending);
            if std::mem::take(&mut self.pattern_fit_pending) || drawing {
                self.request_sketch_fit(cx, drawing);
            }
            return;
        }
        let holding = cx
            .viewport
            .state
            .plugin_state::<ModelingViewportState>()
            .is_some_and(|s| s.view.recognizer.holding());
        if std::mem::take(&mut self.typed_fit_pending) && !holding {
            let fit = FitIfCovered {
                draft: Self::draft(cx).map(|d| d.item.id),
                covers: workspace_kit::view_frame::covers(
                    cx.viewport,
                    &Self::dialog_layout(cx),
                    cx.shared.dialog_height,
                ),
                zoom_out: true,
                pan_first: true,
                changed: true,
                ..FitIfCovered::default()
            };
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.inbox.fit_if_covered = Some(fit);
                });
        }
    }

    /// Section, Measure, Interference and the view controls, which only open while no draft is open.
    pub(crate) fn update_analysis(&mut self, cx: &ViewCx<'_>, message: AnalysisMessage) {
        let mut seeds = None;
        if self.analysis.opens(&message) {
            if Self::draft(cx).is_some() {
                return;
            }
            self.selected_step = None;
            self.close_flat_pattern(cx);
            self.blur_tree();
            if matches!(message, AnalysisMessage::ToggleMeasure) {
                if Self::session(cx).active_sketch.is_some() {
                    return;
                }
                seeds = cx
                    .viewport
                    .state
                    .plugin_state::<ModelingViewportState>()
                    .map(|s| (s.view.selected.clone(), self.body_selected.take()));
                self.release_fields(cx);
            }
        }
        let measured = self.analysis.measuring();
        let selects = matches!(
            message,
            AnalysisMessage::Interference(InterferenceMessage::Select(_))
        );
        self.analysis.update(
            cx.viewport,
            &Self::user(cx).sections,
            Self::units(cx),
            message,
        );
        if measured && !self.analysis.measuring() {
            self.release_fields(cx);
        }
        if selects {
            self.analysis.bring_pair_into_view(
                cx.viewport,
                &Self::dialog_layout(cx),
                cx.shared.dialog_height,
            );
        }
        if let Some((selected, body)) = seeds.filter(|_| self.analysis.measuring()) {
            cx.viewport
                .state
                .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                    s.view.selected = selected;
                    s.view.picked_bodies = body.into_iter().collect();
                });
        }
    }

    /// What a section cuts along, for its dialog.
    pub(crate) fn section_plane_label(cx: &ViewCx<'_>, plane: &SectionPlane) -> String {
        match plane {
            SectionPlane::World(plane) => {
                Self::plane_candidate_label(cx, &PlaneCandidate::World(*plane))
            }
            SectionPlane::Datum(id) => Self::plane_candidate_label(cx, &PlaneCandidate::Datum(*id)),
            SectionPlane::Face(name) => Self::steps(cx)
                .into_iter()
                .find(|s| s.id == name.step)
                .map_or_else(
                    || words::tools_face().into(),
                    |step| words::tools_face_of_step(&step.name),
                ),
        }
    }

    /// The `View` button under the view cube.
    pub(crate) fn view_controls<'a>(cx: &ViewCx<'_>) -> iced::Element<'a, Message> {
        workspace_kit::analysis::Analysis::view_controls(&cx.layout).map(Message::Analysis)
    }

    /// The open menu of a section row, a view row or the `View` button.
    pub(crate) fn open_view_menu<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<iced::Element<'a, Message>> {
        self.analysis
            .section_menu(&Self::user(cx).sections, cx.viewport.bounds())
            .map(|menu| menu.map(Message::Analysis))
            .or_else(|| self.views_menu(cx))
            .or_else(|| self.view_menu(cx))
    }

    /// The open `View` menu.
    pub(crate) fn view_menu<'a>(&self, cx: &ViewCx<'a>) -> Option<iced::Element<'a, Message>> {
        self.analysis.view_menu(
            cx.viewport,
            &cx.layout,
            Self::session(cx).active_sketch.is_some(),
            Self::views_menu_items(cx),
            Message::Analysis,
        )
    }
}
