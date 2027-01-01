//! The user's printer and slicer, chosen in the Print dialog and in the settings of the app.

use super::print::millimeters;
use crate::ui::library::{self, PrintSettings};
use model_io::print::{Direction, Printer};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use texts::untranslated;

texts::area!(words, "printer");

/// The sizes a printer can have, in millimetres.
const SIZES: std::ops::RangeInclusive<f64> = 10.0..=2000.0;

/// A common size of printers.
struct Common {
    size: Printer,
    label: &'static str,
    /// Printers that have it.
    printers: &'static str,
}

/// The sizes and names of printers read the same in every language.
const fn common(size: [f64; 3], label: &'static str, printers: &'static str) -> Common {
    let [width, depth, height] = size;
    let size = Printer {
        width,
        depth,
        height,
    };
    Common {
        size,
        label,
        printers,
    }
}

/// Sizes to pick from.
const COMMON: [Common; 6] = [
    common(
        [180.0; 3],
        "180 x 180 x 180 mm",
        untranslated("Bambu Lab A1 mini"),
    ),
    common(
        [220.0, 220.0, 250.0],
        "220 x 220 x 250 mm",
        untranslated("Creality Ender-3 V3"),
    ),
    common(
        [250.0, 210.0, 220.0],
        "250 x 210 x 220 mm",
        untranslated("Prusa MK4"),
    ),
    common(
        [250.0, 220.0, 270.0],
        "250 x 220 x 270 mm",
        untranslated("Prusa CORE One"),
    ),
    common(
        [256.0; 3],
        "256 x 256 x 256 mm",
        untranslated("Bambu Lab A1, P1, X1"),
    ),
    common(
        [300.0; 3],
        "300 x 300 x 300 mm",
        untranslated("Creality K1 Max"),
    ),
];

/// The directions of a printer in the order its fields show.
const DIRECTIONS: [(Direction, texts::Text); 3] = [
    (Direction::Width, words::printer_width),
    (Direction::Depth, words::printer_depth),
    (Direction::Height, words::printer_height),
];

/// Counts the times this app stored a printer or slicer, so every place that shows them follows.
static STORED: AtomicUsize = AtomicUsize::new(0);

/// A list one of the rows opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrinterList {
    /// The sizes of printers.
    Sizes,
    Slicers,
}

#[derive(Debug, Clone)]
pub enum PrinterMessage {
    /// The field of a direction holds this text.
    Type(Direction, String),
    /// Enter in a field, or it lost the focus.
    Typed,
    /// Has the printer a size of its own, typed in.
    OtherSize,
    Size(Printer),
    /// Asks for a program.
    ChooseSlicer,
    /// Opens files in this program, `None` in the system's.
    Slicer(Option<PathBuf>),
    /// Has this program stand in for the system's, `None` for a system without one.
    #[cfg(debug_driver)]
    System(Option<PathBuf>),
}

/// The printer's size and the slicer as the user set them, with the field being typed into.
#[derive(Debug, Clone)]
pub struct PrinterChoice {
    printer: Printer,
    slicer: Option<PathBuf>,
    /// The program chosen last and its name, listed as long as the choice is on screen.
    #[cfg(not(target_arch = "wasm32"))]
    listed_slicer: Option<(PathBuf, String)>,
    /// The field typed into and its text, until it loses the focus.
    typing: Option<(Direction, String)>,
    /// The printer's size is typed in, also while it equals a common one.
    other_size: bool,
    /// [`STORED`] when the printer and slicer were read.
    read: usize,
}

/// The program at `slicer` with its name.
#[cfg(not(target_arch = "wasm32"))]
fn named(slicer: PathBuf) -> (PathBuf, String) {
    let name = super::slicer::name(&slicer);
    (slicer, name)
}

impl PrinterChoice {
    /// The printer and slicer the user chose last.
    #[must_use]
    pub fn load() -> Self {
        let read = STORED.load(Ordering::SeqCst);
        let settings = library::load_state(&storage::layout::projects_root()).print;
        let usual = PrintSettings::default();
        let size = |kept: f64, usual| if SIZES.contains(&kept) { kept } else { usual };
        let printer = Printer {
            width: size(settings.width, usual.width),
            depth: size(settings.depth, usual.depth),
            height: size(settings.height, usual.height),
        };
        Self {
            printer,
            #[cfg(not(target_arch = "wasm32"))]
            listed_slicer: settings.slicer.clone().map(named),
            slicer: settings.slicer,
            typing: None,
            other_size: !COMMON.iter().any(|common| common.size == printer),
            read,
        }
    }

    /// Takes over what was chosen in another place that shows the printer.
    pub fn follow(&mut self) {
        if STORED.load(Ordering::SeqCst) != self.read {
            *self = Self::load();
        }
    }

    /// Takes a choice, returning why it could not be kept for the next time.
    pub fn update(&mut self, message: PrinterMessage) -> Option<String> {
        match message {
            PrinterMessage::Type(direction, text) => {
                let other = matches!(&self.typing, Some((typed, _)) if *typed != direction);
                let error = other.then(|| self.commit_size()).flatten();
                self.typing = Some((direction, text));
                self.other_size = true;
                return error;
            }
            PrinterMessage::Typed => return self.commit_size(),
            PrinterMessage::OtherSize => self.other_size = true,
            PrinterMessage::Size(printer) => {
                self.typing = None;
                self.other_size = false;
                self.printer = printer;
                return self.keep();
            }
            #[cfg(not(target_arch = "wasm32"))]
            PrinterMessage::ChooseSlicer => {
                let slicer = super::slicer::choose()?;
                return self.update(PrinterMessage::Slicer(Some(slicer)));
            }
            #[cfg(target_arch = "wasm32")]
            PrinterMessage::ChooseSlicer => {}
            #[cfg(debug_driver)]
            PrinterMessage::System(program) => super::slicer::stand_in(program),
            PrinterMessage::Slicer(slicer) => {
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(slicer) = &slicer {
                    self.listed_slicer = Some(named(slicer.clone()));
                }
                self.slicer = slicer;
                return self.keep();
            }
        }
        None
    }

    /// Ends typing into a size, which stays as it was unless the text is one.
    pub fn commit_size(&mut self) -> Option<String> {
        let printer = self.printer();
        self.typing = None;
        if printer == self.printer {
            return None;
        }
        self.printer = printer;
        self.keep()
    }

    fn keep(&mut self) -> Option<String> {
        let Printer {
            width,
            depth,
            height,
        } = self.printer;
        let settings = PrintSettings {
            width,
            depth,
            height,
            slicer: self.slicer.clone(),
        };
        match library::set_print(&storage::layout::projects_root(), settings) {
            Ok(()) => {
                self.read = STORED.fetch_add(1, Ordering::SeqCst) + 1;
                None
            }
            Err(e) => Some(e.to_string()),
        }
    }

    /// The printer with the size being typed once that is one.
    #[must_use]
    pub fn printer(&self) -> Printer {
        let mut printer = self.printer;
        if let Some((direction, size)) = self.typed() {
            match direction {
                Direction::Width => printer.width = size,
                Direction::Depth => printer.depth = size,
                Direction::Height => printer.height = size,
            }
        }
        printer
    }

    /// The program that opens printed files, `None` for the system's. A Flatpak can't start one
    /// chosen in another install of the app.
    #[must_use]
    pub fn slicer(&self) -> Option<&Path> {
        (self.slicer.as_deref()).filter(|_| !storage::sandbox::flatpak())
    }

    fn typed(&self) -> Option<(Direction, f64)> {
        let (direction, text) = self.typing.as_ref()?;
        let size: f64 = text.trim().replace(',', ".").parse().ok()?;
        SIZES.contains(&size).then_some((*direction, size))
    }

    /// The printer's size and on the desktop the slicer, with the `open` one of their lists.
    pub fn view<'a, M: Clone + 'a>(
        &'a self,
        open: Option<PrinterList>,
        toggle: impl Fn(PrinterList) -> M,
        send: Option<impl Fn(PrinterMessage) -> M + Copy + 'a>,
    ) -> iced::widget::Column<'a, M> {
        let choice = |label, detail, active, message| icara::RowChoice {
            label,
            detail,
            active,
            on_press: send.map(|send| send(message)),
        };
        let common = COMMON.iter().map(|common| {
            let active = !self.other_size && common.size == self.printer;
            let message = PrinterMessage::Size(common.size);
            choice(common.label, Some(common.printers), active, message)
        });
        let other = choice(
            words::printer_other(),
            Some(words::printer_other_hint()),
            self.other_size,
            PrinterMessage::OtherSize,
        );
        let printer = icara::menu_row(
            words::printer_printer(),
            common.chain([other]).collect(),
            open == Some(PrinterList::Sizes),
            toggle(PrinterList::Sizes),
        );
        let mut rows = iced::widget::column![printer].spacing(8);
        for (direction, label) in DIRECTIONS.into_iter().filter(|_| self.other_size) {
            let typing = (self.typing.as_ref()).filter(|(typed, _)| *typed == direction);
            let value = typing.map_or_else(
                || millimeters(self.printer.along(direction)),
                |(_, text)| text.clone(),
            );
            let mut field = icara::value_field(label(), value, "mm")
                .invalid(typing.is_some() && self.typed().is_none());
            if let Some(send) = send {
                field = field
                    .on_input(move |text| send(PrinterMessage::Type(direction, text)))
                    .on_submit(send(PrinterMessage::Typed))
                    .on_blur(send(PrinterMessage::Typed));
            }
            rows = rows.push(field);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let rows = if storage::sandbox::flatpak() {
            rows
        } else {
            let system = choice(
                words::printer_system(),
                Some(words::printer_system_hint()),
                self.slicer.is_none(),
                PrinterMessage::Slicer(None),
            );
            let listed = self.listed_slicer.as_ref().map(|(path, name)| {
                let active = self.slicer.is_some();
                let message = PrinterMessage::Slicer(Some(path.clone()));
                choice(name, None, active, message)
            });
            let another = choice(
                words::printer_choose(),
                Some(words::printer_choose_hint()),
                false,
                PrinterMessage::ChooseSlicer,
            );
            rows.push(icara::menu_row_with(
                words::printer_slicer(),
                std::iter::once(system).chain(listed).collect(),
                Some(another),
                open == Some(PrinterList::Slicers),
                toggle(PrinterList::Slicers),
            ))
        };
        rows
    }

    /// The message of `msg printsize:<side>:<size>` and the other debug commands of the printer.
    #[cfg(debug_driver)]
    #[must_use]
    pub fn debug_message(head: &str, arg: &str) -> Option<PrinterMessage> {
        let direction = |side: &str| match side {
            "width" => Some(Direction::Width),
            "depth" => Some(Direction::Depth),
            "height" => Some(Direction::Height),
            _ => None,
        };
        let path = || (!arg.is_empty()).then(|| arg.into());
        Some(match head {
            "printsize" => {
                let (side, text) = arg.split_once(':')?;
                PrinterMessage::Type(direction(side)?, text.into())
            }
            "printtyped" => PrinterMessage::Typed,
            "printslicer" => PrinterMessage::Slicer(path()),
            "printsystem" => PrinterMessage::System(path()),
            _ => return None,
        })
    }
}
