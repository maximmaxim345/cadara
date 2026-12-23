//! The Print dialog: the bodies on the plate, the side each lies on, the printer and the slicer.

use super::picture::{Picture, Standing};
use super::ExportError;
use crate::ui::library::{self, PrintSettings};
use model_io::print::{arrange, Direction, Laid, Plate, Printable, Printer};
use nalgebra::Matrix3;
use occara::shape::Shape;
use occara::step::{Content, Location, Product};
use project::ProjectView;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Weak};

/// The sizes a printer can have, in millimetres.
const SIZES: std::ops::RangeInclusive<f64> = 10.0..=2000.0;

/// Sizes to pick from, each with printers that have it.
const COMMON: [([f64; 3], &str); 6] = [
    ([180.0, 180.0, 180.0], "Bambu Lab A1 mini"),
    ([220.0, 220.0, 250.0], "Creality Ender-3 V3"),
    ([250.0, 210.0, 220.0], "Prusa MK4"),
    ([250.0, 220.0, 270.0], "Prusa CORE One"),
    ([256.0, 256.0, 256.0], "Bambu Lab A1, P1, X1"),
    ([300.0, 300.0, 300.0], "Creality K1 Max"),
];

/// The directions of a printer in the order its fields show.
const DIRECTIONS: [(Direction, &str); 3] = [
    (Direction::Width, "Width"),
    (Direction::Depth, "Depth"),
    (Direction::Height, "Height"),
];

/// Height of the picture of the plate, leaving a finger room to scroll beside it in a side sheet.
const fn picture_height(place: workspace::DialogPlace) -> f32 {
    match place {
        workspace::DialogPlace::Float { .. } => 230.0,
        workspace::DialogPlace::Side { .. } => 140.0,
        _ => 200.0,
    }
}

/// Most warnings the dialog lists before it counts the rest.
const NAMED_WARNINGS: usize = 3;

/// The dialogs whose bodies are being laid flat, each landing with a wake of the app.
static LAYING: AtomicUsize = AtomicUsize::new(0);

/// Counts the shapes that landed in any dialog.
static LANDED: AtomicUsize = AtomicUsize::new(1);

/// Whether an open Print dialog still lays its bodies flat.
#[must_use]
pub fn laying() -> bool {
    LAYING.load(Ordering::SeqCst) > 0
}

#[derive(Debug, Clone)]
pub enum PrintMessage {
    /// A click on this face of this body in the picture.
    Face(usize, usize),
    /// Takes every chosen side back.
    LayFlat,
    /// Has the kernel make no triangles of this body, like a broken one.
    #[cfg(debug_driver)]
    Break(usize),
    /// The field of a direction holds this text.
    Type(Direction, String),
    /// Enter in a field, or it lost the focus.
    Typed,
    /// Shows or hides the common sizes.
    CommonSizes(bool),
    Printer(Printer),
    /// Asks for a program.
    ChooseSlicer,
    /// Opens files in this program, `None` in the system's.
    Slicer(Option<PathBuf>),
    /// Has this program stand in for the system's, `None` for a system without one.
    #[cfg(debug_driver)]
    System(Option<PathBuf>),
}

/// What was read of a body's shape for laying it.
#[derive(Debug, Clone)]
struct Sides {
    body: Arc<Printable>,
    /// The side it lies on by itself, `None` when it can stand on none.
    best: Option<usize>,
    laid: Laid,
}

/// What was read of each shape, `None` of one the kernel makes no triangles of.
type Landed = Vec<Option<Sides>>;

/// What is known of a body's shape.
#[derive(Debug, Clone)]
enum Read {
    /// Nothing yet, and nothing is asked before its part is checked.
    Waits,
    Lies(Sides),
    /// It has no triangles, so it can't print.
    Broken,
}

/// A solid of a listed part.
#[derive(Debug, Clone)]
struct Body<Id> {
    part: Id,
    /// Which of the part's bodies.
    nth: usize,
    name: String,
    shape: Shape,
    /// How the document turns it.
    turned: Matrix3<f64>,
    read: Read,
    /// The face the user put down.
    chosen: Option<usize>,
    /// What it was before the model was built again, with the face chosen then.
    before: Option<(Arc<Printable>, usize)>,
}

impl<Id> Body<Id> {
    const fn sides(&self) -> Option<&Sides> {
        match &self.read {
            Read::Lies(sides) => Some(sides),
            Read::Waits | Read::Broken => None,
        }
    }

    /// Takes what was read of its shape. A shape built again the same way keeps its chosen side.
    fn land(&mut self, sides: Option<Sides>) {
        let Some(sides) = sides else {
            self.read = Read::Broken;
            return;
        };
        let kept = self.before.take().filter(|(body, _)| {
            body.triangles == sides.body.triangles
                && body.faces == sides.body.faces
                && body.vertices == sides.body.vertices
        });
        self.chosen = kept.map(|(_, face)| face);
        let laid = self
            .chosen
            .map(|face| sides.body.laid(&self.turned, Some(face)));
        self.read = Read::Lies(Sides {
            laid: laid.unwrap_or(sides.laid),
            ..sides
        });
    }
}

/// The state of an open Print dialog besides its parts.
#[derive(Debug)]
pub struct Print<Id> {
    printer: Printer,
    slicer: Option<PathBuf>,
    /// The field typed into and its text, until it loses the focus.
    typing: Option<(Direction, String)>,
    common_sizes: bool,
    bodies: Vec<Body<Id>>,
    /// The bodies of a changed document, until the checked ones are laid and take the place of the
    /// ones on show.
    next: Option<Vec<Body<Id>>>,
    /// The document the bodies are read from, none before its model is built.
    read: Weak<ProjectView>,
    /// The document changed and its model is not built yet, so the bodies are the ones before.
    building: bool,
    /// Tells the bodies on show from any shown before, also where memory is used again.
    revision: usize,
    /// Which bodies are being laid, of the next ones when there are any.
    laying: Option<(Vec<usize>, mpsc::Receiver<Landed>)>,
    /// Why the bodies can't be shown.
    failed: Option<String>,
    /// The last click hit a curved face.
    missed: bool,
    /// Where the file goes, in the project's folder.
    folder: PathBuf,
}

/// The checked bodies and where each lies.
struct Set<'a, Id> {
    /// The ones that print, each with its place among all bodies.
    bodies: Vec<(usize, &'a Body<Id>, &'a Sides)>,
    plate: Plate,
    /// Some are still being laid.
    waits: bool,
    /// The names of the ones that can't print.
    broken: Vec<String>,
}

/// The rotation of `location`.
fn rotation(location: &Location) -> Matrix3<f64> {
    Matrix3::from_fn(|row, column| location[row][column])
}

/// `value` as a size reads, at most one decimal.
fn millimeters(value: f64) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    format!("{rounded}")
}

/// Reads each shape once however many bodies share it.
fn lay(shapes: &[(Shape, Matrix3<f64>)]) -> Landed {
    type Known<'a> = Vec<(&'a Shape, Option<Arc<Printable>>)>;
    let mut known: HashMap<u64, Known<'_>> = HashMap::new();
    shapes
        .iter()
        .map(|(shape, turned)| {
            let same = known.entry(shape.identity_hash()).or_default();
            let found = same.iter().find(|(other, _)| other.is_equal(shape));
            let body = if let Some((_, body)) = found {
                body.clone()
            } else {
                let read = Printable::of(shape)
                    .inspect_err(|e| log::warn!("A body can't be laid on the plate: {e}"));
                let body = read.ok().map(Arc::new);
                same.push((shape, body.clone()));
                body
            }?;
            let best = body.best_side(turned);
            let laid = body.laid(turned, best);
            Some(Sides { body, best, laid })
        })
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn start(shapes: Vec<(Shape, Matrix3<f64>)>) -> mpsc::Receiver<Landed> {
    struct Runs;
    impl Drop for Runs {
        fn drop(&mut self) {
            LAYING.fetch_sub(1, Ordering::SeqCst);
            crate::background::wake();
        }
    }
    let (send, landing) = mpsc::channel();
    LAYING.fetch_add(1, Ordering::SeqCst);
    let runs = Runs;
    crate::background::spawn_kernel_work(move || {
        let _runs = runs;
        // Nobody waits once the dialog closed.
        let _ = send.send(lay(&shapes));
        drop(send);
    });
    landing
}

/// Here, since a page has no threads and the triangles are already made for the view.
#[cfg(target_arch = "wasm32")]
fn start(shapes: Vec<(Shape, Matrix3<f64>)>) -> mpsc::Receiver<Landed> {
    let (send, landing) = mpsc::channel();
    let _ = send.send(lay(&shapes));
    landing
}

impl<Id: Clone + PartialEq> Print<Id> {
    /// The dialog of a document whose project lies in `project`, with the user's settings.
    pub(super) fn new(project: &std::path::Path) -> Self {
        let settings = library::load_state(&storage::layout::projects_root()).print;
        let usual = PrintSettings::default();
        let size = |kept: f64, usual| if SIZES.contains(&kept) { kept } else { usual };
        Self {
            printer: Printer {
                width: size(settings.width, usual.width),
                depth: size(settings.depth, usual.depth),
                height: size(settings.height, usual.height),
            },
            slicer: settings.slicer,
            typing: None,
            common_sizes: false,
            bodies: Vec::new(),
            next: None,
            read: Weak::new(),
            building: false,
            revision: 0,
            laying: None,
            failed: None,
            missed: false,
            folder: project.join("prints"),
        }
    }

    /// Takes a choice, returning why it could not be kept for the next time.
    pub(super) fn update(&mut self, message: PrintMessage) -> Option<String> {
        if !matches!(message, PrintMessage::Face(..)) {
            self.missed = false;
        }
        match message {
            // The bodies on show are about to go.
            PrintMessage::Face(..) | PrintMessage::LayFlat if self.next.is_some() => {}
            PrintMessage::Face(body, face) => {
                let body = self.bodies.get_mut(body)?;
                let Read::Lies(sides) = &mut body.read else {
                    return None;
                };
                self.missed = !sides.body.is_flat(face);
                if !self.missed {
                    body.chosen = Some(face);
                    sides.laid = sides.body.laid(&body.turned, body.chosen);
                }
            }
            PrintMessage::LayFlat => {
                for body in &mut self.bodies {
                    if let (Some(_), Read::Lies(sides)) = (body.chosen.take(), &mut body.read) {
                        sides.laid = sides.body.laid(&body.turned, sides.best);
                    }
                }
            }
            #[cfg(debug_driver)]
            PrintMessage::Break(body) => {
                let body = self.bodies.get_mut(body)?;
                body.shape = occara::shape::Compound::builder().build();
                body.read = Read::Waits;
            }
            PrintMessage::Type(direction, text) => {
                let other = matches!(&self.typing, Some((typed, _)) if *typed != direction);
                let error = other.then(|| self.commit_size()).flatten();
                self.typing = Some((direction, text));
                return error;
            }
            PrintMessage::Typed => return self.commit_size(),
            PrintMessage::CommonSizes(shown) => self.common_sizes = shown,
            PrintMessage::Printer(printer) => {
                self.typing = None;
                self.common_sizes = false;
                self.printer = printer;
                return self.keep_settings();
            }
            #[cfg(not(target_arch = "wasm32"))]
            PrintMessage::ChooseSlicer => {
                self.slicer = Some(super::slicer::choose()?);
                return self.keep_settings();
            }
            #[cfg(target_arch = "wasm32")]
            PrintMessage::ChooseSlicer => {}
            #[cfg(debug_driver)]
            PrintMessage::System(program) => super::slicer::stand_in(program),
            PrintMessage::Slicer(slicer) => {
                self.slicer = slicer;
                return self.keep_settings();
            }
        }
        None
    }

    /// Ends typing into a size, which stays as it was unless the text is one.
    pub(super) fn commit_size(&mut self) -> Option<String> {
        let printer = self.printer();
        self.typing = None;
        if printer == self.printer {
            return None;
        }
        self.printer = printer;
        self.keep_settings()
    }

    fn keep_settings(&self) -> Option<String> {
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
        library::set_print(&storage::layout::projects_root(), settings)
            .err()
            .map(|e| e.to_string())
    }

    /// The printer with the size being typed once that is one.
    fn printer(&self) -> Printer {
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

    fn typed(&self) -> Option<(Direction, f64)> {
        let (direction, text) = self.typing.as_ref()?;
        let size: f64 = text.trim().replace(',', ".").parse().ok()?;
        SIZES.contains(&size).then_some((*direction, size))
    }

    /// Follows the document `view`, whose listed `parts` hold their solids in place, and lays the
    /// bodies of the parts `prints`. The ones on show stay until those are laid, and a body whose
    /// shape stayed keeps its chosen side.
    pub(super) fn follow(
        &mut self,
        view: &Arc<ProjectView>,
        prints: impl Fn(&Id) -> bool,
        parts: impl FnOnce() -> Result<Vec<(Id, Product)>, ExportError>,
    ) {
        if !std::ptr::eq(self.read.as_ptr(), Arc::as_ptr(view)) {
            match parts() {
                // The landing build asks again.
                Err(ExportError::Building) => self.building = true,
                parts => {
                    self.building = false;
                    self.read = Arc::downgrade(view);
                    self.failed = parts.as_ref().err().map(ToString::to_string);
                    self.laying = None;
                    self.next = Some(self.taken(parts.unwrap_or_default()));
                }
            }
        }
        loop {
            self.land();
            if self.laying.is_some() {
                return;
            }
            let bodies = self.next.as_ref().unwrap_or(&self.bodies);
            let (waiting, shapes): (Vec<_>, Vec<_>) = (bodies.iter().enumerate())
                .filter(|(_, body)| matches!(body.read, Read::Waits) && prints(&body.part))
                .map(|(at, body)| (at, (body.shape.clone(), body.turned)))
                .unzip();
            if waiting.is_empty() {
                if let Some(next) = self.next.take() {
                    self.bodies = next;
                    self.revision = LANDED.fetch_add(1, Ordering::Relaxed);
                }
                return;
            }
            self.laying = Some((waiting, start(shapes)));
        }
    }

    /// Takes the bodies laid meanwhile.
    fn land(&mut self) {
        let Some((waiting, landing)) = &self.laying else {
            return;
        };
        let landed = match landing.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Ok(landed) => landed,
            // It crashed, and would again.
            Err(mpsc::TryRecvError::Disconnected) => vec![None; waiting.len()],
        };
        let bodies = self.next.as_mut().unwrap_or(&mut self.bodies);
        for (at, sides) in waiting.iter().zip(landed) {
            bodies[*at].land(sides);
        }
        self.laying = None;
        self.revision = LANDED.fetch_add(1, Ordering::Relaxed);
    }

    /// The bodies of `parts` with what is known of the ones before them.
    fn taken(&mut self, parts: Vec<(Id, Product)>) -> Vec<Body<Id>> {
        let mut before = (self.next.take()).unwrap_or_else(|| self.bodies.clone());
        let mut bodies = Vec::new();
        for (part, product) in parts {
            for (nth, (location, name, shape)) in product.parts().into_iter().enumerate() {
                let turned = rotation(&location);
                let known = (before.iter()).position(|body| body.part == part && body.nth == nth);
                let known = known.map(|at| before.swap_remove(at));
                let mut body = Body {
                    part: part.clone(),
                    nth,
                    name: name.to_owned(),
                    shape: shape.clone(),
                    turned,
                    read: Read::Waits,
                    chosen: None,
                    before: None,
                };
                let Some(known) = known else {
                    bodies.push(body);
                    continue;
                };
                if known.shape.is_equal(shape) {
                    body.before = known.before;
                    body.chosen = known.chosen;
                    body.read = known.read;
                    if let Read::Lies(sides) = &mut body.read {
                        if known.turned != turned {
                            sides.best = sides.body.best_side(&turned);
                            sides.laid = sides.body.laid(&turned, body.chosen.or(sides.best));
                        }
                    }
                } else {
                    let read = known.sides().map(|sides| Arc::clone(&sides.body));
                    body.before = read.zip(known.chosen).or(known.before);
                }
                bodies.push(body);
            }
        }
        bodies
    }

    /// The bodies of the parts `prints` on the plate.
    fn set(&self, prints: impl Fn(&Id) -> bool) -> Set<'_, Id> {
        let checked = || (self.bodies.iter().enumerate()).filter(|(_, body)| prints(&body.part));
        let bodies: Vec<_> = checked()
            .filter_map(|(at, body)| Some((at, body, body.sides()?)))
            .collect();
        let sizes: Vec<_> = (bodies.iter())
            .map(|(_, _, sides)| sides.laid.size)
            .collect();
        let broken = checked().filter(|(_, body)| matches!(body.read, Read::Broken));
        Set {
            plate: arrange(&sizes, &self.printer()),
            waits: self.next.is_some()
                || checked().any(|(_, body)| matches!(body.read, Read::Waits)),
            broken: broken.map(|(_, body)| body.name.clone()).collect(),
            bodies,
        }
    }

    /// The bodies of the parts `prints`, each where it stands on the plate.
    pub(super) fn plate(
        &self,
        view: &Arc<ProjectView>,
        prints: impl Fn(&Id) -> bool,
    ) -> Result<Product, ExportError> {
        if let Some(e) = &self.failed {
            return Err(ExportError::Remote(e.clone()));
        }
        let set = self.set(prints);
        if !std::ptr::eq(self.read.as_ptr(), Arc::as_ptr(view)) || set.waits {
            return Err(ExportError::Building);
        }
        if set.bodies.is_empty() {
            return Err(ExportError::Empty);
        }
        let placed = set.bodies.iter().zip(&set.plate.places);
        Ok(Product {
            name: "Plate".into(),
            content: Content::Assembly(
                placed
                    .map(|((_, body, sides), place)| {
                        let product = Product {
                            name: body.name.clone(),
                            content: Content::Part(body.shape.clone()),
                        };
                        (sides.laid.location(place), product)
                    })
                    .collect(),
            ),
        })
    }

    pub(super) fn folder(&self) -> &std::path::Path {
        &self.folder
    }

    pub(super) fn slicer(&self) -> Option<&std::path::Path> {
        self.slicer.as_deref()
    }

    /// Whether the file of the parts `prints` can be made, else why not once that is known.
    pub(super) fn ready(&self, prints: impl Fn(&Id) -> bool) -> Result<(), Option<&'static str>> {
        if self.building {
            return Err(Some("The model is still building."));
        }
        let set = self.set(prints);
        if self.failed.is_some() || set.waits {
            return Err(None);
        }
        if set.bodies.is_empty() {
            return Err(Some("None of the checked parts can be printed."));
        }
        Ok(())
    }

    /// What the printer or a slicer may stumble over, the most important first.
    fn warnings(&self, set: &Set<'_, Id>) -> Vec<String> {
        let printer = self.printer();
        let left_out = match set.broken.as_slice() {
            [] => None,
            [name] => Some(format!(
                "{name} can't be meshed, so it is left out of the print."
            )),
            names => Some(format!(
                "{} can't be meshed, so they are left out of the print.",
                crate::documents::and_list(names)
            )),
        };
        let mut large: Vec<String> = left_out.into_iter().collect();
        let mut loose = Vec::new();
        for (_, body, sides) in &set.bodies {
            let name = &body.name;
            if let Some(direction) = printer.too_large(sides.laid.size) {
                let (at, how) = match direction {
                    Direction::Width => (0, "wide"),
                    Direction::Depth => (1, "deep"),
                    Direction::Height => (2, "tall"),
                };
                large.push(format!(
                    "{name} is {} mm {how}, your printer takes {} mm.",
                    millimeters(sides.laid.size[at]),
                    millimeters(printer.along(direction))
                ));
            }
            let footing = body.chosen.and_then(|face| sides.body.footing(face));
            match footing {
                None if sides.best.is_none() => {
                    loose.push(format!("{name} has no flat side to stand on."));
                }
                Some(footing) if !footing.touches => loose.push(format!(
                    "Something on {name} reaches past this face, so the face does not touch \
                     the plate."
                )),
                Some(footing) if !footing.stands => {
                    loose.push(format!("{name} may tip over on this side."));
                }
                _ => {}
            }
        }
        if set.plate.crowded {
            large.push(
                "These parts need more room than one plate has. Check fewer, or move them in \
                 your slicer."
                    .into(),
            );
        }
        large.extend(loose);
        large
    }

    fn picture(&self, set: &Set<'_, Id>, hovered: Option<&Id>) -> Picture {
        let printer = self.printer();
        let bodies = set.bodies.iter().zip(&set.plate.places);
        Picture {
            revision: self.revision,
            printer,
            bodies: bodies
                .map(|((_, body, sides), place)| {
                    let [width, depth, _] = sides.laid.size;
                    let (width, depth) = if place.quarter {
                        (depth, width)
                    } else {
                        (width, depth)
                    };
                    let past =
                        |at: f64, size: f64, room: f64| at < -1e-3 || at + size > room + 1e-3;
                    Standing {
                        body: Arc::clone(&sides.body),
                        location: sides.laid.location(place),
                        beyond: printer.too_large(sides.laid.size).is_some()
                            || past(place.at[0], width, printer.width)
                            || past(place.at[1], depth, printer.depth),
                        highlighted: hovered == Some(&body.part),
                    }
                })
                .collect(),
        }
    }

    /// The picture of the plate with the parts `prints` and what is wrong with them.
    pub(super) fn plate_view<'a, M: Clone + 'a>(
        &self,
        prints: impl Fn(&Id) -> bool,
        hovered: Option<&Id>,
        place: workspace::DialogPlace,
        send: Option<impl Fn(PrintMessage) -> M + Copy + 'a>,
    ) -> iced::Element<'a, M> {
        use iced::widget::{column, container, row, space, stack, text};
        let set = self.set(&prints);
        // The picture's faces count within the bodies that show.
        let shown: Vec<usize> = set.bodies.iter().map(|(at, ..)| *at).collect();
        let send_side = send.filter(|_| self.next.is_none());
        let put_down = send_side
            .map(|send| move |body: usize, face| send(PrintMessage::Face(shown[body], face)));
        let picture = self.picture(&set, hovered);
        let picture = picture.view(picture_height(place), put_down);
        let lays = (set.waits && set.bodies.is_empty()).then(|| {
            let line = text("Laying the parts flat…").size(icara::theme::TEXT_SMALL);
            container(line).center(iced::Length::Fill)
        });
        // Over the picture, which keeps where it is seen from only while it stays.
        let picture =
            container(stack![picture].push(lays))
                .padding(1)
                .style(|_| container::Style {
                    background: Some(icara::theme::PANEL.into()),
                    border: iced::Border {
                        color: icara::theme::OUTLINE,
                        width: 1.0,
                        radius: icara::theme::RADIUS_SM.into(),
                    },
                    ..container::Style::default()
                });
        let (tip, ink) = if self.missed {
            (
                "Click a flat face to put it down.",
                icara::theme::WARNING_INK,
            )
        } else {
            ("Click a face to put it down.", icara::theme::INK)
        };
        let again = self.bodies.iter().any(|body| body.chosen.is_some());
        let head = row![
            text(icara::pointer::tap_word(tip))
                .size(icara::theme::TEXT_SMALL)
                .color(ink),
            space().width(iced::Length::Fill),
        ]
        .push(again.then(|| {
            let lay = send_side.map(|send| send(PrintMessage::LayFlat));
            icara::link_button("Lay flat", lay)
        }))
        .align_y(iced::Alignment::Center)
        .height(icara::density::height(24.0));
        let mut warnings = self.warnings(&set);
        if warnings.len() > NAMED_WARNINGS {
            let more = warnings.len() - (NAMED_WARNINGS - 1);
            warnings.truncate(NAMED_WARNINGS - 1);
            warnings.push(format!("{more} more warnings about these parts."));
        }
        let lines = (self.failed.iter())
            .map(icara::StatusLine::error)
            .chain(warnings.into_iter().map(icara::StatusLine::warning));
        column![head, picture]
            .push(icara::status_block(lines))
            .spacing(4)
            .into()
    }

    /// The printer's size with the common ones, and on the desktop the slicer.
    pub(super) fn settings_view<'a, M: Clone + 'a>(
        &self,
        send: Option<impl Fn(PrintMessage) -> M + Copy + 'a>,
    ) -> iced::widget::Column<'a, M> {
        use iced::widget::{column, row, space, text};
        let caption = |label| text(label).size(icara::theme::TEXT_SMALL);
        let head = row![
            caption("Printer"),
            space().width(iced::Length::Fill),
            icara::menu_button(
                "Common sizes",
                send.map(|send| send(PrintMessage::CommonSizes(!self.common_sizes)))
            )
        ]
        .align_y(iced::Alignment::Center);
        let mut printer = column![head].spacing(2);
        if self.common_sizes {
            for ([width, depth, height], printers) in COMMON {
                let size = Printer {
                    width,
                    depth,
                    height,
                };
                printer = printer.push(icara::link_button(
                    format!("{width} x {depth} x {height} mm, {printers}"),
                    send.map(|send| send(PrintMessage::Printer(size))),
                ));
            }
        }
        for (direction, label) in DIRECTIONS {
            let typing = (self.typing.as_ref()).filter(|(typed, _)| *typed == direction);
            let value = typing.map_or_else(
                || millimeters(self.printer.along(direction)),
                |(_, text)| text.clone(),
            );
            let mut field = icara::value_field(label, value, "mm")
                .invalid(typing.is_some() && self.typed().is_none());
            if let Some(send) = send {
                field = field
                    .on_input(move |text| send(PrintMessage::Type(direction, text)))
                    .on_submit(send(PrintMessage::Typed))
                    .on_blur(send(PrintMessage::Typed));
            }
            printer = printer.push(field);
        }
        let rows = column![printer].spacing(8);
        #[cfg(not(target_arch = "wasm32"))]
        let rows = {
            let slicer = self.slicer.as_deref().map(super::slicer::name);
            let forget = slicer
                .is_some()
                .then(|| icara::link_button("Forget", send.map(|s| s(PrintMessage::Slicer(None)))));
            let name = slicer.unwrap_or_else(|| "The system's program".into());
            rows.push(icara::caption(
                "Slicer",
                row![iced::widget::container(icara::ellipsized(
                    name,
                    icara::theme::TEXT_BODY,
                    f32::INFINITY
                ))
                .width(iced::Length::Fill)
                .clip(true),]
                .push(forget)
                .push(icara::link_button(
                    "Choose…",
                    send.map(|send| send(PrintMessage::ChooseSlicer)),
                ))
                .align_y(iced::Alignment::Center),
            ))
        };
        rows
    }

    /// The message of `msg printface:<body>:<face>` and the other debug commands of the dialog.
    #[cfg(debug_driver)]
    pub(super) fn debug_message(head: &str, arg: &str) -> Option<PrintMessage> {
        let direction = |label: &str| {
            let mut found = DIRECTIONS.into_iter();
            found.find(|(_, name)| name.eq_ignore_ascii_case(label))
        };
        let path = || (!arg.is_empty()).then(|| arg.into());
        Some(match head {
            "printface" => {
                let (body, face) = arg.split_once(':')?;
                PrintMessage::Face(body.parse().ok()?, face.parse().ok()?)
            }
            "printflat" => PrintMessage::LayFlat,
            "printbreak" => PrintMessage::Break(arg.parse().ok()?),
            "printsize" => {
                let (label, text) = arg.split_once(':')?;
                PrintMessage::Type(direction(label)?.0, text.into())
            }
            "printtyped" => PrintMessage::Typed,
            "printsizes" => PrintMessage::CommonSizes(arg != "hide"),
            "printslicer" => PrintMessage::Slicer(path()),
            "printsystem" => PrintMessage::System(path()),
            _ => return None,
        })
    }

    /// What the debug driver's `dump` says of the plate with the parts `prints`.
    #[cfg(debug_driver)]
    pub(super) fn debug_lines(&self, prints: impl Fn(&Id) -> bool) -> Vec<String> {
        let printer = self.printer();
        let mut lines = vec![format!(
            "debug dump print: printer={} x {} x {} slicer={:?}",
            millimeters(printer.width),
            millimeters(printer.depth),
            millimeters(printer.height),
            self.slicer
        )];
        let set = self.set(prints);
        if set.waits {
            lines.push("debug dump print: laying".into());
        }
        for ((_, body, sides), place) in set.bodies.iter().zip(&set.plate.places) {
            let flat =
                (0..).take_while(|face| *face <= sides.body.faces.last().copied().unwrap_or(0));
            lines.push(format!(
                "debug dump print body: {:?} down={:?} chosen={} size={} at={} quarter={} \
                 flat={:?}",
                body.name,
                body.chosen.or(sides.best),
                body.chosen.is_some(),
                sides.laid.size.map(millimeters).join(" x "),
                place.at.map(millimeters).join(", "),
                place.quarter,
                flat.filter(|face| sides.body.is_flat(*face))
                    .collect::<Vec<usize>>(),
            ));
        }
        lines.extend(
            (self.warnings(&set).into_iter())
                .map(|warning| format!("debug dump print warning: {warning}")),
        );
        lines
    }
}
