//! Importing the curves of a DXF drawing into a sketch, with a dialog over their preview.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use workspace::Read;

use crate::design_panel::StepMessage;
use crate::numbers::NumberMessage;
use crate::params::DraftMessage;
use crate::sketch::SketchMessage;
use crate::step_kind::StepKind;
use model_io::dxf::read::{Drawing, DrawingLayer, DrawingUnit, LeftOut, ReadError};
use model_io::dxf::sketched::{Sketched, MOST_SKETCHED};
use model_io::path2::curve_bounds;
use modeling_module::session_data::{SessionChange, SketchTool};
use modeling_workspace::viewport::outbox::ViewRequest;
use modeling_workspace::viewport::ruler::Measure;
use modeling_workspace::viewport::state::ModelingViewportState;
use std::collections::BTreeMap;
use uuid::Uuid;
use workspace_kit::history::KEEPS_CHANGES;

/// Most height of the list of layers.
const LIST_HEIGHT: f32 = 200.0;

#[derive(Debug, Clone)]
pub enum DrawingMessage {
    /// Asks for the file.
    Start,
    /// Name and bytes of the file picked in the browser.
    #[cfg(target_arch = "wasm32")]
    Picked(Option<(String, Vec<u8>)>),
    Unit(DrawingUnit),
    Centered(bool),
    /// Checks these layers or none of them.
    Check(Vec<usize>, bool),
    Accept,
    Cancel,
}

/// The import dialog's choices.
#[derive(Debug, Clone, PartialEq)]
struct Choices {
    unit: DrawingUnit,
    /// The middle of the curves comes to the origin of the sketch, not the origin of the file.
    centered: bool,
    /// One for each layer.
    checked: Vec<bool>,
}

/// A drawing on its way into a sketch.
#[derive(Debug)]
pub struct DrawingImport {
    name: String,
    drawing: Drawing,
    choices: Choices,
    /// The choices the dialog opened with.
    opened: Choices,
    /// The new sketch closes with the dialog's Cancel.
    new_sketch: bool,
    /// The sketch it goes into and that draft's undo steps before the preview, `None` while a new
    /// sketch has no plane yet.
    target: Option<(Uuid, usize)>,
    /// How many curves the sketch had before.
    had: usize,
    laid_out: LaidOut,
}

/// The checked layers as they come into the sketch, worked out once for each change of the choices.
#[derive(Debug, Default)]
struct LaidOut {
    sketched: Sketched,
    loose_ends: usize,
    /// The file has it so far out that the sketch can't solve it there, so it is centered.
    far: bool,
}

/// Why a drawing can't be imported.
#[derive(Debug, thiserror::Error)]
enum DrawingFileError {
    #[error(transparent)]
    Read(#[from] ReadError),
    #[error("It has no lines, arcs or circles.")]
    Empty,
}

impl DrawingImport {
    fn read(name: String, bytes: &[u8], new_sketch: bool) -> Result<Self, DrawingFileError> {
        let drawing = Drawing::read(bytes)?;
        let empty = |layer: &DrawingLayer| layer.curves.is_empty() && layer.climbing.is_empty();
        if drawing.layers.iter().all(empty) {
            return Err(DrawingFileError::Empty);
        }
        let unit = drawing.unit.unwrap_or(if drawing.imperial {
            DrawingUnit::INCH
        } else {
            DrawingUnit::MILLIMETER
        });
        let mut choices = Choices {
            unit,
            centered: false,
            checked: drawing.layers.iter().map(|layer| !layer.hidden).collect(),
        };
        let shown = drawing.layers.iter().filter(|layer| !layer.hidden);
        if let Some([low, high]) =
            curve_bounds(shown.flat_map(|layer| layer.level(unit.millimeters())))
        {
            // Many drawings lie at the coordinates of a map or of a large sheet.
            let size = f64::max(high[0] - low[0], high[1] - low[1]);
            choices.centered = (0..2).any(|axis| low[axis] > size || high[axis] < -size);
        }
        let mut import = Self {
            name,
            drawing,
            opened: choices.clone(),
            choices,
            new_sketch,
            target: None,
            had: 0,
            laid_out: LaidOut::default(),
        };
        import.laid_out = import.laid_out();
        Ok(import)
    }

    fn checked(&self) -> impl Iterator<Item = &DrawingLayer> + Clone {
        let layers = self.drawing.layers.iter().zip(&self.choices.checked);
        layers
            .filter(|(_, checked)| **checked)
            .map(|(layer, _)| layer)
    }

    fn laid_out(&self) -> LaidOut {
        let scale = self.choices.unit.millimeters();
        let curves = self.checked().flat_map(|layer| layer.level(scale));
        let mut sketched = Sketched::of(curves.clone(), scale, [0.0; 2]);
        let far = !sketched.in_reach();
        if far || self.choices.centered {
            sketched = Sketched::of(curves, scale, sketched.middle().map(|v| -v));
        }
        LaidOut {
            loose_ends: sketched.loose_ends(),
            sketched,
            far,
        }
    }

    /// Why it can't be accepted.
    fn blocker(&self) -> Option<String> {
        let sketched = &self.laid_out.sketched;
        let (count, had) = (sketched.curves.len(), self.had);
        if count == 0 {
            Some("There is nothing to import on the checked layers.".into())
        } else if !sketched.in_reach() {
            Some("The drawing is too large for a sketch. Check the unit of the file.".into())
        } else if had >= MOST_SKETCHED {
            Some(format!(
                "The sketch has {had} curves already and takes {MOST_SKETCHED} at most."
            ))
        } else if had + count > MOST_SKETCHED {
            let already = if had == 0 {
                String::new()
            } else {
                format!(", the sketch has {had} already")
            };
            Some(format!(
                "The checked layers have {count} curves{already}, and a sketch takes {MOST_SKETCHED} at most. Uncheck some layers."
            ))
        } else {
            None
        }
    }

    /// What is on the checked layers and stays out, "2 splines and 1 text".
    fn left_out(&self) -> Option<String> {
        let mut counts: BTreeMap<LeftOut, usize> = BTreeMap::new();
        let scale = self.choices.unit.millimeters();
        let huge = self.laid_out.sketched.huge;
        let huge = (huge > 0).then_some((LeftOut::Huge, huge));
        for (what, count) in (self.checked().flat_map(|layer| layer.stays_out(scale))).chain(huge) {
            *counts.entry(what).or_default() += count;
        }
        let total: usize = counts.values().sum();
        let names: Vec<String> = (counts.into_iter())
            .map(|(what, count)| format!("{count} {}", what.name(count)))
            .collect();
        let verb = if total == 1 { "is" } else { "are" };
        (total > 0).then(|| {
            format!(
                "{} {verb} left out.",
                workspace_kit::documents::and_list(&names)
            )
        })
    }
}

impl PartWorkspace {
    /// The drawing whose dialog is open over the sketch it goes into.
    pub(crate) fn open_drawing(&self) -> Option<&DrawingImport> {
        self.drawing
            .as_ref()
            .filter(|import| import.target.is_some())
    }

    pub(crate) fn update_drawing(
        &mut self,
        cx: &mut Cx<'_>,
        message: DrawingMessage,
    ) -> iced::Task<Message> {
        match message {
            DrawingMessage::Start => return self.pick_drawing(cx),
            #[cfg(target_arch = "wasm32")]
            DrawingMessage::Picked(picked) => {
                if let Some((name, bytes)) = picked {
                    self.import_drawing(cx, name, &bytes);
                }
            }
            DrawingMessage::Unit(unit) => self.choose_drawing(cx, |choices| choices.unit = unit),
            DrawingMessage::Centered(centered) => {
                self.choose_drawing(cx, |choices| choices.centered = centered);
            }
            DrawingMessage::Check(layers, checked) => self.choose_drawing(cx, |choices| {
                for layer in layers {
                    choices.checked[layer] = checked;
                }
            }),
            DrawingMessage::Accept => {
                let accepted = self
                    .drawing
                    .take_if(|import| import.target.is_some() && import.blocker().is_none());
                // The suggestion bar comes back over the sketch.
                self.drawing_fit_pending |= accepted.is_some();
            }
            DrawingMessage::Cancel => self.cancel_drawing(cx),
        }
        iced::Task::none()
    }

    /// Whether a drawing can come into the open sketch or a new one.
    pub(crate) fn takes_drawing(&self, cx: &ViewCx<'_>) -> bool {
        let sketching = Self::active_sketch(cx).is_some_and(|(id, _)| Self::drafting(cx, id));
        let dialog = Self::sketch_dialog_open(cx) || self.drawing.is_some();
        !dialog && (sketching || Self::draft(cx).is_none())
    }

    fn pick_drawing(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if !self.takes_drawing(&cx.read()) || !self.finish_dimension_edit(cx) {
            return iced::Task::none();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let dialog = rfd::FileDialog::new().add_filter("DXF drawing", &["dxf", "DXF"]);
            if let Some(path) = dialog.pick_file() {
                self.import_drawing_file(cx, &path);
            }
            iced::Task::none()
        }
        #[cfg(target_arch = "wasm32")]
        iced::Task::perform(workspace_kit::ui::upload::pick(Some(".dxf")), |picked| {
            Message::Drawing(DrawingMessage::Picked(picked))
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn import_drawing_file(&mut self, cx: &mut Cx<'_>, path: &std::path::Path) {
        match std::fs::read(path) {
            Ok(bytes) => {
                let name = path
                    .file_name()
                    .map_or_default(|name| name.to_string_lossy().into_owned());
                self.import_drawing(cx, name, &bytes);
            }
            Err(e) => cx.request(workspace::Request::FileError(format!(
                "Opening the drawing failed. {}",
                storage::files::LoadError::from(e)
            ))),
        }
    }

    /// Opens the dialog over the open sketch, or over a new one once its plane is picked.
    fn import_drawing(&mut self, cx: &mut Cx<'_>, name: String, bytes: &[u8]) {
        if !self.takes_drawing(&cx.read()) {
            return;
        }
        let new_sketch = Self::draft(&cx.read()).is_none();
        if !new_sketch && !self.clear_for_dialog(cx) {
            return;
        }
        match DrawingImport::read(name, bytes, new_sketch) {
            Ok(import) => {
                cx.request(workspace::Request::FileOpened);
                if new_sketch {
                    self.add_step(cx, StepKind::Sketch, None);
                }
                self.drawing = Some(import);
                self.catch_up_drawing(cx);
            }
            Err(e) => cx.request(workspace::Request::FileError(format!(
                "Importing the drawing failed. {e}"
            ))),
        }
    }

    /// Shows a waiting drawing once its sketch has a plane, and drops it with its sketch.
    pub(crate) fn catch_up_drawing(&mut self, cx: &mut Cx<'_>) {
        let Some(import) = &mut self.drawing else {
            return;
        };
        let active = Self::active_sketch(&cx.read());
        let active = active.map(|(id, sketch)| (id, sketch.entities.len()));
        match (import.target, active) {
            (Some((step, _)), Some((active, _))) if step == active => {}
            (None, Some((active, had))) => {
                let undo_steps = Self::draft(&cx.read()).map_or(0, |draft| draft.history.len());
                import.target = Some((active, undo_steps));
                import.had = had;
                Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
                cx.viewport
                    .state
                    .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                        s.tools.sketch_selection.clear();
                    });
                self.preview_drawing(cx);
            }
            (None, None) if self.plane_pick.is_some() => {}
            _ => self.drawing = None,
        }
    }

    fn choose_drawing(&mut self, cx: &mut Cx<'_>, change: impl FnOnce(&mut Choices)) {
        let Some(import) = &mut self.drawing else {
            return;
        };
        let before = import.choices.clone();
        change(&mut import.choices);
        if import.choices != before {
            import.laid_out = import.laid_out();
            self.preview_drawing(cx);
        }
    }

    /// Writes the drawing into the draft in place of what the dialog wrote before.
    fn preview_drawing(&mut self, cx: &mut Cx<'_>) {
        let Some((import, (step, undo_steps))) =
            (self.drawing.as_ref()).and_then(|import| Some((import, import.target?)))
        else {
            return;
        };
        Self::commit_session(cx, SessionChange::RevertDraft(undo_steps));
        if import.blocker().is_none() {
            let changes = import.laid_out.sketched.changes(Uuid::new_v4);
            Self::edit_sketch(cx, step, changes);
        }
        self.drawing_fit_pending = true;
    }

    fn cancel_drawing(&mut self, cx: &mut Cx<'_>) {
        let Some(import) = self.drawing.take() else {
            return;
        };
        if let Some((_, undo_steps)) = import.target {
            Self::commit_session(cx, SessionChange::RevertDraft(undo_steps));
        }
        if import.new_sketch {
            self.cancel_draft(cx);
        } else {
            self.drawing_fit_pending = true;
        }
    }

    /// Esc: closes the dialog while its choices are the ones it opened with.
    pub(crate) fn escape_drawing(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(import) = self.open_drawing() else {
            return false;
        };
        if import.choices == import.opened {
            self.cancel_drawing(cx);
        } else {
            self.notify(KEEPS_CHANGES.into());
        }
        true
    }

    /// Handles the keys the open dialog takes and holds back other edits of its preview, `None`
    /// for the rest.
    pub(crate) fn gate_drawing(
        &mut self,
        cx: &mut Cx<'_>,
        message: &Message,
    ) -> Option<iced::Task<Message>> {
        self.open_drawing()?;
        match message {
            Message::Confirm | Message::Step(StepMessage::AcceptStep) => {
                Some(self.update_drawing(cx, DrawingMessage::Accept))
            }
            Message::Step(StepMessage::CancelStep) => {
                Some(self.update_drawing(cx, DrawingMessage::Cancel))
            }
            Message::Sketch(
                SketchMessage::HoverGlyph(_)
                | SketchMessage::ShowConstraints(_)
                | SketchMessage::ToggleShowConstraints
                | SketchMessage::SketchSlice(_)
                | SketchMessage::Snap(_),
            ) => None,
            Message::Sketch(_)
            | Message::Constraint(_)
            | Message::DimensionKey
            | Message::SketchPattern(_)
            | Message::SketchPolygon(_)
            | Message::SketchFillet(_)
            | Message::Number(NumberMessage::TypeKey(_))
            | Message::Draft(DraftMessage::AddStep(_)) => Some(iced::Task::none()),
            _ => None,
        }
    }

    /// Keeps gestures in the view off the sketch while a dialog would take their changes away again.
    pub(crate) fn guard_sketch(&self, cx: &Cx<'_>) {
        let held = self.sketch_held(&cx.read());
        let importing = self.open_drawing().is_some();
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.sketch_held = held;
                if !importing {
                    return;
                }
                s.outbox.withdraw(|request| {
                    matches!(
                        request,
                        ViewRequest::SketchChange(..)
                            | ViewRequest::DimensionFormula(..)
                            | ViewRequest::ToolDone
                            | ViewRequest::Constraints(_)
                            | ViewRequest::Projection(_)
                            | ViewRequest::OpenShape(_)
                            | ViewRequest::DimensionPlaced(..)
                            | ViewRequest::DimensionClicked(_)
                    )
                });
            });
    }

    /// What the dialog says about the drawing.
    fn drawing_lines<'a>(
        &self,
        cx: &ViewCx<'_>,
        import: &DrawingImport,
    ) -> Option<Vec<icara::StatusLine<'a, Message>>> {
        use icara::StatusLine;

        let step = Self::step(cx, import.target?.0)?;
        let mut lines = self.status_lines(cx, &step, |_| false);
        let notice = self.sketch_notice.as_ref();
        lines.extend(notice.map(|notice| StatusLine::info(notice.text.clone())));
        if import.drawing.unit_unknown {
            lines.push(StatusLine::info(
                "The file names a unit CADara doesn't know. Check the size.",
            ));
        } else if import.drawing.unit.is_none() {
            lines.push(StatusLine::info(
                "The file doesn't say its unit. Check the size.",
            ));
        }
        if import.laid_out.far {
            lines.push(StatusLine::info(
                "The file has the drawing too far from the origin for a sketch, so it is centered.",
            ));
        }
        let loose = import.laid_out.loose_ends;
        if loose > 0 {
            let ends = if loose == 1 { "end stays" } else { "ends stay" };
            lines.push(StatusLine::warning(format!(
                "{loose} {ends} loose. An outline with a gap can't be extruded."
            )));
        }
        lines.extend(import.left_out().map(StatusLine::info));
        lines.extend(import.blocker().map(StatusLine::error));
        Some(lines)
    }

    pub(crate) fn drawing_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        use icara::caption;
        use iced::widget::{column, container, row, scrollable, text};

        let import = self.open_drawing()?;
        let choices = &import.choices;
        let lines = self.drawing_lines(cx, import)?;
        let accept = import.blocker().is_none().then_some(DrawingMessage::Accept);
        let size = import.laid_out.sketched.bounds.map_or_else(
            || "Nothing".into(),
            |[low, high]| {
                let [width, height] = [0, 1]
                    .map(|axis| Self::measure_label(cx, Measure::Length, high[axis] - low[axis]));
                format!("{width} \u{d7} {height}")
            },
        );
        let unit = |unit: DrawingUnit| {
            icara::segment_button(
                unit.label(),
                choices.unit == unit,
                Some(Message::Drawing(DrawingMessage::Unit(unit))),
            )
        };
        // One a sketch is seldom drawn in is offered only for the file that names it.
        let named = import.drawing.unit;
        let named = named.filter(|unit| !DrawingUnit::COMMON.contains(unit));
        let far = import.laid_out.far;
        let place = |label, centered| {
            icara::segment_button(
                label,
                (choices.centered || far) == centered,
                (centered || !far).then_some(Message::Drawing(DrawingMessage::Centered(centered))),
            )
        };
        let layers = import
            .drawing
            .layers
            .iter()
            .zip(&choices.checked)
            .enumerate();
        let rows = column(layers.map(|(at, (layer, checked))| {
            let name = icara::checkbox(layer.name.clone(), *checked, move |check| {
                Message::Drawing(DrawingMessage::Check(vec![at], check))
            });
            let hidden = layer.hidden.then(|| {
                text("hidden")
                    .size(icara::theme::TEXT_SMALL)
                    .color(icara::theme::DIMMED_INK)
            });
            row![container(name).width(iced::Length::Fill)]
                .push(hidden)
                .padding([4, 6])
                .align_y(iced::Alignment::Center)
                .into()
        }));
        // A sheet scrolls as a whole.
        let layers: iced::Element<'a, Message> = match cx.layout.dialog {
            workspace::DialogPlace::Float { .. } => container(scrollable(rows).spacing(4))
                .max_height(LIST_HEIGHT)
                .into(),
            _ => rows.into(),
        };
        let checked = choices.checked.iter().filter(|checked| **checked).count();
        let all = |label, check, on: bool| {
            let layers = (0..choices.checked.len()).collect();
            let message = Message::Drawing(DrawingMessage::Check(layers, check));
            icara::link_button(label, on.then_some(message))
        };
        let head = row![
            text(format!("Layers, {checked} of {}", choices.checked.len()))
                .size(icara::theme::TEXT_SMALL),
            iced::widget::space().width(iced::Length::Fill),
            all("All", true, checked < choices.checked.len()),
            all("None", false, checked > 0),
        ]
        .align_y(iced::Alignment::Center);
        let value = |value: String| text(value).size(icara::theme::TEXT_BODY);
        let body = column![
            icara::status_block(lines),
            caption("File", value(import.name.clone())),
            caption("Size", value(size)),
            caption(
                "Unit of the file",
                row(DrawingUnit::COMMON
                    .into_iter()
                    .chain(named)
                    .map(|u| unit(u).into()))
            ),
            caption(
                "Position",
                row![place("As in the file", false), place("Centered", true)]
            ),
            column![head, layers].spacing(2),
        ]
        .spacing(8);
        Some(icara::Dialog::new("Import DXF", body).actions(
            ("Cancel", Some(Message::Drawing(DrawingMessage::Cancel))),
            ("Accept", accept.map(Message::Drawing)),
        ))
    }

    /// The tool that starts an import, greyed while another dialog of the sketch is open.
    pub(crate) fn drawing_tool(&self, cx: &ViewCx<'_>) -> icara::Tool<Message> {
        icara::Tool::new(
            icara::Icon::Import,
            "Import DXF",
            self.open_drawing().is_some(),
            self.takes_drawing(cx)
                .then_some(Message::Drawing(DrawingMessage::Start)),
        )
        .search_names(&["insert DXF", "drawing", "AutoCAD"])
        .tip(Some("Lines, arcs and circles from a DXF file"))
    }

    #[cfg(debug_driver)]
    pub(crate) fn drawing_dump(&self) -> String {
        let Some(import) = &self.drawing else {
            return "none".into();
        };
        let sketched = &import.laid_out.sketched;
        format!(
            "{} unit={} centered={} checked={:?} points={} curves={} loose={} left_out={:?} blocker={:?}",
            import.name,
            import.choices.unit.label(),
            import.choices.centered || import.laid_out.far,
            import.choices.checked,
            sketched.points.len(),
            sketched.curves.len(),
            import.laid_out.loose_ends,
            import.left_out(),
            import.blocker(),
        )
    }

    #[cfg(debug_driver)]
    pub(crate) fn debug_drawing_message(&self, name: &str, arg: &str) -> Option<Message> {
        let import = self.drawing.as_ref()?;
        Some(Message::Drawing(match (name, arg) {
            ("drawingunit", unit) => {
                let mut all = DrawingUnit::COMMON.into_iter().chain(import.drawing.unit);
                DrawingMessage::Unit(all.find(|u| u.label() == unit)?)
            }
            ("drawingplace", place) => DrawingMessage::Centered(place == "centered"),
            ("drawinglayer", layer) => {
                let at = import.drawing.layers.iter().position(|l| l.name == layer)?;
                DrawingMessage::Check(vec![at], !import.choices.checked[at])
            }
            _ => return None,
        }))
    }
}
