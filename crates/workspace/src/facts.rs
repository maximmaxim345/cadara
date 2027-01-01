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
    /// The tool whose dialog is open, other than a sketch.
    pub dialog: Option<&'static str>,
    /// A new sketch waits for its plane.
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
    /// Parts placed in an assembly, with those that fail to build.
    pub placed: usize,
    /// Fillets and chamfers, of edges and inside sketches.
    pub rounded: usize,
    /// Rules in sketches that keep two lines equally long.
    pub equal_lengths: usize,
    /// Dimensions that set a size in a sketch.
    pub dimensions: usize,
    /// The parameter the most sizes read, the first one when none is read.
    pub parameter: Option<NamedNumber>,
    /// Steps that hollow a solid.
    pub shells: usize,
    /// Steps and sketch patterns that repeat something, and steps that drill several holes.
    pub rows: usize,
    /// Solids and cuts made by turning a shape around an axis.
    pub turned: usize,
    /// Solids and cuts made from a sketch on a face.
    pub on_faces: usize,
    /// A finished sketch on a face holds a closed shape no step takes yet.
    pub unused_on_face: bool,
    /// Parts placed in an assembly that build.
    pub instances: usize,
    /// The most placed parts that joints hold together, 0 without a joint.
    pub joined: usize,
    /// The name of a placed part whose document was deleted.
    pub gone: Option<String>,
    /// The name of a joint that lets nothing turn, `None` without one.
    pub stiff_joint: Option<String>,
    /// How far the first joint that turns is turned, in thousandths of a degree.
    pub turn: Option<i64>,
    /// Name of the first step that drills or cuts.
    pub cut: Option<String>,
    /// Name of the sketch the first solid is made from, else of the first sketch.
    pub sketch: Option<String>,
    /// The longer side, in micrometers, of the finished sketch the first solid is made from.
    pub size_um: Option<i64>,
    /// The number that sketch shows for its longer side, `None` where no dimension sets it.
    pub size_number: Option<String>,
    /// The actions the suggestion bar offers once nothing is selected, empty while nothing is.
    pub deselected: Vec<String>,
    /// The actions of the suggestion bar in its order, also those a small bar has no room for.
    pub offered: Vec<String>,
    /// Where the camera looks, `None` while it looks onto a sketch or turns on its own.
    pub front: Option<[f32; 3]>,
}

/// A parameter with its value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedNumber {
    pub name: String,
    /// Its value as the document shows it, without the unit.
    pub number: String,
    /// Thousandths of a millimeter, a degree or a piece.
    pub thousandths: i64,
    /// Sizes that read it, directly or through other parameters.
    pub sizes: usize,
}
