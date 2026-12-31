//! The settings of the app, all in one box that opens from the Projects page and from a document
//! (`docs/specs/settings.md`). Each is stored as it is chosen.

use crate::session_boxes::{self, BoxMessage, Typed};
use crate::{App, Message};
use icara::theme::{DIMMED_INK, TEXT_ROW, TEXT_SMALL};
use iced::widget::{column, row, text};
use iced::Element;
use modeling_module::expression::LengthUnit;
use modeling_workspace::viewport::gesture::ScrollInput;
use texts::common::common_close;
use workspace_kit::export::printer::{PrinterChoice, PrinterList, PrinterMessage};
use workspace_kit::ui::library::{self, InterfaceSize};

texts::area!(pub(crate) words, "settings");

/// Tells the box from the others over a page.
pub const BOX_KEY: &str = "app-settings";
const NAME_ID: &str = "settings-name";
/// Between what belongs to one heading and between the headings.
const ROW_GAP: f32 = 6.0;
const GROUP_GAP: f32 = 18.0;

const SCROLL_INPUTS: [(ScrollInput, texts::Text); 3] = [
    (ScrollInput::Automatic, words::settings_scroll_automatic),
    (ScrollInput::MouseWheel, words::settings_scroll_wheel),
    (ScrollInput::Touchpad, words::settings_scroll_touchpad),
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
    #[cfg(target_arch = "wasm32")]
    OpenNotice(&'static str),
    /// Sets the length unit new documents start in.
    NewDocumentsUse(LengthUnit),
    ScrollInput(ScrollInput),
    TouchSized(bool),
    InterfaceSize(InterfaceSize),
    /// Draws the interface one size larger, or one smaller.
    #[cfg(not(target_arch = "wasm32"))]
    StepInterfaceSize(bool),
    Printer(PrinterMessage),
    /// Opens the list, or closes it.
    Toggle(PrinterList),
    Name(Typed),
    /// Enter in the field of the name.
    NameTyped,
    /// Has the app speak this language until it quits.
    #[cfg(debug_driver)]
    Language(texts::Language),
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

fn hint<'a>(content: impl text::IntoFragment<'a>) -> text::Text<'a> {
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
            #[cfg(target_arch = "wasm32")]
            SettingsMessage::OpenNotice(id) => {
                if let Some(link) = crate::web::notice_link(id) {
                    link.click();
                }
                return;
            }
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
            SettingsMessage::InterfaceSize(size) => {
                self.set_interface_size(size);
                kept(library::set_interface_size(&root, size))
            }
            #[cfg(not(target_arch = "wasm32"))]
            SettingsMessage::StepInterfaceSize(larger) => {
                let size = self.interface_size.next(larger);
                self.set_interface_size(size);
                kept(library::set_interface_size(&root, size))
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
            #[cfg(debug_driver)]
            SettingsMessage::Language(language) => {
                texts::set_language(language);
                Ok(())
            }
        };
        let error = stored.err().map(|why| {
            if printer {
                words::settings_not_stored_lost(why)
            } else {
                words::settings_not_stored(why)
            }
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
        if typed.trim().is_empty() {
            return kept.map(words::settings_name_kept);
        }
        let bad = session::Name::try_from(typed.to_owned()).err()?;
        Some(kept.map_or_else(
            || words::settings_name_refused(bad),
            |name| words::settings_name_refused_kept(bad, name),
        ))
    }

    /// Closes the open list of the printer or the slicer, `false` where none shows.
    pub(crate) fn close_settings_list(&mut self) -> bool {
        let shown = self.settings.as_mut();
        shown.and_then(|shown| shown.open.take()).is_some()
    }

    /// Closes the box, keeping what a field still holds.
    pub(crate) fn close_settings(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.assistants.close();
        let named = self.keep_typed_name();
        let sized = (self.settings.take()).and_then(|mut shown| shown.printer.commit_size());
        if let Some(why) = named.err().or(sized) {
            self.report_file_error(words::settings_not_stored_lost(why));
        }
    }

    fn input_settings(&self) -> iced::widget::Column<'_, Message> {
        let small = icara::density::small_window();
        group(
            words::settings_input(),
            column![
                choices(
                    words::settings_scroll_input(),
                    SCROLL_INPUTS.map(|(input, name)| (input, name())),
                    self.scroll_input,
                    SettingsMessage::ScrollInput
                ),
                hint(words::settings_scroll_hint()),
                icara::checkbox_maybe(
                    words::settings_touch_sized(),
                    small || icara::density::forced(),
                    (!small).then_some(|on| send(SettingsMessage::TouchSized(on))),
                ),
            ]
            .push(small.then(|| hint(words::settings_touch_sized_always()))),
        )
    }

    fn display_settings(&self) -> iced::widget::Column<'_, Message> {
        let sizes = InterfaceSize::ALL.map(|size| {
            let name = match size {
                InterfaceSize::Usual => words::settings_interface_100(),
                InterfaceSize::Large => words::settings_interface_125(),
                InterfaceSize::Larger => words::settings_interface_150(),
                InterfaceSize::Double => words::settings_interface_200(),
            };
            (size, name)
        });
        let choices = choices(
            words::settings_interface_size(),
            sizes,
            self.interface_size,
            SettingsMessage::InterfaceSize,
        );
        let capped = (self.capped_interface())
            .map(|percent| hint(words::settings_interface_capped(percent.to_string())));
        group(words::settings_display(), column![choices].push(capped))
    }

    /// The box over the page, `None` while it is closed.
    pub(crate) fn settings_box(&self) -> Option<Element<'_, Message>> {
        let shown = self.settings.as_ref()?;
        #[cfg(not(target_arch = "wasm32"))]
        if self.assistants.shown {
            return Some(self.assistants_box());
        }
        let units = LengthUnit::ALL.map(|unit| (unit, unit.name()));
        let documents = group(
            words::settings_documents(),
            column![
                choices(
                    words::settings_length_unit(),
                    units,
                    self.new_document_length,
                    SettingsMessage::NewDocumentsUse
                ),
                hint(words::settings_length_unit_hint()),
            ],
        );
        let input = self.input_settings();
        let printer = shown.printer.view(
            shown.open,
            |list| send(SettingsMessage::Toggle(list)),
            Some(|message| send(SettingsMessage::Printer(message))),
        );
        let printing = group(words::settings_printing(), printer);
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
            words::settings_name(),
            column![icara::system_keyboard(name, &shown.name)]
                .push(problem)
                .spacing(ROW_GAP),
        );
        let sessions = group(
            words::settings_sessions(),
            column![
                name,
                hint(words::settings_name_hint()),
                icara::link_button(
                    session_boxes::words::sessions_open_connection(),
                    Some(Message::SessionBox(BoxMessage::Settings)),
                ),
            ],
        );
        #[cfg(not(target_arch = "wasm32"))]
        let sessions = sessions.push(icara::link_button(
            crate::assistants::words::assistants_title(),
            Some(Message::Assistant(crate::assistants::Action::Open)),
        ));
        let error = shown
            .error
            .clone()
            .map(|error| icara::status_block([icara::StatusLine::error(error)]));
        let groups = column![
            documents,
            self.display_settings(),
            input,
            printing,
            sessions
        ]
        .push(error)
        .spacing(GROUP_GAP);
        let close = send(SettingsMessage::Close);
        let footer = icara::pill_button(common_close(), Some(close));
        #[cfg(target_arch = "wasm32")]
        let notice = |id, label| {
            crate::web::notice_link(id)
                .map(|_| icara::link_button(label, Some(send(SettingsMessage::OpenNotice(id)))))
        };
        #[cfg(target_arch = "wasm32")]
        let footer = row![footer]
            .push(notice("privacy", words::settings_privacy()))
            .push(notice("impressum", words::settings_impressum()))
            .spacing(12)
            .align_y(iced::Alignment::Center);
        Some(session_boxes::modal(
            words::settings_app().to_owned(),
            groups,
            icara::lone_footer(footer),
            Message::Escape,
        ))
    }

    /// Maps a debug command of the settings to its message.
    #[cfg(debug_driver)]
    pub(crate) fn debug_settings_message(&self, head: &str, arg: &str) -> Option<Message> {
        Some(send(match (head, arg) {
            #[cfg(not(target_arch = "wasm32"))]
            ("assistants", arg) => return self.debug_assistant(arg),
            ("settings", "") => SettingsMessage::Open,
            ("settings", "close") => SettingsMessage::Close,
            ("interfacesize", percent) => {
                let mut sizes = InterfaceSize::ALL.into_iter();
                let size = sizes.find(|size| size.percent().to_string() == percent)?;
                SettingsMessage::InterfaceSize(size)
            }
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
            ("language", code) => {
                let mut known = [texts::ENGLISH, texts::TEST].into_iter();
                SettingsMessage::Language(known.find(|language| language.code() == code)?)
            }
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
            "new documents={} scroll={:?} touch={} printer={} x {} x {} slicer={:?} name={:?} error={:?} interface={}%",
            self.new_document_length.suffix(),
            self.scroll_input,
            icara::density::forced(),
            printer.width,
            printer.depth,
            printer.height,
            shown.printer.slicer(),
            shown.name,
            shown.error,
            self.interface_size.percent(),
        ))
    }
}
