//! `Replace file…` of an Import step: reads the new file, finds the step's part in it and says how
//! many faces keep their names before Accept writes anything.

use crate::{Cx, Message, PartWorkspace, ViewCx};
use modeling_module::operation::import::{
    not_compared, FaceCounts, FileFormat, FilePart, Import, Replacement, Revision,
};
use modeling_module::operation::ModelingOperation;
use modeling_module::persistent_data::Step;
use modeling_module::step_error::ImportError;
use modeling_module::ModelingModule;
use project::{Attachment, ChangeBuilder, DataView};
use std::sync::Arc;
use uuid::Uuid;
use workspace::Read;
use workspace_kit::step_file::{self, Comparing, Reading, StepFile};

/// Height the list of parts scrolls past.
const PARTS_HEIGHT: f32 = 220.0;

#[derive(Debug, Clone)]
pub enum FileMessage {
    /// Opens the dialog of an Import step and asks for its new file.
    Replace(Uuid),
    /// Asks for a new file of the step whose dialog is open.
    Pick,
    /// Name and bytes of the file picked in the browser.
    #[cfg(target_arch = "wasm32")]
    Picked(Option<(String, Vec<u8>)>),
    /// Goes back to the file the step has.
    Drop,
    /// Opens or closes the list of the new file's parts.
    ToggleParts,
    SetPart(FilePart),
}

/// A new file for the Import step whose dialog is open.
pub struct NewFile {
    step: Uuid,
    name: String,
    state: State,
}

enum State {
    Reading(Reading),
    Failed(String),
    Read(Box<ReadFile>),
}

struct ReadFile {
    file: StepFile,
    /// The import compared with the part that takes its place, `None` while the user has to pick one.
    replacement: Option<Replacement>,
    comparison: Comparison,
    parts_open: bool,
}

enum Comparison {
    Running(Comparing),
    Done(Result<Revision, String>),
}

/// What Accept writes for a new file.
pub struct ReplacedFile {
    step: Uuid,
    replacement: Replacement,
    name: String,
    contents: Arc<Attachment>,
    revision: Revision,
}

impl ReplacedFile {
    /// Records the new file with its names as one change of the step.
    pub(crate) fn record(self, data: &DataView<'_, ModelingModule>, cb: &mut ChangeBuilder) {
        let Self {
            step,
            replacement,
            name,
            contents,
            revision,
        } = self;
        let attachment = cb.add_shared_attachment(contents);
        replacement.record(data, cb, step, &name, attachment, &revision);
    }
}

impl PartWorkspace {
    pub(crate) fn update_file(
        &mut self,
        cx: &mut Cx<'_>,
        message: FileMessage,
    ) -> iced::Task<Message> {
        match message {
            FileMessage::Replace(step) => {
                self.edit_step_from_tree(cx, step);
                return self.pick_new_file(cx);
            }
            FileMessage::Pick => return self.pick_new_file(cx),
            #[cfg(target_arch = "wasm32")]
            FileMessage::Picked(picked) => {
                if let Some((name, bytes)) = picked {
                    let reading = Reading::start(Arc::clone(&self.cache), bytes);
                    self.read_new_file(cx, name, reading);
                }
            }
            FileMessage::Drop => self.new_file = None,
            FileMessage::ToggleParts => {
                if let Some(read) = self.read_file_mut() {
                    read.parts_open = !read.parts_open;
                }
            }
            FileMessage::SetPart(part) => {
                let imported = Self::imported(&cx.read()).map(|(_, import)| import);
                if let (Some(import), Some(read)) = (imported, self.read_file_mut()) {
                    read.parts_open = false;
                    read.replacement = Some(read.replacing(import, Some(part)));
                    self.compare_new_file(cx);
                }
            }
        }
        iced::Task::none()
    }

    /// The step of the open Import dialog and its import as the project has it.
    fn imported(cx: &ViewCx<'_>) -> Option<(Step, Import)> {
        let id = Self::draft(cx)?.item.id;
        let step = Self::steps(cx).into_iter().find(|step| step.id == id)?;
        let ModelingOperation::Import(import) = &step.operation else {
            return None;
        };
        let import = import.clone();
        Some((step, import))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn pick_new_file(&mut self, cx: &Cx<'_>) -> iced::Task<Message> {
        if Self::imported(&cx.read()).is_some() {
            if let Some(file) = step_file::pick() {
                self.replace_with(cx, &file);
            }
        }
        iced::Task::none()
    }

    #[cfg(target_arch = "wasm32")]
    fn pick_new_file(&self, cx: &Cx<'_>) -> iced::Task<Message> {
        if Self::imported(&cx.read()).is_none() {
            return iced::Task::none();
        }
        iced::Task::perform(step_file::pick(), |picked| {
            Message::File(FileMessage::Picked(picked))
        })
    }

    /// Reads `file` as the new file of the step whose dialog is open.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn replace_with(&mut self, cx: &Cx<'_>, file: &std::path::Path) {
        let name = file
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        self.read_new_file(cx, name, Reading::start(file.to_path_buf()));
    }

    fn read_new_file(&mut self, cx: &Cx<'_>, name: String, reading: Reading) {
        if let Some((step, _)) = Self::imported(&cx.read()) {
            self.new_file = Some(NewFile {
                step: step.id,
                name,
                state: State::Reading(reading),
            });
        }
    }

    fn read_file_mut(&mut self) -> Option<&mut ReadFile> {
        match &mut self.new_file.as_mut()?.state {
            State::Read(read) => Some(read),
            _ => None,
        }
    }

    /// Whether a thread or worker still works on the new file.
    pub(crate) fn new_file_busy(&self) -> bool {
        self.new_file.as_ref().is_some_and(|new| match &new.state {
            State::Reading(_) => true,
            State::Read(read) => matches!(read.comparison, Comparison::Running(_)),
            State::Failed(_) => false,
        })
    }

    /// Takes what a thread or worker finished, and drops the new file once its dialog closed.
    pub(crate) fn poll_new_file(&mut self, cx: &Cx<'_>) {
        let Some(new) = &mut self.new_file else {
            return;
        };
        let imported = Self::imported(&cx.read()).filter(|(step, _)| step.id == new.step);
        let Some((_, import)) = imported else {
            self.new_file = None;
            return;
        };
        match &mut new.state {
            State::Failed(_) => {}
            State::Reading(reading) => {
                let Some(outcome) = reading.take_outcome() else {
                    return;
                };
                match outcome {
                    Err(e) => new.state = State::Failed(e),
                    Ok(file) => {
                        let part = import.part.as_ref();
                        let found = part.map(|part| file.outline.counterpart(part));
                        let replacement = match found {
                            Some(None) => None,
                            Some(part) => Some(part),
                            None => Some(None),
                        };
                        let mut read = ReadFile {
                            file,
                            replacement: None,
                            comparison: Comparison::Done(Ok(Revision::default())),
                            parts_open: false,
                        };
                        read.replacement = replacement.map(|part| read.replacing(import, part));
                        new.state = State::Read(Box::new(read));
                        self.compare_new_file(cx);
                    }
                }
            }
            State::Read(read) => {
                // Someone else may replace the file while the dialog is open.
                let replacement = read.replacement.as_ref();
                let outdated = replacement.filter(|replacement| replacement.import != import);
                if let Some(part) = outdated.map(|replacement| replacement.part.clone()) {
                    read.replacement = Some(read.replacing(import, part));
                    self.compare_new_file(cx);
                } else if let Comparison::Running(comparing) = &read.comparison {
                    if let Some(mut outcomes) = comparing.take_outcome() {
                        let outcome = outcomes.pop().expect("one import was compared");
                        let part = replacement.and_then(|replacement| replacement.part.as_ref());
                        // An Assembly takes such a part among others, but here it is all there is.
                        let damaged = part.is_some_and(|part| read.file.outline.is_damaged(part));
                        read.comparison = Comparison::Done(if damaged {
                            Err(ImportError::Numbers.to_string())
                        } else {
                            outcome
                        });
                    }
                }
            }
        }
    }

    fn compare_new_file(&mut self, cx: &Cx<'_>) {
        let cache = Arc::clone(&self.cache);
        let Some(read) = self.read_file_mut() else {
            return;
        };
        if let Some(replacement) = &read.replacement {
            read.comparison = Comparison::Running(Comparing::start(
                &cache,
                Arc::clone(cx.read().view),
                vec![replacement.clone()],
                Arc::clone(&read.file.contents),
            ));
        }
    }

    /// Whether Accept has to wait for the new file.
    pub(crate) fn new_file_blocks(&self) -> bool {
        self.new_file.as_ref().is_some_and(|new| match &new.state {
            State::Failed(_) => false,
            State::Reading(_) => true,
            State::Read(read) => {
                read.replacement.is_none() || !matches!(read.comparison, Comparison::Done(Ok(_)))
            }
        })
    }

    /// Takes what Accept writes for the new file, `None` when the step keeps its file.
    pub(crate) fn take_replaced_file(&mut self, cx: &ViewCx<'_>) -> Option<ReplacedFile> {
        let NewFile { step, name, state } = self.new_file.take()?;
        Self::imported(cx).filter(|(committed, _)| committed.id == step)?;
        let State::Read(read) = state else {
            return None;
        };
        let Comparison::Done(Ok(revision)) = read.comparison else {
            return None;
        };
        Some(ReplacedFile {
            step,
            replacement: read.replacement?,
            name,
            contents: read.file.contents,
            revision,
        })
    }

    /// The rows of an Import dialog.
    pub(crate) fn import_rows<'a>(
        &'a self,
        cx: &ViewCx<'a>,
        import: &Import,
    ) -> iced::widget::Column<'a, Message> {
        use iced::widget::{column, row, text};

        let line = |line: String| {
            text(line)
                .size(icara::theme::TEXT_SMALL)
                .wrapping(text::Wrapping::WordOrGlyph)
        };
        let send = |message| Some(Message::File(message));
        let sized = |name: &str, bytes: Option<usize>| {
            let size =
                bytes.map_or_else(|| "missing".into(), workspace_kit::ui::numbers::file_size);
            format!("File: {name} ({size})")
        };
        let mut rows = column![].spacing(6);
        let part = import.part.as_ref().map(|part| part.product.as_str());
        let unit = |format: FileFormat| match format {
            FileFormat::Step => None,
            FileFormat::Stl(unit) => Some(line(format!("Unit: {}", unit.name()))),
        };
        match self.new_file.as_ref().map(|new| (new, &new.state)) {
            Some((new, State::Reading(reading))) => {
                rows = rows.push(
                    row![
                        line(format!("Reading {}, {} %", new.name, reading.percent()))
                            .width(iced::Length::Fill),
                        icara::pill_button("Stop", send(FileMessage::Drop)),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            Some((new, State::Read(read))) => {
                let bytes = read.file.contents.len();
                rows = rows
                    .push(line(sized(&new.name, Some(bytes))))
                    .push(line(format!("was {}", import.file_name)))
                    .push(read.replacement.as_ref().and_then(|new| unit(new.format)))
                    .push(read.part_field(import));
                if read.replacement.is_some() {
                    rows = rows.extend(
                        read.told()
                            .into_iter()
                            .map(|told| line(told).color(icara::theme::INK).into()),
                    );
                }
            }
            Some((_, State::Failed(_))) | None => {
                let bytes = cx.view.attachment(import.attachment).map(|file| file.len());
                rows = rows.push(line(sized(&import.file_name, bytes)));
                rows = rows.push(unit(import.format));
                if let Some(part) = part.map(str::trim).filter(|name| !name.is_empty()) {
                    rows = rows.push(line(format!("Part: {part}")));
                }
            }
        }
        let reading = matches!(
            self.new_file.as_ref().map(|new| &new.state),
            Some(State::Reading(_))
        );
        let pick = (!reading && Self::draft(cx).is_some())
            .then(|| icara::pill_button("Replace file\u{2026}", send(FileMessage::Pick)));
        rows.push(pick)
    }

    /// What is wrong with the new file, for the status block of its dialog.
    pub(crate) fn new_file_lines(&self) -> Vec<icara::StatusLine<'static, Message>> {
        let Some(new) = &self.new_file else {
            return Vec::new();
        };
        let name = &new.name;
        match &new.state {
            State::Reading(_) => Vec::new(),
            State::Failed(e) => vec![icara::StatusLine::error(format!(
                "{name} can't be used. {e}"
            ))],
            State::Read(read) => match &read.comparison {
                _ if read.replacement.is_none() => vec![icara::StatusLine::warning(format!(
                    "{name} has no part of this name. Pick the one that takes its place."
                ))],
                Comparison::Done(Err(e)) => {
                    vec![icara::StatusLine::error(format!(
                        "{name} can't be used. {e}"
                    ))]
                }
                Comparison::Done(Ok(revision)) => {
                    let whole = read.replacement.as_ref().is_some_and(|r| r.part.is_none());
                    let mut lines = if whole {
                        read.file.outline.warnings()
                    } else {
                        Vec::new()
                    };
                    lines.extend(not_compared(&revision.not_compared));
                    let FaceCounts { before, kept, .. } = revision.faces;
                    if before > 0 && kept == 0 && revision.not_compared.is_empty() {
                        lines.push(
                            "Nothing lies where it lay. The file may use another origin.".into(),
                        );
                    }
                    lines.into_iter().map(icara::StatusLine::warning).collect()
                }
                Comparison::Running(_) => Vec::new(),
            },
        }
    }

    /// The part listed at `index` for the open dialog's new file.
    #[cfg(debug_driver)]
    pub(crate) fn nth_new_part(&self, cx: &ViewCx<'_>, index: usize) -> Option<FilePart> {
        let State::Read(read) = &self.new_file.as_ref()?.state else {
            return None;
        };
        let (_, import) = Self::imported(cx)?;
        let part = read.file.outline.parts().nth(index)?;
        Some(FilePart {
            product: part.name.clone(),
            nth: part.nth,
            scale: import.part?.scale,
        })
    }

    /// Debug summary of the new file of the open dialog.
    #[cfg(debug_driver)]
    pub(crate) fn new_file_dump(&self) -> Option<String> {
        let new = self.new_file.as_ref()?;
        let state = match &new.state {
            State::Reading(reading) => format!("reading {} %", reading.percent()),
            State::Failed(e) => format!("failed: {e}"),
            State::Read(read) => match (&read.replacement, &read.comparison) {
                (None, _) => "no part picked".into(),
                (_, Comparison::Running(_)) => "comparing".into(),
                (_, Comparison::Done(Err(e))) => format!("failed: {e}"),
                (_, Comparison::Done(Ok(_))) => read.told().join(", "),
            },
        };
        Some(format!("debug dump new file: {} {state}", new.name))
    }
}

impl ReadFile {
    /// `part` of this file in place of `import`.
    const fn replacing(&self, import: Import, part: Option<FilePart>) -> Replacement {
        Replacement {
            format: self.file.outline.format.in_place_of(import.format),
            import,
            part,
        }
    }

    /// The part that takes the place of an import of one part, picked from a list.
    fn part_field(&self, import: &Import) -> Option<iced::Element<'_, Message>> {
        use iced::widget::{column, container};
        use iced::Length::Fill;

        let old = import.part.as_ref()?;
        let shown = |name: &str| match name.trim() {
            "" => "Unnamed part".to_owned(),
            name => name.to_owned(),
        };
        let picked = self.replacement.as_ref().and_then(|r| r.part.as_ref());
        let field = icara::selection_field(
            "Part",
            picked.map(|part| shown(&part.product)),
            "Pick a part",
        )
        .active(self.parts_open)
        .on_activate(Message::File(FileMessage::ToggleParts));
        let list = self.parts_open.then(|| {
            let parts = self.file.outline.parts().map(|part| {
                let set = FileMessage::SetPart(FilePart {
                    product: part.name.clone(),
                    nth: part.nth,
                    scale: old.scale,
                });
                icara::link_button(shown(&part.name), Some(Message::File(set)))
                    .width(Fill)
                    .into()
            });
            container(container(icara::scrollable(column(parts))).max_height(PARTS_HEIGHT))
                .style(icara::theme::panel_style)
                .padding(2)
                .into()
        });
        Some(icara::drop_below(field, list))
    }

    /// What Accept will do to the faces, such as `214 of 220 faces kept`.
    fn told(&self) -> Vec<String> {
        match &self.comparison {
            Comparison::Running(_) => vec!["Comparing\u{2026}".into()],
            Comparison::Done(Ok(revision)) => told(revision.faces),
            Comparison::Done(Err(_)) => Vec::new(),
        }
    }
}

fn told(faces: FaceCounts) -> Vec<String> {
    let FaceCounts {
        before,
        kept,
        after,
    } = faces;
    let mut lines = Vec::new();
    if before > 0 {
        lines.push(format!("{kept} of {before} faces kept"));
    }
    let gone = (before > kept).then(|| format!("{} changed or gone", before - kept));
    let new = (after > kept).then(|| format!("{} new", after - kept));
    let changed: Vec<String> = gone.into_iter().chain(new).collect();
    if !changed.is_empty() {
        lines.push(changed.join(", "));
    }
    lines
}
