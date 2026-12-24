//! The Text dialog of a sketch with its live preview.

use crate::numbers::{Field, NumberMessage};
use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::inputs::ProjectInputs;
use modeling_module::number::{Input, Unit};
use modeling_module::operation::sketch::{Sketch, SketchChange, SketchEntity};
use modeling_module::operation::sketch_text::{
    BuiltInFont, FontError, OwnFont, Sharing, SketchFont, SketchText, TextAlign, TextChange,
    TextPlace, LARGEST_FILE,
};
use modeling_module::operation::text_path::TextPath;
use modeling_module::operation::{ModelingOperation, Operation};
use modeling_module::persistent_data::ModelingTransaction;
use modeling_module::session_data::{SessionChange, SketchTool, TextDraft};
use modeling_workspace::viewport::sketch_mode::SketchPick;
use modeling_workspace::viewport::state::ModelingViewportState;
use uuid::Uuid;
use workspace::Read;

const CONTENT_FIELD: &str = "sketch-text";
const HEIGHT_FIELD: &str = "sketch-text-height";

#[derive(Debug, Clone)]
pub enum TextMessage {
    Edit(Uuid),
    Content(String),
    Font(SketchFont),
    /// Asks for a font file.
    OpenFont,
    /// Name and bytes of the font file picked in the browser, no bytes when it is too large.
    #[cfg(target_arch = "wasm32")]
    FontPicked(Option<(String, Option<Vec<u8>>)>),
    Align(TextAlign),
    Stands(TextPlace),
    /// Puts the text on the other side of its curve, running back along it.
    Turn,
    /// Esc in the text field, which also lets go of the focus.
    LeaveField,
    Accept,
    Cancel,
}

/// "Text 2", numbered in the order the sketch stores them.
fn text_name(sketch: &Sketch, id: Uuid) -> String {
    crate::glyphs::element_name(sketch, SketchPick::Entity(id))
}

/// "Sans has no letter ☃ (U+2603). It is left out.", `None` when the font has them all. The code tells a character no font of the app draws.
fn missing_letters(text: &SketchText, inputs: &dyn ProjectInputs) -> Option<String> {
    let font = text.font.name();
    let missing: Vec<String> = text
        .missing(inputs)
        .iter()
        .map(|c| format!("{c} (U+{:04X})", u32::from(*c)))
        .collect();
    match missing.as_slice() {
        [] => None,
        [one] => Some(format!("{font} has no letter {one}. It is left out.")),
        [rest @ .., last] => Some(format!(
            "{font} has no letters {} and {last}. They are left out.",
            rest.join(", ")
        )),
    }
}

/// What turns `stored` into `wanted`, one change for each field.
fn field_changes(id: Uuid, stored: &SketchText, wanted: &SketchText) -> Vec<SketchChange> {
    [
        (stored.content != wanted.content).then(|| TextChange::Content(wanted.content.clone())),
        (stored.font != wanted.font).then(|| TextChange::Font(wanted.font.clone())),
        (stored.height.to_bits() != wanted.height.to_bits())
            .then_some(TextChange::Height(wanted.height)),
        (stored.align != wanted.align).then_some(TextChange::Align(wanted.align)),
        (stored.stands != wanted.stands).then_some(TextChange::Stands(wanted.stands)),
        (stored.turned != wanted.turned).then_some(TextChange::Turned(wanted.turned)),
    ]
    .into_iter()
    .flatten()
    .map(|change| SketchChange::SetText { entity: id, change })
    .collect()
}

/// The changes a click placed text `id` with, now with `text` on a line as long as its letters.
fn placed_changes(
    sketch: &Sketch,
    placed: &[SketchChange],
    id: Uuid,
    text: &SketchText,
    inputs: &dyn ProjectInputs,
) -> Vec<SketchChange> {
    let mut drawn = sketch.clone();
    for change in placed {
        drawn.apply_change(change.clone());
    }
    let line = match drawn.entity(text.on) {
        Some(SketchEntity::Line { start, end }) => drawn
            .point_position(start)
            .zip(drawn.point_position(end))
            .map(|(from, to)| (end, from, to)),
        _ => None,
    };
    let longer = line.and_then(|(end, from, to)| {
        let placed = text.placed(id, &TextPath::Line(from, to), inputs)?;
        let mut at = from;
        at.x += placed.corners[0]
            .distance(placed.corners[1])
            .max(text.height);
        Some((end, at))
    });
    placed
        .iter()
        .cloned()
        .map(|mut change| {
            match &mut change {
                SketchChange::AddEntity {
                    entity: SketchEntity::Text(new),
                    ..
                } => **new = text.clone(),
                SketchChange::AddPoint { id, point } => {
                    if let Some((_, at)) = longer.filter(|(end, _)| end == id) {
                        point.pos = at;
                    }
                }
                _ => {}
            }
            change
        })
        .collect()
}

impl PartWorkspace {
    /// The open text dialog.
    pub(crate) fn text_draft<'v>(cx: &ViewCx<'v>) -> Option<&'v TextDraft> {
        Self::session(cx).sketch_text.as_ref()
    }

    /// Opens the dialog of a text the tool placed and shows the open one's letters. Runs after every message.
    pub(crate) fn catch_up_texts(
        &mut self,
        cx: &mut Cx<'_>,
        drained: &[(Uuid, SketchChange)],
    ) -> iced::Task<Message> {
        let placed = drained.iter().find_map(|(_, change)| match change {
            SketchChange::AddEntity {
                id,
                entity: SketchEntity::Text(text),
            } => Some((*id, (**text).clone())),
            _ => None,
        });
        let task = match placed {
            Some((id, text)) => {
                let changes = drained.iter().map(|(_, change)| change.clone()).collect();
                self.open_text_dialog(cx, id, text, changes)
            }
            None => iced::Task::none(),
        };
        Self::sync_text_dialog(cx);
        task
    }

    /// Says which texts a delete of `picks` took along with the curves they stand on, from the sketch `before` and `after` it.
    pub(crate) fn notify_deleted_texts(
        &mut self,
        before: &Sketch,
        after: &Sketch,
        picks: &[SketchPick],
    ) {
        let taken: Vec<(Uuid, Uuid)> = before
            .entities
            .iter()
            .filter_map(|(id, _)| Some((*id, before.text(*id)?.on)))
            .filter(|(id, _)| {
                after.text(*id).is_none()
                    && !picks.contains(&SketchPick::Entity(*id))
                    && before.pattern_copy(*id).is_none()
            })
            .collect();
        let straight = taken
            .iter()
            .all(|(_, on)| matches!(before.entity(*on), Some(SketchEntity::Line { .. })));
        let names: Vec<String> = taken.iter().map(|(id, _)| text_name(before, *id)).collect();
        if let Some((last, rest)) = names.split_last() {
            let names = if rest.is_empty() {
                last.clone()
            } else {
                format!("{} and {last}", rest.join(", "))
            };
            let below = if straight { "line" } else { "curve" };
            self.notify(format!(
                "Deleted {names} with the {below} below. Undo brings both back."
            ));
        }
    }

    pub(crate) fn update_sketch_text(
        &mut self,
        cx: &mut Cx<'_>,
        message: TextMessage,
    ) -> iced::Task<Message> {
        match message {
            TextMessage::Edit(id) => return self.edit_text(cx, id),
            TextMessage::Content(content) => {
                Self::change_text(cx, |edit| edit.text.content = content);
            }
            TextMessage::Font(font) => {
                Self::change_text(cx, |edit| edit.text.font = font);
            }
            TextMessage::OpenFont => return self.pick_font(cx),
            #[cfg(target_arch = "wasm32")]
            TextMessage::FontPicked(picked) => {
                if let Some((name, bytes)) = picked {
                    self.open_font(cx, name, bytes.ok_or(FontError::TooLarge));
                }
            }
            TextMessage::Align(align) => Self::change_text(cx, |edit| edit.text.align = align),
            TextMessage::Stands(stands) => Self::change_text(cx, |edit| edit.text.stands = stands),
            TextMessage::Turn => Self::change_text(cx, |edit| edit.text.turned = !edit.text.turned),
            TextMessage::LeaveField => {
                if !Self::text_changed(&cx.read()) {
                    self.cancel_text(cx);
                }
            }
            TextMessage::Accept => {
                if self.text_blocker(&cx.read()).is_none() {
                    self.close_text_dialog(cx);
                }
            }
            TextMessage::Cancel => self.cancel_text(cx),
        }
        iced::Task::none()
    }

    /// Asks for the file of a font.
    fn pick_font(&mut self, cx: &mut Cx<'_>) -> iced::Task<Message> {
        if Self::text_draft(&cx.read()).is_none() {
            return iced::Task::none();
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Font", &["ttf", "otf", "ttc"])
                .pick_file()
            {
                self.open_font_file(cx, &path);
            }
            iced::Task::none()
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = self;
            iced::Task::perform(
                workspace_kit::ui::upload::pick_up_to(LARGEST_FILE, Some(".ttf,.otf,.ttc")),
                |picked| Message::SketchText(TextMessage::FontPicked(picked)),
            )
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_font_file(&mut self, cx: &mut Cx<'_>, path: &std::path::Path) {
        // The size is asked for first, so a huge file is refused at once.
        let read = std::fs::metadata(path).and_then(|file| {
            if file.len() > LARGEST_FILE {
                return Ok(Err(FontError::TooLarge));
            }
            std::fs::read(path).map(Ok)
        });
        match read {
            Ok(bytes) => {
                let name = path
                    .file_name()
                    .map_or_default(|n| n.to_string_lossy().into_owned());
                self.open_font(cx, name, bytes);
            }
            Err(e) => cx.request(workspace::Request::FileError(format!(
                "Opening the font failed. {}",
                storage::files::LoadError::from(e)
            ))),
        }
    }

    /// Gives the open text the font file `bytes`, which joins the project once the sketch is accepted.
    pub(crate) fn open_font(
        &mut self,
        cx: &mut Cx<'_>,
        name: String,
        bytes: Result<Vec<u8>, FontError>,
    ) {
        let read = bytes.and_then(|bytes| Ok((OwnFont::read(&bytes)?.sharing(), bytes)));
        let refusal = match read {
            Ok((Sharing::Allowed, bytes)) => {
                self.use_font(cx, name, bytes);
                return;
            }
            Ok((Sharing::ViewOnly, _)) => "Its maker allows it only for viewing and printing, and a project carries its fonts to everyone who opens it.".to_owned(),
            Ok((Sharing::Forbidden, _)) => "Its maker doesn't allow passing it on, and a project carries its fonts to everyone who opens it.".to_owned(),
            Err(e) => e.to_string(),
        };
        cx.request(workspace::Request::FileError(format!(
            "{name} can't be used. {refusal}"
        )));
    }

    fn use_font(&mut self, cx: &mut Cx<'_>, name: String, bytes: Vec<u8>) {
        let file = cx.hold_attachment(bytes);
        let font = SketchFont::File { file, name };
        if !self.opened_fonts.contains(&font) {
            self.opened_fonts.push(font.clone());
        }
        Self::change_text(cx, |edit| edit.text.font = font);
    }

    /// The bytes of the fonts of the sketch `operation` no change added to the project yet.
    pub(crate) fn new_font_files(cx: &Cx<'_>, operation: &ModelingOperation) -> Vec<Vec<u8>> {
        let ModelingOperation::Sketch(sketch) = operation else {
            return Vec::new();
        };
        sketch
            .font_files()
            .into_iter()
            .filter(|id| cx.project.is_unlogged(*id))
            .filter_map(|id| Some(cx.view.attachment(id)?.to_vec()))
            .collect()
    }

    /// The own fonts the dialog offers: those of the part's texts and those opened in this tab, each file once.
    fn own_fonts(&self, cx: &ViewCx<'_>, edit: &TextDraft) -> Vec<SketchFont> {
        let of_sketch = |sketch: &Sketch| -> Vec<SketchFont> {
            let texts = sketch.entities.iter();
            texts
                .filter_map(|(id, _)| Some(sketch.text(*id)?.font.clone()))
                .collect()
        };
        let mut fonts: Vec<SketchFont> = Vec::new();
        let offered = Self::steps(cx)
            .iter()
            .filter_map(|step| match &step.operation {
                ModelingOperation::Sketch(sketch) => Some(of_sketch(sketch)),
                _ => None,
            })
            .flatten()
            .chain(self.opened_fonts.iter().cloned())
            .chain([edit.opened.font.clone(), edit.text.font.clone()])
            .collect::<Vec<_>>();
        for font in offered {
            if font.file().is_some() && fonts.iter().all(|f| f.file() != font.file()) {
                fonts.push(font);
            }
        }
        fonts
    }

    pub(crate) fn edit_text(&mut self, cx: &mut Cx<'_>, id: Uuid) -> iced::Task<Message> {
        if Self::sketch_shape_open(&cx.read()) {
            return iced::Task::none();
        }
        let Some((_, sketch)) =
            Self::active_sketch(&cx.read()).filter(|(id, _)| Self::drafting(&cx.read(), *id))
        else {
            return iced::Task::none();
        };
        match sketch.text(id) {
            Some(text) if sketch.pattern_copy(id).is_none() => {
                self.open_text_dialog(cx, id, text.clone(), Vec::new())
            }
            _ => iced::Task::none(),
        }
    }

    /// Whether the dialog of a pattern, polygon, fillet, move or text is open over the sketch.
    pub(crate) fn sketch_shape_open(cx: &ViewCx<'_>) -> bool {
        Self::pattern_draft(cx).is_some()
            || Self::polygon_draft(cx).is_some()
            || Self::fillet_draft(cx).is_some()
            || Self::transform_draft(cx).is_some()
            || Self::text_draft(cx).is_some()
    }

    /// Opens the dialog with the cursor in its text field, `placed` being what a click just drew the text with.
    fn open_text_dialog(
        &mut self,
        cx: &mut Cx<'_>,
        id: Uuid,
        text: SketchText,
        placed: Vec<SketchChange>,
    ) -> iced::Task<Message> {
        self.selected_constraint = None;
        self.text_typing = None;
        self.locked_tool = None;
        if Self::session(&cx.read()).active_tool != SketchTool::Select {
            Self::commit_session(cx, SessionChange::SetTool(SketchTool::Select));
        }
        let steps = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        // What the click drew is the first preview, so Cancel takes it back and Accept leaves one undo step.
        let preview_from = (!placed.is_empty()).then(|| steps.saturating_sub(1));
        Self::commit_session(
            cx,
            SessionChange::SetSketchText(Some(TextDraft {
                id,
                opened: text.clone(),
                text,
                placed,
                height_text: None,
                history: preview_from.unwrap_or(steps),
                preview_from,
            })),
        );
        cx.request(workspace::Request::ShowDialogInputs);
        let field = iced::widget::Id::new(CONTENT_FIELD);
        icara::system_keyboard::focus(field.clone())
            .chain(iced::widget::operation::move_cursor_to_end(field))
    }

    /// Changes the open dialog, previewing its text in the sketch when that changed.
    fn change_text(cx: &mut Cx<'_>, change: impl FnOnce(&mut TextDraft)) {
        let Some(before) = Self::text_draft(&cx.read()).cloned() else {
            return;
        };
        let mut edit = before.clone();
        change(&mut edit);
        if edit != before {
            Self::write_text(cx, edit);
        }
    }

    /// Writes the dialog's text into the draft in place of its previous preview.
    fn write_text(cx: &mut Cx<'_>, mut edit: TextDraft) {
        if let Some(at) = edit
            .preview_from
            .filter(|at| Self::draft(&cx.read()).is_some_and(|d| d.history.len() == at + 1))
        {
            Self::commit_session(cx, SessionChange::RevertDraft(at));
        }
        let Some((step, sketch)) = Self::active_sketch(&cx.read()) else {
            return;
        };
        let changes = if edit.placed.is_empty() {
            sketch
                .text(edit.id)
                .map_or_default(|stored| field_changes(edit.id, stored, &edit.text))
        } else {
            placed_changes(&sketch, &edit.placed, edit.id, &edit.text, &**cx.view)
        };
        let formula = Self::height_formula(&cx.read(), step, &edit);
        let history = Self::draft(&cx.read()).map_or(0, |d| d.history.len());
        let written = !changes.is_empty() || formula.is_some();
        if changes.is_empty() {
            if formula.is_some() {
                Self::commit_session(cx, SessionChange::CheckpointDraft);
            }
        } else {
            Self::edit_sketch(cx, step, changes);
        }
        // The formula joins the text's undo step, so its preview reads it and a revert drops it.
        if let Some(formula) = formula {
            Self::commit_session(cx, SessionChange::EditDraft(formula));
        }
        edit.preview_from = written.then_some(history);
        Self::commit_session(cx, SessionChange::SetSketchText(Some(edit)));
    }

    /// The draft step's formula of the height typed into the dialog, `None` while the step holds it already.
    fn height_formula(
        cx: &ViewCx<'_>,
        step: Uuid,
        edit: &TextDraft,
    ) -> Option<ModelingTransaction> {
        let draft = Self::draft(cx).filter(|d| d.item.id == step)?;
        let input = Input::TextHeight(edit.id);
        let expression = Self::typed_expression(cx, edit.height_text.as_ref()?);
        let held = draft
            .item
            .expressions
            .iter()
            .find(|(i, _)| *i == input)
            .map(|(_, e)| e);
        (held != expression.as_ref()).then_some(ModelingTransaction::SetExpression {
            step_id: step,
            input,
            expression,
            settled: None,
        })
    }

    pub(crate) fn cancel_text(&mut self, cx: &mut Cx<'_>) {
        if let Some(history) = Self::text_draft(&cx.read()).map(|e| e.history) {
            Self::commit_session(cx, SessionChange::RevertDraft(history));
        }
        self.close_text_dialog(cx);
    }

    fn close_text_dialog(&mut self, cx: &mut Cx<'_>) {
        self.text_typing = None;
        if Self::text_draft(&cx.read()).is_some() {
            Self::commit_session(cx, SessionChange::SetSketchText(None));
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| s.inbox.highlighted.clear());
    }

    /// Whether the open dialog's text or typed height differ from what it opened with.
    pub(crate) fn text_changed(cx: &ViewCx<'_>) -> bool {
        Self::text_draft(cx)
            .is_some_and(|edit| edit.text != edit.opened || edit.height_text.is_some())
    }

    /// Why the text dialog cannot be accepted, `None` when it can.
    fn text_blocker(&self, cx: &ViewCx<'_>) -> Option<&'static str> {
        let edit = Self::text_draft(cx)?;
        if edit
            .height_text
            .as_ref()
            .is_some_and(|text| self.parse_field(cx, Field::TextHeight, text).is_none())
        {
            return Some("Fix the values first.");
        }
        edit.text
            .content
            .trim()
            .is_empty()
            .then_some("Type the text.")
    }

    /// Remembers what Height held before typing into it, unless typing into it already started.
    pub(crate) fn note_text_typing(&mut self, cx: &ViewCx<'_>) {
        if self.text_typing.is_none() {
            self.text_typing =
                Self::text_draft(cx).map(|edit| (edit.text.height, edit.height_text.clone()));
        }
    }

    /// A digit typed outside text fields while the dialog is open: replaces Height with `text` and opens its field for more.
    pub(crate) fn type_text_height(
        &mut self,
        cx: &mut Cx<'_>,
        text: &str,
    ) -> Option<iced::Task<Message>> {
        Self::text_draft(&cx.read())?;
        self.note_text_typing(&cx.read());
        self.update_number_text(cx, Field::TextHeight, text.to_string());
        cx.request(workspace::Request::ShowDialogInputs);
        let id = iced::widget::Id::new(HEIGHT_FIELD);
        Some(
            icara::system_keyboard::focus(id.clone())
                .chain(iced::widget::operation::move_cursor_to_end(id)),
        )
    }

    /// Esc while typing into Height: puts back what it held when typing started.
    pub(crate) fn cancel_text_typing(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some((height, text)) = self.text_typing.take() else {
            return false;
        };
        Self::change_text(cx, |edit| {
            edit.text.height = height;
            edit.height_text = text;
        });
        true
    }

    /// The text of the open dialog's Height field.
    pub(crate) fn text_height_text(cx: &ViewCx<'_>) -> Option<String> {
        let edit = Self::text_draft(cx)?;
        if let Some(text) = &edit.height_text {
            return Some(text.clone());
        }
        let input = Input::TextHeight(edit.id);
        let formula = Self::draft(cx).and_then(|d| {
            let (_, e) = d.item.expressions.iter().find(|(i, _)| *i == input)?;
            Some(e.text.clone())
        });
        Some(formula.unwrap_or_else(|| Self::value_text(cx, Unit::Millimeter, edit.text.height)))
    }

    /// Takes typed text of the dialog's Height field, previewing the height when it is one.
    pub(crate) fn text_height_input(&self, cx: &mut Cx<'_>, text: String) {
        let height = self.parse_field(&cx.read(), Field::TextHeight, &text);
        Self::change_text(cx, |edit| {
            edit.height_text = Some(text);
            if let Some(height) = height {
                edit.text.height = height;
            }
        });
    }

    /// Shows the open text's letters, closing the dialog once its sketch is left.
    fn sync_text_dialog(cx: &mut Cx<'_>) {
        let Some(id) = Self::text_draft(&cx.read()).map(|edit| edit.id) else {
            return;
        };
        let left = Self::session(&cx.read())
            .active_sketch
            .is_none_or(|id| !Self::drafting(&cx.read(), id));
        if left {
            Self::commit_session(cx, SessionChange::SetSketchText(None));
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.highlighted.clear();
                if !left {
                    s.inbox.highlighted.push(SketchPick::Entity(id));
                }
                s.tools.sketch_selection.clear();
                s.tools.sketch_boxed = false;
            });
    }

    /// Text messages of the debug driver, `None` for names they don't take.
    #[cfg(debug_driver)]
    pub(crate) fn debug_text_message(cx: &ViewCx<'_>, head: &str, arg: &str) -> Option<Message> {
        let open = Self::text_draft(cx).is_some();
        let message = |m| Some(Message::SketchText(m));
        match head {
            "edittext" => {
                let (_, sketch) = Self::active_sketch(cx)?;
                let mut texts = sketch
                    .entities
                    .iter()
                    .filter(|(id, _)| sketch.text(*id).is_some());
                message(TextMessage::Edit(texts.nth(arg.parse().ok()?)?.0))
            }
            "text" if open => message(TextMessage::Content(arg.into())),
            "textfont" if open => {
                let font = BuiltInFont::ALL
                    .into_iter()
                    .find(|font| font.name().eq_ignore_ascii_case(arg))?;
                message(TextMessage::Font(SketchFont::BuiltIn(font)))
            }
            "textturn" if open => message(TextMessage::Turn),
            "textalign" if open => message(TextMessage::Align(match arg {
                "left" => TextAlign::Left,
                "center" => TextAlign::Center,
                "right" => TextAlign::Right,
                _ => return None,
            })),
            "textstands" if open => message(TextMessage::Stands(match arg {
                "on" => TextPlace::OnLine,
                "middle" => TextPlace::Middle,
                "under" => TextPlace::Under,
                _ => return None,
            })),
            "value" if open && arg.starts_with("height=") => Some(Message::Number(
                NumberMessage::NumberText(Field::TextHeight, arg["height=".len()..].into()),
            )),
            _ => None,
        }
    }

    /// The texts of the active sketch and the open dialog, for the debug driver.
    #[cfg(debug_driver)]
    pub(crate) fn text_dump(&self, cx: &ViewCx<'_>) -> String {
        let Some((_, sketch)) = Self::active_sketch(cx) else {
            return String::new();
        };
        let texts: Vec<String> = sketch
            .entities
            .iter()
            .filter_map(|(id, _)| {
                let text = sketch.text(*id)?;
                Some(format!(
                    "{} {:?} {:?} height={} {:?} {:?} turned={}",
                    text_name(&sketch, *id),
                    text.content,
                    text.font,
                    text.height,
                    text.align,
                    text.stands,
                    text.turned
                ))
            })
            .collect();
        let dialog = Self::text_draft(cx).map(|e| {
            format!(
                "dialog {:?} height={:?} blocker={:?} missing={:?}",
                e.text.content,
                Self::text_height_text(cx),
                self.text_blocker(cx),
                missing_letters(&e.text, &**cx.view)
            )
        });
        format!("texts=[{}] {dialog:?}", texts.join("; "))
    }

    /// The fonts to pick from and the button that opens one from a file.
    fn font_choice<'a>(&self, cx: &ViewCx<'a>, edit: &TextDraft) -> iced::Element<'a, Message> {
        use icara::segment_button;
        use iced::widget::{column, Row};

        let font_button = |font: SketchFont| {
            segment_button(
                font.name().to_owned(),
                edit.text.font == font,
                Some(Message::SketchText(TextMessage::Font(font))),
            )
            .into()
        };
        let own_fonts = self.own_fonts(cx, edit);
        column![Row::with_children(
            BuiltInFont::ALL.map(|font| font_button(SketchFont::BuiltIn(font)))
        )]
        .push((!own_fonts.is_empty()).then(|| {
            Row::with_children(own_fonts.into_iter().map(font_button))
                .wrap()
                .vertical_spacing(4)
        }))
        .push(icara::pill_button(
            "Open a font file",
            Some(Message::SketchText(TextMessage::OpenFont)),
        ))
        .push(edit.text.font.file().map(|_| {
            iced::widget::text(
                "The font is saved in this project and goes to everyone you share it with.",
            )
            .size(icara::theme::TEXT_SMALL)
            .color(icara::theme::DISABLED_INK)
        }))
        .spacing(4)
        .into()
    }

    /// The text dialog in place of the Sketch dialog.
    pub(crate) fn text_dialog<'a>(&'a self, cx: &ViewCx<'a>) -> Option<icara::Dialog<'a, Message>> {
        use icara::{caption, segment_button};
        use iced::widget::{column, Row};

        let edit = Self::text_draft(cx)?;
        let (step, sketch) = Self::active_sketch(cx)?;
        let message = Message::SketchText;
        let blocker = self.text_blocker(cx);
        let content = icara::text_field(
            "Text",
            CONTENT_FIELD,
            &edit.text.content,
            move |text| message(TextMessage::Content(text)),
            message(TextMessage::Accept),
            message(TextMessage::LeaveField),
        );
        let missing = missing_letters(&edit.text, &**cx.view).map(icara::StatusLine::warning);
        let bent = !matches!(sketch.entity(edit.text.on), Some(SketchEntity::Line { .. }));
        let align = [
            ("Left", TextAlign::Left),
            ("Center", TextAlign::Center),
            ("Right", TextAlign::Right),
        ]
        .map(|(label, align)| {
            let on = Some(message(TextMessage::Align(align)));
            segment_button(label, edit.text.align == align, on).into()
        });
        let stands = [
            ("On it", TextPlace::OnLine),
            ("Middle", TextPlace::Middle),
            ("Under", TextPlace::Under),
        ]
        .map(|(label, stands)| {
            let on = Some(message(TextMessage::Stands(stands)));
            segment_button(label, edit.text.stands == stands, on).into()
        });
        let body = column![
            column![content]
                .push(missing.map(|line| icara::status_block(vec![line])))
                .spacing(4),
            caption("Font", self.font_choice(cx, edit)),
            self.number_field(
                cx,
                Field::TextHeight,
                "Height",
                Self::text_height_text(cx).unwrap_or_default(),
                Some(Message::Number(NumberMessage::Submit)),
                Some(iced::widget::Id::new(HEIGHT_FIELD)),
            ),
            caption(
                if bent {
                    "Align along the curve"
                } else {
                    "Align on the dashed line"
                },
                Row::with_children(align)
            ),
            caption("Stands", Row::with_children(stands)),
        ]
        .push(bent.then(|| {
            icara::checkbox(
                "On the other side of the curve",
                edit.text.turned,
                move |_| message(TextMessage::Turn),
            )
        }))
        .spacing(8);
        let prompt = blocker.unwrap_or("Set the values, then Accept.");
        let body = column![
            iced::widget::container(icara::prompt_line(prompt, self.prompt_blink.is_some()))
                .padding(iced::Padding::default().bottom(8)),
            Self::step(cx, step).map(|step| {
                let mut lines = self.status_lines(cx, &step, |_| false);
                lines.extend(self.note_lines(cx, &step));
                icara::status_block(lines)
            }),
            body
        ];
        let hints = self.number_hints(
            cx,
            [(Field::TextHeight, "Height", Self::text_height_text(cx))],
        );
        Some(
            icara::Dialog::new(text_name(&sketch, edit.id), body)
                .hint(hints)
                .actions(
                    ("Cancel", Some(message(TextMessage::Cancel))),
                    (
                        "Accept",
                        blocker.is_none().then_some(message(TextMessage::Accept)),
                    ),
                ),
        )
    }
}
