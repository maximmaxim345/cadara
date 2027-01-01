//! The dialog that asks whether a STEP file with several parts becomes an Assembly or one Part,
//! asks for the unit of an STL file or shows what a new file does to an imported Assembly (`replace_file.rs`). It shows on the page
//! of the project the file is read for, or on the document it goes to. Elsewhere a notice opens it.

use crate::home::{ActiveTab, HomeView};
use crate::layout::{SheetMessage, SizeClass};
use crate::replace_file::FileReplace;
use crate::step_import::{Place, StepTarget};
use crate::{App, Message};
use model_io::step_import::replace::GoneItem;
use model_io::step_import::{self, Counts};
use modeling_module::expression::LengthUnit;
use modeling_module::operation::import::FileFormat;
use project::FolderPath;
use uuid::Uuid;
use workspace_kit::step_file::StepFile;
use workspace_kit::ui::numbers::{format_decimals, format_significant};

/// More different parts than this suggest one Part, since each becomes a document.
const MANY_PARTS: usize = 200;

/// Width of the floating dialog.
const WIDTH: f32 = 420.0;

/// A file read and waiting for the user.
pub struct StepImport {
    pub id: Uuid,
    pub target: StepTarget,
    pub file: StepFile,
    pub asks: Asks,
}

/// What the dialog of a file asks.
pub enum Asks {
    /// How to import its parts.
    How { counts: Counts, as_assembly: bool },
    /// The unit of a file without one, which its outline holds.
    Unit,
    /// Whether it takes the place of the file of an Assembly.
    Replace(Box<FileReplace>),
}

impl StepImport {
    pub fn new(target: StepTarget, file: StepFile) -> Self {
        let counts = step_import::counts(&file.outline);
        let mut import = Self {
            id: Uuid::new_v4(),
            target,
            file,
            asks: Asks::Unit,
        };
        import.asks = Asks::How {
            counts,
            as_assembly: counts.parts <= MANY_PARTS || !import.fits_one_part(),
        };
        import
    }

    /// Whether anything has a shape where the file places it, which one Part shows it at.
    const fn fits_one_part(&self) -> bool {
        self.file.outline.bodies > 0
    }

    /// Asks for the unit of `file`, which names none.
    pub fn without_unit(target: StepTarget, file: StepFile) -> Self {
        Self {
            asks: Asks::Unit,
            ..Self::new(target, file)
        }
    }

    /// Whether Accept has what it needs.
    fn ready(&self) -> bool {
        match &self.asks {
            Asks::How { .. } | Asks::Unit => true,
            Asks::Replace(replace) => replace.ready(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum StepImportMessage {
    /// Shows the dialog of a waiting file where it is imported.
    Open(Uuid),
    /// Drops a read file without importing it.
    Cancel(Uuid),
    AsAssembly(bool),
    Unit(LengthUnit),
    /// Checks what a new file no longer holds for removal, or keeps it.
    Remove(GoneItem, bool),
    /// Has a step with a file of its own take the new one, or keep its own.
    Take((project::DataId, Uuid), bool),
    /// Imports or replaces the file of the dialog on screen.
    Accept,
}

impl App {
    pub(crate) fn update_step_import(&mut self, message: StepImportMessage) {
        match message {
            StepImportMessage::Open(id) => self.open_step_import(id),
            StepImportMessage::Cancel(id) => self.step_imports.retain(|import| import.id != id),
            StepImportMessage::AsAssembly(as_assembly) => {
                let one_part = self
                    .shown_step_import()
                    .is_some_and(StepImport::fits_one_part);
                if let Some(Asks::How { as_assembly: a, .. }) = self.shown_asks_mut() {
                    *a = as_assembly || !one_part;
                }
            }
            StepImportMessage::Unit(unit) => {
                let shown = self.shown_step_import().map(|import| import.id);
                let mut imports = self.step_imports.iter_mut();
                if let Some(import) = imports.find(|import| Some(import.id) == shown) {
                    import.file.outline = import.file.outline.clone().in_unit(unit);
                }
            }
            StepImportMessage::Remove(item, remove) => {
                if let Some(Asks::Replace(replace)) = self.shown_asks_mut() {
                    replace.choose(item, remove);
                }
            }
            StepImportMessage::Take(step, take) => {
                if let Some(Asks::Replace(replace)) = self.shown_asks_mut() {
                    replace.take(step, take);
                }
            }
            StepImportMessage::Accept => {
                self.poll_file_replaces();
                let shown = self.shown_step_import().filter(|import| import.ready());
                let Some(id) = shown.map(|import| import.id) else {
                    return;
                };
                let index = self.step_imports.iter().position(|import| import.id == id);
                let import = self
                    .step_imports
                    .remove(index.expect("the shown one is listed"));
                let StepImport { target, file, .. } = import;
                match import.asks {
                    Asks::How { as_assembly, .. } => self.import_step(target, file, as_assembly),
                    Asks::Unit => self.import_step(target, file, false),
                    Asks::Replace(replace) => self.replace_file(&target, file, &replace),
                }
            }
        }
    }

    fn shown_asks_mut(&mut self) -> Option<&mut Asks> {
        let shown = self.shown_step_import()?.id;
        let mut imports = self.step_imports.iter_mut();
        Some(&mut imports.find(|import| import.id == shown)?.asks)
    }

    /// Asks about a file just read, unless another dialog is on screen.
    pub(crate) fn ask_step_import(&mut self, import: StepImport) {
        let id = import.id;
        let over_dialog = self.copy_dialog.is_some()
            || match import.target.place {
                Place::Folder(_) => self.delete_answer().is_some(),
                Place::Document(_) | Place::Replace(_) => self
                    .shown_workspace()
                    .is_some_and(|(workspace, show)| workspace.panels(show).dialog.is_some()),
            };
        self.step_imports.push(import);
        if self.shown_step_import().is_none() && !over_dialog {
            self.ask_about(id);
        }
    }

    fn open_step_import(&mut self, id: Uuid) {
        let Some(import) = self.step_imports.iter().find(|import| import.id == id) else {
            return;
        };
        let path = import.target.project.clone();
        match import.target.place.clone() {
            Place::Folder(folder) => {
                let folder = match folder {
                    FolderPath::Root => None,
                    FolderPath::Path(folder) => Some(folder),
                };
                self.show_projects_page();
                if self.home_view.project_path() != Some(path.as_path()) {
                    self.navigate(HomeView::Project { path, folder });
                }
                self.home.menu = None;
            }
            Place::Document(data) | Place::Replace(data) => self.go_to_data(&path, data),
        }
        self.ask_about(id);
    }

    /// Shows `data` of the project at `path` as it is now, out of History and of a part edited in
    /// place.
    fn go_to_data(&mut self, path: &std::path::Path, data: project::DataId) {
        self.leave_history_of(path, data);
        if self.shows_data(path, data) {
            return;
        }
        let owner = self
            .project_view_of(path)
            .and_then(|view| view.owner_of(data));
        if let Some(document) = owner {
            self.open_data(path, document, data);
        }
        self.leave_history_of(path, data);
        if self.tab().is_some_and(|tab| tab.home().1 == data) {
            self.back_to_host();
        }
    }

    fn leave_history_of(&mut self, path: &std::path::Path, data: project::DataId) {
        if let Some(index) = self.active_doc.filter(|index| {
            let tab = &self.tabs[*index];
            tab.path == path && (tab.data == data || tab.home().1 == data)
        }) {
            self.close_history(index);
        }
    }

    fn ask_about(&mut self, id: Uuid) {
        self.step_asked = Some(id);
        self.modal_sheet.reset();
        self.modal_sheet
            .update(self.modal_page(), SheetMessage::Set(true));
        if self.shown_step_import().is_some() && self.page().small() {
            self.show_panels(false);
        }
    }

    /// The file whose dialog is on screen.
    pub(crate) fn shown_step_import(&self) -> Option<&StepImport> {
        let mut imports = self.step_imports.iter();
        let import = imports.find(|import| Some(import.id) == self.step_asked)?;
        let path = import.target.project.as_path();
        let shown = match import.target.place {
            Place::Folder(_) => {
                self.active_tab == ActiveTab::Projects
                    && self.home_view.project_path() == Some(path)
            }
            Place::Document(data) | Place::Replace(data) => self.shows_data(path, data),
        };
        shown.then_some(import)
    }

    /// Drops the file whose dialog is on screen, `false` when there is none.
    pub(crate) fn cancel_shown_step_import(&mut self) -> bool {
        let shown = self.shown_step_import().map(|import| import.id);
        if let Some(id) = shown {
            self.update_step_import(StepImportMessage::Cancel(id));
        }
        shown.is_some()
    }

    /// The file whose dialog is on screen, else the oldest one waiting.
    #[cfg(debug_driver)]
    pub(crate) fn waiting_step_import(&self) -> Option<Uuid> {
        self.shown_step_import()
            .or_else(|| self.step_imports.first())
            .map(|import| import.id)
    }

    /// The dialog asking how to import the parts of `import`.
    fn how_dialog(
        &self,
        import: &StepImport,
        counts: Counts,
        as_assembly: bool,
    ) -> icara::Dialog<'_, Message> {
        use iced::widget::{column, row, text};

        let choice = |label, becomes| {
            let offered = becomes || import.fits_one_part();
            icara::segment_button(
                label,
                as_assembly == becomes,
                offered.then_some(Message::StepImport(StepImportMessage::AsAssembly(becomes))),
            )
        };
        let line = |line: String| {
            text(line)
                .size(icara::theme::TEXT_BODY)
                .wrapping(text::Wrapping::WordOrGlyph)
        };
        let outline = &import.file.outline;
        let [x, y, z] = outline.size.map(extent);
        let mut body = column![
            icara::caption(
                "Import as",
                row![choice("Assembly", true), choice("One Part", false)].spacing(4),
            ),
            line(contained(counts)),
            line(format!("Size {x} x {y} x {z} mm")),
        ]
        .spacing(8);
        body = body.extend(left_out(outline).into_iter().map(|out| line(out).into()));
        body = body.push(line(self.made(import, counts, as_assembly)));
        let slow = (as_assembly && counts.parts > MANY_PARTS).then(|| {
            icara::status_block(vec![icara::StatusLine::warning(format!(
                "{} different parts. As an Assembly this will be slow.",
                counts.parts
            ))])
        });
        icara::Dialog::new(format!("Import {}", import.target.file_name()), body)
            .hint(slow)
            .actions(
                (
                    "Cancel",
                    Some(Message::StepImport(StepImportMessage::Cancel(import.id))),
                ),
                (
                    "Import",
                    Some(Message::StepImport(StepImportMessage::Accept)),
                ),
            )
    }

    /// The dialog asking for the unit of `import`.
    fn unit_dialog(&self, import: &StepImport) -> icara::Dialog<'_, Message> {
        use iced::widget::{column, row, text};

        let outline = &import.file.outline;
        let units = LengthUnit::ALL.map(|unit| {
            icara::segment_button(
                unit.suffix(),
                outline.format == FileFormat::Stl(unit),
                Some(Message::StepImport(StepImportMessage::Unit(unit))),
            )
            .into()
        });
        let line = |line: String| {
            text(line)
                .size(icara::theme::TEXT_BODY)
                .wrapping(text::Wrapping::WordOrGlyph)
        };
        let [x, y, z] = outline.size.map(extent);
        let faces = counted(outline.faces, "face", "faces");
        let body = column![
            icara::caption("Unit", row(units).spacing(4)),
            line(format!("Size {x} x {y} x {z} mm")),
            line(format!("{faces}. Round areas stay many small flat ones.")),
        ]
        .spacing(8)
        .extend(left_out(outline).into_iter().map(|out| line(out).into()))
        .push(line(self.made(import, step_import::counts(outline), false)));
        icara::Dialog::new(format!("Import {}", import.target.file_name()), body).actions(
            (
                "Cancel",
                Some(Message::StepImport(StepImportMessage::Cancel(import.id))),
            ),
            (
                "Import",
                Some(Message::StepImport(StepImportMessage::Accept)),
            ),
        )
    }

    pub(crate) fn step_dialog(&self) -> Option<iced::Element<'_, Message>> {
        use iced::widget::container;
        use iced::Length::Fill;

        let import = self.shown_step_import()?;
        let dialog = match &import.asks {
            Asks::How {
                counts,
                as_assembly,
            } => self.how_dialog(import, *counts, *as_assembly),
            Asks::Unit => self.unit_dialog(import),
            Asks::Replace(replace) => self.replace_dialog(import, replace),
        };
        let page = self.modal_page();
        if page.class != SizeClass::Phone {
            return Some(
                container(icara::shield(dialog.floating(WIDTH)))
                    .center(Fill)
                    .into(),
            );
        }
        let sheet = &self.modal_sheet;
        let key = import.id.as_u64_pair().0;
        let sheet = dialog.bottom_sheet(
            key,
            icara::SheetHeight {
                inputs: sheet.inputs(page),
                full: sheet.full,
                more: false,
                collapsed: sheet.collapsed,
                on_toggle: Message::ModalSheet(SheetMessage::Toggle),
            },
            move |full, short| Message::ModalSheet(SheetMessage::Measured { key, full, short }),
            |dy| Message::ModalSheet(SheetMessage::Drag(dy)),
            |dy| Message::ModalSheet(SheetMessage::Release(dy)),
        );
        Some(
            container(icara::shield(sheet))
                .align_bottom(Fill)
                .width(Fill)
                .into(),
        )
    }

    /// What importing the file as chosen adds to the project.
    fn made(&self, import: &StepImport, counts: Counts, as_assembly: bool) -> String {
        let StepTarget {
            project,
            place,
            file,
        } = &import.target;
        let placed = match place {
            Place::Folder(_) => "",
            Place::Document(_) | Place::Replace(_) => ", placed here once",
        };
        if !as_assembly {
            let bodies = counted(import.file.outline.bodies, "body", "bodies");
            if self.goes_into_part(&import.target) {
                return format!("Adds {bodies} to this Part.");
            }
            return format!("Makes one Part with {bodies}{placed}.");
        }
        let view = self.project_view_of(project);
        let folder = view
            .and_then(|view| {
                let folder = match place {
                    Place::Folder(folder) => folder.clone(),
                    Place::Document(data) | Place::Replace(data) => {
                        step_import::folder_of(view, *data)?
                    }
                };
                step_import::free_folder(view, &folder, file).ok()
            })
            .map_or_default(|path| format!(" \"{}\"", path.get_name()));
        format!(
            "Makes the folder{folder} with {} and {}{placed}.",
            counted(counts.parts, "Part", "Parts"),
            counted(counts.assemblies, "Assembly", "Assemblies"),
        )
    }
}

/// What the file holds, like `14 parts, placed 37 times, 2 subassemblies`.
fn contained(counts: Counts) -> String {
    let mut parts = vec![counted(counts.parts, "part", "parts")];
    if counts.placed != counts.parts {
        parts.push(format!("placed {} times", counts.placed));
    }
    if counts.assemblies > 1 {
        parts.push(counted(
            counts.assemblies - 1,
            "subassembly",
            "subassemblies",
        ));
    }
    parts.join(", ")
}

/// The extent of a file in mm, with enough digits to tell a file in other units.
fn extent(mm: f64) -> String {
    if mm < 1.0 {
        format_significant(mm, 1)
    } else {
        format_decimals(mm, 1)
    }
}

/// What of the file an import leaves out or brings in wrong, a line for each kind.
fn left_out(outline: &modeling_module::operation::import::Outline) -> Vec<String> {
    let mut lines = Vec::new();
    match outline.skipped {
        0 => {}
        _ if !outline.format.is_step() => {
            lines.push("Surfaces too thin for a body are left out.".into());
        }
        1 => lines.push("1 loose surface is left out.".into()),
        n => lines.push(format!("{n} loose surfaces are left out.")),
    }
    if !outline.missing_files.is_empty() {
        let files = workspace_kit::documents::and_list(&outline.missing_files);
        lines.push(format!("Parts in other files are left out: {files}."));
    }
    lines.extend(outline.warnings());
    lines
}

pub fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}
