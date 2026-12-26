//! The settings of the app, all in one box that opens from the Projects page and from a document
//! (`docs/specs/settings.md`). Each is stored as it is chosen.

use crate::session_boxes::{self, BoxMessage, Typed};
use crate::{App, Message};
use icara::theme::{DIMMED_INK, TEXT_ROW, TEXT_SMALL};
use iced::widget::{column, row, text};
use iced::Element;
use modeling_module::expression::LengthUnit;
use modeling_workspace::viewport::gesture::ScrollInput;
use workspace_kit::export::printer::{PrinterChoice, PrinterList, PrinterMessage};
use workspace_kit::ui::library;

/// The button on the Projects page.
pub const LABEL: &str = "Settings";
/// The box, and what opens it where a document has settings of its own.
pub const APP_LABEL: &str = "App settings";
/// What somebody looking for a setting types.
pub const SEARCH_NAMES: &[&str] = &[
    "settings",
    "preferences",
    "options",
    "default units",
    "inches",
    "mouse",
    "touchpad",
    "scroll",
    "slicer",
    "display name",
];
const NAME_ID: &str = "settings-name";
/// Between what belongs to one heading and between the headings.
const ROW_GAP: f32 = 6.0;
const GROUP_GAP: f32 = 18.0;

const SCROLL_INPUTS: [(ScrollInput, &str); 3] = [
    (ScrollInput::Automatic, "Automatic"),
    (ScrollInput::MouseWheel, "Mouse wheel"),
    (ScrollInput::Touchpad, "Touchpad"),
];

/// The open box.
#[derive(Debug)]
pub struct SettingsBox {
    printer: PrinterChoice,
    /// The list of the printer or the slicer that shows.
    open: Option<PrinterList>,
    /// The display name as typed, stored once it is left.
    name: String,
    /// Why the last choice could not be kept.
    error: Option<String>,
}

/// Actions of the box, see `App::update_settings`.
#[derive(Debug, Clone)]
pub enum SettingsMessage {
    Open,
    Close,
    /// Sets the length unit new documents start in.
    NewDocumentsUse(LengthUnit),
    ScrollInput(ScrollInput),
    TouchSized(bool),
    Printer(PrinterMessage),
    /// Opens the list, or closes it.
    Toggle(PrinterList),
    Name(Typed),
    /// Enter in the field of the name.
    NameTyped,
}

const fn send(message: SettingsMessage) -> Message {
    Message::Settings(message)
}

/// The settings that belong together under their heading.
fn group<'a>(
    heading: &'static str,
    rows: iced::widget::Column<'a, Message>,
) -> iced::widget::Column<'a, Message> {
    column![
        text(heading)
            .size(TEXT_ROW)
            .font(icara::fonts::SERIF_SEMIBOLD),
        rows.spacing(ROW_GAP)
    ]
    .spacing(ROW_GAP)
}

fn hint<'a>(content: &'static str) -> text::Text<'a> {
    text(content).size(TEXT_SMALL).color(DIMMED_INK)
}

/// `label` over one button per choice, of which the `chosen` one is pressed.
fn choices<'a, T: PartialEq + Copy + 'a>(
    label: &'static str,
    of: impl IntoIterator<Item = (T, &'static str)>,
    chosen: T,
    message: impl Fn(T) -> SettingsMessage,
) -> Element<'a, Message> {
    let buttons = of.into_iter().fold(row![], |buttons, (value, name)| {
        let choose = send(message(value));
        buttons.push(icara::segment_button(name, value == chosen, Some(choose)))
    });
    icara::caption(label, buttons.wrap())
}

impl App {
    pub(crate) fn update_settings(&mut self, message: SettingsMessage) {
        if matches!(message, SettingsMessage::Open) {
            self.close_menus();
            self.settings = Some(SettingsBox {
                printer: PrinterChoice::load(),
                open: None,
                name: self.user.user().name.clone().unwrap_or_default(),
                error: None,
            });
            return;
        }
        let open = (self.settings.as_mut()).and_then(|shown| shown.open.take());
        let root = storage::layout::projects_root();
        let kept = |stored: Result<(), library::SaveStateError>| stored.map_err(|e| e.to_string());
        // A choice counts for this run also where it can't be stored, but `3D print` reads the
        // printer and the slicer from the file.
        let printer = matches!(message, SettingsMessage::Printer(_));
        let stored = match message {
            SettingsMessage::Open => Ok(()),
            SettingsMessage::Close => {
                self.close_settings();
                Ok(())
            }
            SettingsMessage::NewDocumentsUse(length) => {
                self.new_document_length = length;
                kept(library::set_new_document_length(&root, length))
            }
            SettingsMessage::ScrollInput(input) => {
                self.scroll_input = input;
                kept(library::set_scroll_input(&root, input))
            }
            SettingsMessage::TouchSized(on) => {
                icara::density::set_forced(on);
                kept(library::set_touch_density(&root, on))
            }
            SettingsMessage::Printer(message) => {
                let shown = self.settings.as_mut();
                let failed = shown.and_then(|shown| shown.printer.update(message));
                failed.map_or(Ok(()), Err)
            }
            SettingsMessage::Toggle(list) => {
                if let Some(shown) = &mut self.settings {
                    shown.open = (open != Some(list)).then_some(list);
                }
                Ok(())
            }
            SettingsMessage::Name(Typed(name)) => {
                if let Some(shown) = &mut self.settings {
                    shown.name = name;
                }
                Ok(())
            }
            SettingsMessage::NameTyped => self.keep_typed_name(),
        };
        let error = stored.err().map(|why| {
            let counts = if printer {
                ""
            } else {
                "It counts until CADara quits. "
            };
            format!("The setting could not be stored. {counts}{why}")
        });
        match &mut self.settings {
            Some(shown) => shown.error = error,
            None => {
                if let Some(error) = error {
                    self.report_file_error(error);
                }
            }
        }
    }

    /// Takes over the name typed. Without a usable one the name from before stays, as
    /// [`Self::name_problem`] says while it is typed.
    fn keep_typed_name(&mut self) -> Result<(), String> {
        let Some(shown) = &self.settings else {
            return Ok(());
        };
        let Ok(name) = session::Name::try_from(shown.name.clone()) else {
            return Ok(());
        };
        self.call_user(&name).map_err(|e| e.to_string())
    }

    /// Why the name typed as `typed` is not taken over.
    fn name_problem(&self, typed: &str) -> Option<String> {
        let kept = self.user.user().name.as_deref();
        let keeps = kept.map(|name| format!("You keep the name {name}."));
        if typed.trim().is_empty() {
            return keeps;
        }
        let bad = session::Name::try_from(typed.to_owned()).err()?;
        let keeps = keeps.unwrap_or_else(|| "This one is not kept.".into());
        Some(format!("{bad} {keeps}"))
    }

    /// Closes the open list of the printer or the slicer, `false` where none shows.
    pub(crate) fn close_settings_list(&mut self) -> bool {
        let shown = self.settings.as_mut();
        shown.and_then(|shown| shown.open.take()).is_some()
    }

    /// Closes the box, keeping what a field still holds.
    pub(crate) fn close_settings(&mut self) {
        let named = self.keep_typed_name();
        let sized = (self.settings.take()).and_then(|mut shown| shown.printer.commit_size());
        if let Some(why) = named.err().or(sized) {
            self.report_file_error(format!("The setting could not be stored. {why}"));
        }
    }

    /// The box over the page, `None` while it is closed.
    pub(crate) fn settings_box(&self) -> Option<Element<'_, Message>> {
        let shown = self.settings.as_ref()?;
        let units = LengthUnit::ALL.map(|unit| (unit, unit.name()));
        let documents = group(
            "New documents",
            column![
                choices(
                    "Length unit",
                    units,
                    self.new_document_length,
                    SettingsMessage::NewDocumentsUse
                ),
                hint(
                    "A document you already have keeps its unit. To change it, open the menu of its title at the top of the side panels and pick Length."
                ),
            ],
        );
        let small = icara::density::small_window();
        let input = group(
            "Mouse and touch",
            column![
                choices(
                    "Scroll input",
                    SCROLL_INPUTS,
                    self.scroll_input,
                    SettingsMessage::ScrollInput
                ),
                hint("A mouse wheel zooms, two fingers on a touchpad move the view."),
                icara::checkbox_maybe(
                    "Touch-sized controls",
                    small || icara::density::forced(),
                    (!small).then_some(|on| send(SettingsMessage::TouchSized(on))),
                ),
            ]
            .push(small.then(|| hint("Always on at this window size."))),
        );
        let printer = shown.printer.view(
            shown.open,
            |list| send(SettingsMessage::Toggle(list)),
            Some(|message| send(SettingsMessage::Printer(message))),
        );
        let printing = group("3D printing", printer);
        let name = icara::inline_text_hint(
            "",
            session_boxes::MAX_NAME,
            NAME_ID,
            &shown.name,
            |typed| send(SettingsMessage::Name(Typed(typed))),
            send(SettingsMessage::NameTyped),
        );
        let problem = self.name_problem(&shown.name).map(|problem| {
            let line = if shown.name.trim().is_empty() {
                icara::StatusLine::info(problem)
            } else {
                icara::StatusLine::error(problem)
            };
            icara::status_block([line])
        });
        let name = icara::caption(
            "Your display name",
            column![icara::system_keyboard(name, &shown.name)]
                .push(problem)
                .spacing(ROW_GAP),
        );
        let sessions = group(
            "Working with others",
            column![
                name,
                hint("People in a session with you see it, and it stays with your changes."),
                icara::link_button(
                    "Connection settings\u{2026}",
                    Some(Message::SessionBox(BoxMessage::Settings)),
                ),
            ],
        );
        let error = shown
            .error
            .clone()
            .map(|error| icara::status_block([icara::StatusLine::error(error)]));
        let groups = column![documents, input, printing, sessions]
            .push(error)
            .spacing(GROUP_GAP);
        let close = send(SettingsMessage::Close);
        Some(session_boxes::modal(
            APP_LABEL.to_owned(),
            groups,
            icara::lone_footer(icara::pill_button("Close", Some(close.clone()))),
            close,
        ))
    }

    /// Maps a debug command of the settings to its message.
    #[cfg(debug_driver)]
    pub(crate) fn debug_settings_message(&self, head: &str, arg: &str) -> Option<Message> {
        Some(send(match (head, arg) {
            ("settings", "") => SettingsMessage::Open,
            ("settings", "close") => SettingsMessage::Close,
            ("newdocunits", unit) => {
                let mut units = LengthUnit::ALL.into_iter();
                SettingsMessage::NewDocumentsUse(units.find(|length| length.suffix() == unit)?)
            }
            ("scrollinput", input) => SettingsMessage::ScrollInput(match input {
                "auto" => ScrollInput::Automatic,
                "wheel" => ScrollInput::MouseWheel,
                "touchpad" => ScrollInput::Touchpad,
                _ => return None,
            }),
            ("settingsname", name) => SettingsMessage::Name(Typed(name.replace('_', " "))),
            ("printsizes", _) if self.settings.is_some() => {
                SettingsMessage::Toggle(PrinterList::Sizes)
            }
            ("printslicers", _) if self.settings.is_some() => {
                SettingsMessage::Toggle(PrinterList::Slicers)
            }
            _ => {
                self.settings.as_ref()?;
                SettingsMessage::Printer(PrinterChoice::debug_message(head, arg)?)
            }
        }))
    }

    /// The line `dump` logs of the open box.
    #[cfg(debug_driver)]
    pub(crate) fn debug_settings_dump(&self) -> Option<String> {
        let shown = self.settings.as_ref()?;
        let printer = shown.printer.printer();
        Some(format!(
            "new documents={} scroll={:?} touch={} printer={} x {} x {} slicer={:?} name={:?} error={:?}",
            self.new_document_length.suffix(),
            self.scroll_input,
            icara::density::forced(),
            printer.width,
            printer.depth,
            printer.height,
            shown.printer.slicer(),
            shown.name,
            shown.error,
        ))
    }
}
