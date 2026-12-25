//! What a guided lesson or a goal can ask about a document.

/// The document as it stands, with the sketch being drawn, filled in by its workspace.
///
/// A step in an open dialog, a suppressed step and one that fails don't count.
#[derive(Debug, Clone, Default, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts of one document"
)]
pub struct Facts {
    /// The document has steps or an open draft.
    pub started: bool,
    /// Sketches lying on a plane, with the one being drawn.
    pub sketches: usize,
    /// A sketch is being drawn.
    pub sketching: bool,
    /// The dialog of a step is open, but no sketch is being drawn.
    pub drafting: bool,
    /// That step is a new sketch that waits for its plane.
    pub placing_sketch: bool,
    /// Sketches hold curves, but no closed shape.
    pub loose_curves: bool,
    /// Closed shapes in the sketches.
    pub closed_shapes: usize,
    /// Closed shapes with a hole nothing fills, and holes and cuts in solids.
    pub openings: usize,
    /// Steps that make a solid.
    pub solids: usize,
    /// Bodies the part on screen has, also those read from a file.
    pub bodies: usize,
    /// Parts placed in an Assembly.
    pub placed: usize,
    /// Fillets and chamfers, of edges and inside sketches.
    pub rounded: usize,
    /// Name of the sketch the first solid is made from, else of the first sketch.
    pub sketch: Option<String>,
    /// The longer side, in micrometers, of the finished sketch the first solid is made from.
    pub size_um: Option<u64>,
    /// The number that sketch shows for its longer side, `None` where no dimension sets it.
    pub size_number: Option<String>,
    /// The actions the suggestion bar offers once nothing is selected, empty while nothing is.
    pub deselected: Vec<String>,
    /// Where the camera looks, `None` while it looks onto a sketch or turns on its own.
    pub front: Option<[f32; 3]>,
}
