//! The Print dialog: the bodies on the plate, the side each lies on, the printer and the slicer.

use super::dialog::{hint_row, List};
use super::picture::{Picture, Standing};
use super::ExportError;
use crate::ui::library::{self, PrintSettings};
use model_io::interlock::{held, Snap, WORK};
use model_io::print::{arrange, Direction, Laid, Plate, Printable, Printer};
use modeling_module::persistent_data::Snapped;
use nalgebra::Matrix3;
use occara::shape::Shape;
use occara::step::{compose, Content, Location, Product, IDENTITY};
use project::ProjectView;
use std::collections::HashMap;
#[cfg(debug_driver)]
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Weak};

/// The sizes a printer can have, in millimetres.
const SIZES: std::ops::RangeInclusive<f64> = 10.0..=2000.0;

/// A common size of printers.
struct Common {
    size: Printer,
    label: &'static str,
    /// Printers that have it.
    printers: &'static str,
}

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
    common([180.0; 3], "180 x 180 x 180 mm", "Bambu Lab A1 mini"),
    common(
        [220.0, 220.0, 250.0],
        "220 x 220 x 250 mm",
        "Creality Ender-3 V3",
    ),
    common([250.0, 210.0, 220.0], "250 x 210 x 220 mm", "Prusa MK4"),
    common(
        [250.0, 220.0, 270.0],
        "250 x 220 x 270 mm",
        "Prusa CORE One",
    ),
    common([256.0; 3], "256 x 256 x 256 mm", "Bambu Lab A1, P1, X1"),
    common([300.0; 3], "300 x 300 x 300 mm", "Creality K1 Max"),
];

/// The directions of a printer in the order its fields show.
const DIRECTIONS: [(Direction, &str); 3] = [
    (Direction::Width, "Width"),
    (Direction::Depth, "Depth"),
    (Direction::Height, "Height"),
];

/// Height of the picture of the plate, leaving a finger room to scroll beside it in a side sheet
/// and a bottom sheet room for the rows below it.
const fn picture_height(place: workspace::DialogPlace) -> f32 {
    match place {
        workspace::DialogPlace::Float { .. } => 230.0,
        workspace::DialogPlace::Side { .. } => 140.0,
        _ => 150.0,
    }
}

/// Most warnings the dialog lists before it counts the rest.
const NAMED_WARNINGS: usize = 3;
/// Most pieces with a line of their own, past that one line speaks for all.
const NAMED_PIECES: usize = 3;

/// How much of the open dialogs is being looked at, or waits for its dialog to take it.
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
    /// Lays these bodies, which hold each other, side by side, or again as one.
    LayApart(Vec<usize>, bool),
    /// Has the kernel make no triangles of this body, like a broken one.
    #[cfg(debug_driver)]
    Break(usize),
    /// The field of a direction holds this text.
    Type(Direction, String),
    /// Enter in a field, or it lost the focus.
    Typed,
    /// Has the printer a size of its own, typed in.
    OtherSize,
    Printer(Printer),
    /// Asks for a program.
    ChooseSlicer,
    /// Opens files in this program, `None` in the system's.
    Slicer(Option<PathBuf>),
    /// Has this program stand in for the system's, `None` for a system without one.
    #[cfg(debug_driver)]
    System(Option<PathBuf>),
}

/// The parts Print lists, with their solids.
#[derive(Debug, Clone)]
pub struct Solids<Id> {
    pub parts: Vec<(Id, Product)>,
    /// Whether they are the bodies of one part, which may hold each other. Placed parts never do.
    pub one_part: bool,
    /// Bodies that snap together, so they come apart although no straight pull does it.
    pub snapped: Vec<Snapped>,
}

impl<Id> Default for Solids<Id> {
    fn default() -> Self {
        Self {
            parts: Vec::new(),
            one_part: true,
            snapped: Vec::new(),
        }
    }
}

/// What was read of a body's shape for laying it.
#[derive(Debug, Clone)]
struct Sides {
    body: Arc<Printable>,
    /// The side it lies on by itself, `None` when it can stand on none.
    best: Option<usize>,
    laid: Laid,
}

impl Sides {
    fn of(body: Arc<Printable>, turned: &Matrix3<f64>) -> Self {
        let best = body.best_side(turned);
        let laid = body.laid(turned, best);
        Self { body, best, laid }
    }
}

/// What was read of each shape, `None` of one the kernel makes no triangles of.
type Landed = Vec<Option<Sides>>;

/// Bodies that lie as one, since none comes out of the others.
#[derive(Debug, Clone)]
struct Piece {
    /// Which of all bodies, in order.
    bodies: Vec<usize>,
    /// Of all of them, their faces one body after the other.
    sides: Sides,
}

impl Piece {
    /// The face put down last among those of the piece.
    fn chosen<Id>(&self, bodies: &[Body<Id>]) -> Option<usize> {
        let mut before = 0;
        let mut last: Option<Chosen> = None;
        for body in self.bodies.iter().map(|at| &bodies[*at]) {
            if let Some(Chosen { face, click }) = body.chosen {
                if last.is_none_or(|last| click > last.click) {
                    let face = before + face;
                    last = Some(Chosen { face, click });
                }
            }
            before += body.sides().map_or(0, |sides| sides.body.face_count());
        }
        last.map(|chosen| chosen.face)
    }

    /// Whether the user laid its bodies side by side.
    fn apart<Id>(&self, bodies: &[Body<Id>]) -> bool {
        let choices = self.bodies.iter().map(|at| bodies[*at].apart);
        choices.max().flatten().is_some_and(|(_, apart)| apart)
    }

    fn lay<Id>(&mut self, bodies: &[Body<Id>]) {
        let turned = &bodies[self.bodies[0]].turned;
        let face = self.chosen(bodies).or(self.sides.best);
        self.sides.laid = self.sides.body.laid(turned, face);
    }
}

/// The bodies of one part looked at together, and which of them lie as one.
#[derive(Debug, Clone)]
struct Together {
    among: Vec<usize>,
    pieces: Vec<Piece>,
    /// Others of them may hold each other, which took too long to tell.
    unchecked: bool,
}

/// The bodies of a document.
#[derive(Debug, Clone)]
struct Parts<Id> {
    bodies: Vec<Body<Id>>,
    snapped: Vec<Snapped>,
    together: Vec<Together>,
}

impl<Id> Default for Parts<Id> {
    fn default() -> Self {
        Self {
            bodies: Vec::new(),
            snapped: Vec::new(),
            together: Vec::new(),
        }
    }
}

impl<Id> Parts<Id> {
    /// The bodies of the parts `prints` that may hold each other, part by part.
    fn among(&self, prints: impl Fn(&Id) -> bool) -> Vec<Vec<usize>> {
        let mut among: Vec<(usize, Vec<usize>)> = Vec::new();
        for (at, body) in self.bodies.iter().enumerate() {
            if body.sides().is_none() || !prints(&body.part) {
                continue;
            }
            match among.last_mut() {
                Some((of, bodies)) if *of == body.of => bodies.push(at),
                _ => among.push((body.of, vec![at])),
            }
        }
        (among.into_iter().map(|(_, bodies)| bodies))
            .filter(|bodies| bodies.len() > 1)
            .collect()
    }

    fn known(&self, among: &[usize]) -> Option<&Together> {
        self.together.iter().find(|known| known.among == among)
    }

    /// Puts the chosen sides of the bodies `at` down, or the ones found for them.
    fn lay(&mut self, at: &[usize]) {
        for body in at {
            let body = &mut self.bodies[*body];
            if let Read::Lies(sides) = &mut body.read {
                let face = body.chosen.map(|chosen| chosen.face).or(sides.best);
                sides.laid = sides.body.laid(&body.turned, face);
            }
        }
        for piece in self.together.iter_mut().flat_map(|known| &mut known.pieces) {
            if piece.bodies.iter().any(|body| at.contains(body)) {
                piece.lay(&self.bodies);
            }
        }
    }
}

/// A face the user put down.
#[derive(Debug, Clone, Copy)]
struct Chosen {
    face: usize,
    /// Counts the clicks, the last one tells for bodies that lie as one.
    click: usize,
}

/// What the user chose for a body.
#[derive(Debug, Clone)]
struct Before {
    body: Arc<Printable>,
    chosen: Option<Chosen>,
    apart: Option<(usize, bool)>,
}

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
    /// Tells the bodies modeled as one part from the ones of others.
    of: usize,
    /// The placed part it is one of several bodies of.
    instance: Option<String>,
    name: String,
    shape: Shape,
    /// How the document turns it.
    turned: Matrix3<f64>,
    read: Read,
    chosen: Option<Chosen>,
    /// The number of the click that laid it beside the bodies that hold it, or as one with them,
    /// and whether beside. The last one tells for bodies that hold each other.
    apart: Option<(usize, bool)>,
    /// What it was before the model was built again.
    before: Option<Before>,
}

impl<Id> Body<Id> {
    const fn sides(&self) -> Option<&Sides> {
        match &self.read {
            Read::Lies(sides) => Some(sides),
            Read::Waits | Read::Broken => None,
        }
    }

    /// Takes what was read of its shape. A shape built again the same way keeps what was chosen.
    fn land(&mut self, sides: Option<Sides>) {
        let Some(sides) = sides else {
            self.read = Read::Broken;
            return;
        };
        let kept = self.before.take().filter(|before| {
            before.body.triangles == sides.body.triangles
                && before.body.faces == sides.body.faces
                && before.body.vertices == sides.body.vertices
        });
        self.apart = kept.as_ref().and_then(|before| before.apart);
        self.chosen = kept.and_then(|before| before.chosen);
        let laid = self
            .chosen
            .map(|chosen| sides.body.laid(&self.turned, Some(chosen.face)));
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
    /// The program chosen last and its name, listed until the dialog closes.
    #[cfg(not(target_arch = "wasm32"))]
    listed_slicer: Option<(PathBuf, String)>,
    /// The field typed into and its text, until it loses the focus.
    typing: Option<(Direction, String)>,
    /// The printer's size is typed in, also while it equals a common one.
    other_size: bool,
    shown: Parts<Id>,
    /// The bodies of a changed document, until the checked ones are laid and take the place of the
    /// ones on show.
    next: Option<Parts<Id>>,
    /// The document the bodies are read from, none before its model is built.
    read: Weak<ProjectView>,
    /// The document changed and its model is not built yet, so the bodies are the ones before.
    building: bool,
    /// Tells the bodies on show from any shown before, also where memory is used again.
    revision: usize,
    /// What is being looked at, of the next bodies when there are any.
    laying: Option<Laying>,
    /// Why the bodies can't be shown.
    failed: Option<String>,
    /// The last click hit a curved face.
    missed: bool,
    /// How many choices were made for bodies.
    clicks: usize,
    /// Where the file goes, in the project's folder.
    folder: PathBuf,
}

/// Work in the background.
#[derive(Debug)]
enum Laying {
    /// Reads these bodies.
    Read(Vec<usize>, Landing<Landed>),
    /// Finds which of these bodies lie as one, part by part.
    Together(Vec<Vec<usize>>, Landing<Vec<(Vec<Piece>, bool)>>),
}

/// Where what was looked at lands, counted in [`LAYING`] until it is taken or its dialog closes.
#[derive(Debug)]
struct Landing<T>(mpsc::Receiver<T>);

impl<T> Landing<T> {
    fn new() -> (mpsc::Sender<T>, Self) {
        LAYING.fetch_add(1, Ordering::SeqCst);
        let (send, landing) = mpsc::channel();
        (send, Self(landing))
    }
}

impl<T> Drop for Landing<T> {
    fn drop(&mut self) {
        LAYING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A body, or several as one, where it lies.
struct Lying<'a, Id> {
    name: String,
    /// Each with its place among all bodies.
    bodies: Vec<(usize, &'a Body<Id>)>,
    sides: &'a Sides,
    /// The face the user put down, among those of `sides`.
    chosen: Option<usize>,
}

/// What `piece` of `bodies` is called, like an object of an exported 3MF file.
fn piece_name<Id>(piece: &Piece, bodies: &[Body<Id>]) -> String {
    let first = &bodies[piece.bodies[0]];
    let names = piece.bodies.iter().map(|at| bodies[*at].name.as_str());
    let names = super::objects::named_after(&names.collect::<Vec<_>>());
    let whole = bodies.iter().filter(|body| body.of == first.of).count() == piece.bodies.len();
    match &first.instance {
        None => names,
        Some(instance) if whole => instance.clone(),
        Some(instance) => format!("{instance}, {names}"),
    }
}

/// Bodies that hold each other, which the user can lay apart.
struct Holding<'a> {
    name: String,
    bodies: &'a [usize],
    apart: bool,
}

/// What is checked and where it lies.
struct Set<'a, Id> {
    /// What prints.
    lying: Vec<Lying<'a, Id>>,
    holding: Vec<Holding<'a>>,
    /// The placed parts with bodies nobody knows to hold each other or not, `None` for the part
    /// on screen.
    unchecked: Vec<Option<&'a str>>,
    plate: Plate,
    /// Some are still being laid.
    waits: bool,
    /// The names of the ones that can't print.
    broken: Vec<String>,
}

/// The program at `slicer` with its name.
#[cfg(not(target_arch = "wasm32"))]
fn named(slicer: PathBuf) -> (PathBuf, String) {
    let name = super::slicer::name(&slicer);
    (slicer, name)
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

/// A part where it is placed, with the names and shapes of its bodies.
struct Modeled<'a> {
    location: Location,
    name: &'a str,
    bodies: Vec<(&'a str, &'a Shape)>,
}

/// The parts in `product`, which lies at `at`.
fn modeled<'a>(product: &'a Product, at: &Location) -> Vec<Modeled<'a>> {
    match &product.content {
        Content::Part(shape, _) => vec![Modeled {
            location: *at,
            name: &product.name,
            bodies: vec![(&product.name, shape)],
        }],
        Content::Bodies { placed, bodies } => {
            let bodies = bodies.iter().flat_map(Product::parts);
            vec![Modeled {
                location: placed.map_or(*at, |placed| compose(at, &placed)),
                name: &product.name,
                bodies: bodies.map(|(_, name, shape, _)| (name, shape)).collect(),
            }]
        }
        Content::Assembly(components) => components
            .iter()
            .flat_map(|(inner, component)| modeled(component, &compose(at, inner)))
            .collect(),
    }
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
            Some(Sides::of(body, turned))
        })
        .collect()
}

/// Bodies of one part.
struct Asked {
    /// Each with its place among all.
    among: Vec<(usize, Arc<Printable>)>,
    /// The ones that snap together, by index into `among`.
    snapped: Vec<Snap>,
    /// How the document turns them.
    turned: Matrix3<f64>,
}

/// The bodies of a part that hold each other with their faces as one, and whether some could not
/// be checked.
type Found = (Vec<(Vec<usize>, Arc<Printable>)>, bool);

/// The pieces of the bodies of each part and whether some could not be checked, looked for once
/// however many placed parts share them.
fn pieces(parts: &[Asked]) -> Vec<(Vec<Piece>, bool)> {
    let mut known: HashMap<Vec<*const Printable>, Found> = HashMap::new();
    parts
        .iter()
        .map(|asked| {
            let among = &asked.among;
            let same = among.iter().map(|(_, body)| Arc::as_ptr(body)).collect();
            let (found, unchecked) = known.entry(same).or_insert_with(|| {
                let bodies: Vec<&Printable> = among.iter().map(|(_, body)| body.as_ref()).collect();
                let held = held(&bodies, &asked.snapped, WORK);
                let joined = held.pieces.into_iter().map(|piece| {
                    let whole: Vec<_> = piece.iter().map(|at| bodies[*at]).collect();
                    (piece, Arc::new(Printable::joined(&whole)))
                });
                (joined.collect(), held.unchecked)
            });
            let pieces = found.iter().map(|(piece, whole)| Piece {
                bodies: piece.iter().map(|at| among[*at].0).collect(),
                sides: Sides::of(Arc::clone(whole), &asked.turned),
            });
            (pieces.collect(), *unchecked)
        })
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn start<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Landing<T> {
    struct Wakes;
    impl Drop for Wakes {
        fn drop(&mut self) {
            crate::background::wake();
        }
    }
    let (send, landing) = Landing::new();
    crate::background::spawn_kernel_work(move || {
        // Dropped after the sender, so what crashed is seen as well.
        let _wakes = Wakes;
        let send = send;
        // Nobody waits once the dialog closed.
        let _ = send.send(work());
    });
    landing
}

/// Here, since a page has no threads and the triangles are already made for the view.
#[cfg(target_arch = "wasm32")]
fn start<T>(work: impl FnOnce() -> T) -> Landing<T> {
    let (send, landing) = Landing::new();
    let _ = send.send(work());
    landing
}

impl<Id: Clone + PartialEq> Print<Id> {
    /// The dialog of a document whose project lies in `project`, with the user's settings.
    pub(super) fn new(project: &std::path::Path) -> Self {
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
            shown: Parts::default(),
            next: None,
            read: Weak::new(),
            building: false,
            revision: 0,
            laying: None,
            failed: None,
            missed: false,
            clicks: 0,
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
            PrintMessage::Face(..) | PrintMessage::LayFlat | PrintMessage::LayApart(..)
                if self.next.is_some() => {}
            PrintMessage::Face(body, face) => {
                let sides = self.shown.bodies.get(body)?.sides()?;
                self.missed = !sides.body.is_flat(face);
                if !self.missed {
                    self.clicks += 1;
                    let click = self.clicks;
                    self.shown.bodies[body].chosen = Some(Chosen { face, click });
                    self.shown.lay(&[body]);
                }
            }
            PrintMessage::LayFlat => {
                let bodies = self.shown.bodies.iter_mut().enumerate();
                let chosen: Vec<_> = bodies
                    .filter_map(|(at, body)| body.chosen.take().map(|_| at))
                    .collect();
                self.shown.lay(&chosen);
            }
            PrintMessage::LayApart(bodies, apart) => {
                self.clicks += 1;
                for body in bodies {
                    if let Some(body) = self.shown.bodies.get_mut(body) {
                        body.apart = Some((self.clicks, apart));
                    }
                }
            }
            #[cfg(debug_driver)]
            PrintMessage::Break(body) => {
                let body = self.shown.bodies.get_mut(body)?;
                body.shape = occara::shape::Compound::builder().build();
                body.read = Read::Waits;
            }
            PrintMessage::Type(direction, text) => {
                let other = matches!(&self.typing, Some((typed, _)) if *typed != direction);
                let error = other.then(|| self.commit_size()).flatten();
                self.typing = Some((direction, text));
                self.other_size = true;
                return error;
            }
            PrintMessage::Typed => return self.commit_size(),
            PrintMessage::OtherSize => self.other_size = true,
            PrintMessage::Printer(printer) => {
                self.typing = None;
                self.other_size = false;
                self.printer = printer;
                return self.keep_settings();
            }
            #[cfg(not(target_arch = "wasm32"))]
            PrintMessage::ChooseSlicer => {
                let slicer = super::slicer::choose()?;
                return self.update(PrintMessage::Slicer(Some(slicer)));
            }
            #[cfg(target_arch = "wasm32")]
            PrintMessage::ChooseSlicer => {}
            #[cfg(debug_driver)]
            PrintMessage::System(program) => super::slicer::stand_in(program),
            PrintMessage::Slicer(slicer) => {
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(slicer) = &slicer {
                    self.listed_slicer = Some(named(slicer.clone()));
                }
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
        parts: impl FnOnce() -> Result<Solids<Id>, ExportError>,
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
            let parts = self.next.as_ref().unwrap_or(&self.shown);
            let bodies = &parts.bodies;
            let (waiting, shapes): (Vec<_>, Vec<_>) = (bodies.iter().enumerate())
                .filter(|(_, body)| matches!(body.read, Read::Waits) && prints(&body.part))
                .map(|(at, body)| (at, (body.shape.clone(), body.turned)))
                .unzip();
            if !waiting.is_empty() {
                self.laying = Some(Laying::Read(waiting, start(move || lay(&shapes))));
                continue;
            }
            let mut asked = parts.among(&prints);
            asked.retain(|among| parts.known(among).is_none());
            if !asked.is_empty() {
                let work: Vec<Asked> = (asked.iter())
                    .map(|among| {
                        let read = among.iter().filter_map(|&at| {
                            let sides = bodies[at].sides()?;
                            Some((at, Arc::clone(&sides.body)))
                        });
                        let read: Vec<_> = read.collect();
                        let find = |shape: &Shape| {
                            (read.iter()).position(|(at, _)| bodies[*at].shape.is_same(shape))
                        };
                        let snapped = parts.snapped.iter();
                        let snapped = snapped.filter_map(|snap| {
                            let [lid, boxed] = &snap.bodies;
                            Some(Snap {
                                bodies: [find(lid)?, find(boxed)?],
                                faces: snap.faces.clone(),
                            })
                        });
                        Asked {
                            snapped: snapped.collect(),
                            among: read,
                            turned: bodies[among[0]].turned,
                        }
                    })
                    .collect();
                let found = start(move || pieces(&work));
                self.laying = Some(Laying::Together(asked, found));
                continue;
            }
            if let Some(next) = self.next.take() {
                self.shown = next;
                self.revision = LANDED.fetch_add(1, Ordering::Relaxed);
            }
            return;
        }
    }

    /// Takes the bodies laid meanwhile.
    fn land(&mut self) {
        // A crashed one would crash again.
        let crashed = mpsc::TryRecvError::Disconnected;
        let parts = self.next.as_mut().unwrap_or(&mut self.shown);
        match &self.laying {
            None => return,
            Some(Laying::Read(waiting, landing)) => {
                let landed = match landing.0.try_recv() {
                    Ok(landed) => landed,
                    Err(e) if e == crashed => vec![None; waiting.len()],
                    Err(_) => return,
                };
                for (at, sides) in waiting.iter().zip(landed) {
                    parts.bodies[*at].land(sides);
                }
            }
            Some(Laying::Together(asked, landing)) => {
                let landed = match landing.0.try_recv() {
                    Ok(landed) => landed,
                    Err(e) if e == crashed => vec![(Vec::new(), true); asked.len()],
                    Err(_) => return,
                };
                for (among, (mut pieces, unchecked)) in asked.iter().cloned().zip(landed) {
                    for piece in &mut pieces {
                        piece.lay(&parts.bodies);
                    }
                    parts.together.push(Together {
                        among,
                        pieces,
                        unchecked,
                    });
                }
            }
        }
        self.laying = None;
        self.revision = LANDED.fetch_add(1, Ordering::Relaxed);
    }

    /// The bodies of `parts` with what is known of the ones before them.
    fn taken(&mut self, parts: Solids<Id>) -> Parts<Id> {
        let mut before = (self.next.take())
            .unwrap_or_else(|| self.shown.clone())
            .bodies;
        let mut bodies = Vec::new();
        let mut of = 0;
        let Solids {
            parts,
            one_part,
            snapped,
        } = parts;
        for (part, product) in parts {
            let modeled = modeled(&product, &IDENTITY);
            let solids = modeled.iter().flat_map(|modeled| {
                of += usize::from(!one_part);
                let instance = (modeled.bodies.len() > 1).then_some(modeled.name);
                let bodies = modeled.bodies.iter();
                bodies.map(move |(name, shape)| (of, instance, &modeled.location, *name, *shape))
            });
            for (nth, (of, instance, location, name, shape)) in solids.enumerate() {
                let turned = rotation(location);
                let known = (before.iter()).position(|body| body.part == part && body.nth == nth);
                let known = known.map(|at| before.swap_remove(at));
                let mut body = Body {
                    part: part.clone(),
                    nth,
                    of,
                    instance: instance.map(ToOwned::to_owned),
                    name: name.to_owned(),
                    shape: shape.clone(),
                    turned,
                    read: Read::Waits,
                    chosen: None,
                    apart: None,
                    before: None,
                };
                let Some(known) = known else {
                    bodies.push(body);
                    continue;
                };
                if known.shape.is_equal(shape) {
                    body.before = known.before;
                    body.chosen = known.chosen;
                    body.apart = known.apart;
                    body.read = known.read;
                    if let Read::Lies(sides) = &mut body.read {
                        if known.turned != turned {
                            sides.best = sides.body.best_side(&turned);
                            sides.laid = {
                                let face = body.chosen.map(|chosen| chosen.face);
                                sides.body.laid(&turned, face.or(sides.best))
                            };
                        }
                    }
                } else {
                    let read = known.sides().map(|sides| Before {
                        body: Arc::clone(&sides.body),
                        chosen: known.chosen,
                        apart: known.apart,
                    });
                    body.before = read.or(known.before);
                }
                bodies.push(body);
            }
        }
        Parts {
            bodies,
            snapped,
            together: Vec::new(),
        }
    }

    /// The bodies of the parts `prints` on the plate.
    fn set(&self, prints: impl Fn(&Id) -> bool) -> Set<'_, Id> {
        let Parts {
            bodies, together, ..
        } = &self.shown;
        let checked = || (bodies.iter().enumerate()).filter(|(_, body)| prints(&body.part));
        let mut pieces: Vec<&Piece> = Vec::new();
        let mut holding = Vec::new();
        let mut unchecked = Vec::new();
        let mut waits = self.next.is_some();
        for among in self.shown.among(&prints) {
            let known = self.shown.known(&among);
            waits |= known.is_none();
            // Until it is known what lies together now, what did before.
            let known = known.or_else(|| {
                let mut before = together.iter().rev();
                before.find(|known| bodies[known.among[0]].of == bodies[among[0]].of)
            });
            for piece in known.iter().flat_map(|known| &known.pieces) {
                if !piece.bodies.iter().all(|at| among.contains(at)) {
                    continue;
                }
                let apart = piece.apart(bodies);
                holding.push(Holding {
                    name: piece_name(piece, bodies),
                    bodies: &piece.bodies,
                    apart,
                });
                if !apart {
                    pieces.push(piece);
                }
            }
            if known.is_some_and(|known| known.unchecked) {
                unchecked.push(bodies[among[0]].instance.as_deref());
            }
        }
        let lying: Vec<_> = checked()
            .filter_map(|(at, body)| {
                let alone = || {
                    Some(Lying {
                        name: body.name.clone(),
                        bodies: vec![(at, body)],
                        sides: body.sides()?,
                        chosen: body.chosen.map(|chosen| chosen.face),
                    })
                };
                let Some(piece) = pieces.iter().find(|piece| piece.bodies.contains(&at)) else {
                    return alone();
                };
                (piece.bodies[0] == at).then(|| Lying {
                    name: piece_name(piece, bodies),
                    bodies: piece.bodies.iter().map(|&at| (at, &bodies[at])).collect(),
                    sides: &piece.sides,
                    chosen: piece.chosen(bodies),
                })
            })
            .collect();
        let sizes: Vec<_> = lying.iter().map(|lying| lying.sides.laid.size).collect();
        let broken = checked().filter(|(_, body)| matches!(body.read, Read::Broken));
        Set {
            plate: arrange(&sizes, &self.printer()),
            waits: waits || checked().any(|(_, body)| matches!(body.read, Read::Waits)),
            broken: broken.map(|(_, body)| body.name.clone()).collect(),
            lying,
            holding,
            unchecked,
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
        if set.lying.is_empty() {
            return Err(ExportError::Empty);
        }
        let placed = set.lying.iter().zip(&set.plate.places);
        Ok(Product {
            name: "Plate".into(),
            content: Content::Assembly(
                placed
                    .map(|(lying, place)| {
                        let mut bodies: Vec<_> = (lying.bodies.iter())
                            .map(|(_, body)| Product {
                                name: body.name.clone(),
                                content: Content::Part(body.shape.clone(), None),
                            })
                            .collect();
                        let product = match bodies.len() {
                            1 => bodies.remove(0),
                            _ => Product {
                                name: lying.name.clone(),
                                content: Content::Bodies {
                                    placed: None,
                                    bodies,
                                },
                            },
                        };
                        (lying.sides.laid.location(place), product)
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
        if set.lying.is_empty() {
            return Err(Some("None of the picked parts can be printed."));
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
        for lying in &set.lying {
            let (name, sides) = (&lying.name, lying.sides);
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
            let footing = lying.chosen.and_then(|face| sides.body.footing(face));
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
                "These parts need more room than one plate has. Pick fewer, or move them in \
                 your slicer."
                    .into(),
            );
        }
        large.extend(set.unchecked.iter().map(|part| {
            let bodies = part.map_or_else(|| "parts".into(), |name| format!("bodies of {name}"));
            format!("Some {bodies} could not be checked for holding each other, so they lie apart.")
        }));
        large.extend(loose);
        large
    }

    /// What the dialog says of bodies that hold each other, with the bodies its button lays apart,
    /// or together again.
    fn held_lines(set: &Set<'_, Id>) -> Vec<(String, Vec<usize>, bool)> {
        let said = |apart| if apart { "Laid apart" } else { "Kept together" };
        if set.holding.len() <= NAMED_PIECES {
            let pieces = set.holding.iter();
            return pieces
                .map(|piece| {
                    let line = format!("{}: {}", said(piece.apart), piece.name);
                    (line, piece.bodies.to_vec(), !piece.apart)
                })
                .collect();
        }
        [false, true]
            .into_iter()
            .filter_map(|apart| {
                let pieces = || set.holding.iter().filter(|piece| piece.apart == apart);
                let bodies: Vec<_> = pieces().flat_map(|piece| piece.bodies).copied().collect();
                let count = match pieces().count() {
                    0 => return None,
                    1 => "1 piece".into(),
                    count => format!("{count} pieces"),
                };
                Some((format!("{}: {count}", said(apart)), bodies, !apart))
            })
            .collect()
    }

    fn picture(&self, set: &Set<'_, Id>) -> Picture {
        let printer = self.printer();
        let lying = set.lying.iter().zip(&set.plate.places);
        Picture {
            revision: self.revision,
            printer,
            bodies: lying
                .flat_map(|(lying, place)| {
                    let sides = lying.sides;
                    let [width, depth, _] = sides.laid.size;
                    let (width, depth) = if place.quarter {
                        (depth, width)
                    } else {
                        (width, depth)
                    };
                    let past =
                        |at: f64, size: f64, room: f64| at < -1e-3 || at + size > room + 1e-3;
                    let beyond = printer.too_large(sides.laid.size).is_some()
                        || past(place.at[0], width, printer.width)
                        || past(place.at[1], depth, printer.depth);
                    let location = sides.laid.location(place);
                    lying.bodies.iter().filter_map(move |(_, body)| {
                        Some(Standing {
                            body: Arc::clone(&body.sides()?.body),
                            location,
                            beyond,
                        })
                    })
                })
                .collect(),
        }
    }

    /// The picture of the plate with the parts `prints` and what is wrong with them.
    pub(super) fn plate_view<'a, M: Clone + 'a>(
        &self,
        prints: impl Fn(&Id) -> bool,
        place: workspace::DialogPlace,
        send: Option<impl Fn(PrintMessage) -> M + Copy + 'a>,
    ) -> iced::Element<'a, M> {
        use iced::widget::{column, container, row, space, stack, text};
        let set = self.set(&prints);
        // The picture's faces count within the bodies that show.
        let bodies = set.lying.iter().flat_map(|lying| &lying.bodies);
        let shown: Vec<usize> = bodies.map(|(at, _)| *at).collect();
        let send_side = send.filter(|_| self.next.is_none());
        let put_down = send_side
            .map(|send| move |body: usize, face| send(PrintMessage::Face(shown[body], face)));
        let picture = self.picture(&set);
        let picture = picture.view(picture_height(place), put_down);
        let lays = (set.waits && set.lying.is_empty()).then(|| {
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
                "Click a flat face to lay the part on it",
                icara::theme::WARNING_INK,
            )
        } else {
            (
                "Click a face to lay the part on it",
                icara::theme::DIMMED_INK,
            )
        };
        let again = self.shown.bodies.iter().any(|body| body.chosen.is_some());
        let again = again.then(|| {
            let lay = send_side.map(|send| send(PrintMessage::LayFlat));
            icara::link_button("Lay flat", lay)
        });
        let mut warnings = self.warnings(&set);
        if warnings.len() > NAMED_WARNINGS {
            let more = warnings.len() - (NAMED_WARNINGS - 1);
            warnings.truncate(NAMED_WARNINGS - 1);
            warnings.push(format!("{more} more warnings about these parts."));
        }
        let lines = (self.failed.iter())
            .map(icara::StatusLine::error)
            .chain(warnings.into_iter().map(icara::StatusLine::warning))
            .chain(
                Self::held_lines(&set)
                    .into_iter()
                    .map(|(line, bodies, apart)| {
                        let label = if apart { "Lay apart" } else { "Keep together" };
                        let lay = PrintMessage::LayApart(bodies, apart);
                        let lay = send_side.map(|send| send(lay));
                        icara::StatusLine::info(line).action(label, lay)
                    }),
            );
        // As tall without the link, so the rows below keep their place when it comes.
        let hint = row![
            space().height(icara::link_height()),
            hint_row(tip, ink, again)
        ]
        .align_y(iced::Alignment::Center);
        let picture = column![picture, hint].spacing(2);
        column![picture, icara::status_block(lines)]
            .spacing(4)
            .into()
    }

    /// The printer's size and on the desktop the slicer, with the `open` one of their lists.
    pub(super) fn settings_view<'a, M: Clone + 'a>(
        &'a self,
        open: Option<List>,
        toggle: impl Fn(List) -> M,
        send: Option<impl Fn(PrintMessage) -> M + Copy + 'a>,
    ) -> iced::widget::Column<'a, M> {
        let choice = |label, detail, active, message| icara::RowChoice {
            label,
            detail,
            active,
            on_press: send.map(|send| send(message)),
        };
        let common = COMMON.iter().map(|common| {
            let active = !self.other_size && common.size == self.printer;
            let message = PrintMessage::Printer(common.size);
            choice(common.label, Some(common.printers), active, message)
        });
        let other = choice(
            "Other size",
            Some("typed in below"),
            self.other_size,
            PrintMessage::OtherSize,
        );
        let printer = icara::menu_row(
            "Printer",
            common.chain([other]).collect(),
            open == Some(List::Printers),
            toggle(List::Printers),
        );
        let mut rows = iced::widget::column![printer].spacing(8);
        for (direction, label) in DIRECTIONS.into_iter().filter(|_| self.other_size) {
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
            rows = rows.push(field);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let rows = {
            let system = choice(
                "System default",
                Some("for 3MF files"),
                self.slicer.is_none(),
                PrintMessage::Slicer(None),
            );
            let listed = self.listed_slicer.as_ref().map(|(path, name)| {
                let active = self.slicer.is_some();
                let message = PrintMessage::Slicer(Some(path.clone()));
                choice(name, None, active, message)
            });
            let another = choice(
                "Choose…",
                Some("another program"),
                false,
                PrintMessage::ChooseSlicer,
            );
            rows.push(icara::menu_row_with(
                "Slicer",
                std::iter::once(system).chain(listed).collect(),
                Some(another),
                open == Some(List::Slicers),
                toggle(List::Slicers),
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
            "printapart" | "printtogether" => {
                let bodies = arg.split(',').map(str::parse).collect::<Result<_, _>>();
                PrintMessage::LayApart(bodies.ok()?, head == "printapart")
            }
            "printbreak" => PrintMessage::Break(arg.parse().ok()?),
            "printsize" => {
                let (label, text) = arg.split_once(':')?;
                PrintMessage::Type(direction(label)?.0, text.into())
            }
            "printtyped" => PrintMessage::Typed,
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
        for (lying, place) in set.lying.iter().zip(&set.plate.places) {
            let sides = lying.sides;
            let down = lying.chosen.or(sides.best);
            let mut before = 0;
            for (_, body) in &lying.bodies {
                let Some(own) = body.sides() else { continue };
                let faces = 0..own.body.face_count();
                let down = down.and_then(|face| face.checked_sub(before));
                before += faces.len();
                let mut line = format!(
                    "debug dump print body: {:?} down={:?} chosen={} size={} at={} quarter={} \
                     flat={:?}",
                    body.name,
                    down.filter(|face| faces.contains(face)),
                    body.chosen.is_some(),
                    sides.laid.size.map(millimeters).join(" x "),
                    place.at.map(millimeters).join(", "),
                    place.quarter,
                    faces
                        .filter(|face| own.body.is_flat(*face))
                        .collect::<Vec<usize>>(),
                );
                if lying.bodies.len() > 1 {
                    let _ = write!(line, " in={:?}", lying.name);
                }
                lines.push(line);
            }
        }
        let held = Self::held_lines(&set).into_iter();
        lines.extend(
            held.map(|(line, bodies, _)| {
                format!("debug dump print held: {line} bodies={bodies:?}")
            }),
        );
        lines.extend(
            (self.warnings(&set).into_iter())
                .map(|warning| format!("debug dump print warning: {warning}")),
        );
        lines
    }
}
