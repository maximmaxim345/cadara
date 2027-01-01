use serde::{Deserialize, Serialize};
use std::{fmt::Debug, hash::Hash};

pub mod chamfer;
pub mod coil;
pub mod combine;
pub mod contour_flange;
pub mod convert_to_sheet;
pub mod datum;
pub mod datum_axis;
pub mod datum_point;
pub mod delete_face;
pub mod draft;
pub mod extrude;
pub mod fillet;
pub mod flange;
pub mod gear;
pub mod hole;
pub mod hole_size;
pub mod import;
pub mod lid;
pub mod loft;
pub mod move_body;
pub mod move_face;
mod numbered;
pub mod offset_face;
pub mod on_cylinder;
pub mod open_chain;
pub mod pattern;
pub mod point;
pub mod reference_image;
pub mod revolve;
pub mod rib;
pub mod scale;
pub mod shell;
pub mod sketch;
pub(crate) mod sketch_chain;
pub mod sketch_collapse;
pub mod sketch_commit;
mod sketch_curves;
pub mod sketch_diagnostics;
pub mod sketch_edit;
pub mod sketch_fillet;
pub mod sketch_freedom;
mod sketch_offset;
pub mod sketch_pattern;
mod sketch_placement;
pub mod sketch_polygon;
mod sketch_projection;
pub mod sketch_rectangle;
pub mod sketch_scale;
pub mod sketch_slot;
pub mod sketch_solve;
pub mod sketch_spline;
pub mod sketch_text;
pub mod sketch_transform;
pub mod split;
pub mod sweep;
pub mod text_path;
pub mod thicken;
pub mod thread;
pub mod thread_step;

pub use sketch_offset::JOIN_DISTANCE;

pub trait Operation:
    Clone + Debug + Eq + Hash + Serialize + for<'de> Deserialize<'de> + Send + Sync
{
    type Change: Clone + Debug + Eq + Hash + Serialize + for<'de> Deserialize<'de> + Send + Sync;
    fn apply_change(&mut self, change: Self::Change);
    /// The changes that turn `self` into `target`, empty for operations only edited change by change.
    fn changes_to(&self, target: &Self) -> Vec<Self::Change>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Hash)]
pub enum ModelingOperation {
    Sketch(sketch::Sketch),
    Extrude(extrude::Extrude),
    Fillet(fillet::Fillet),
    Chamfer(chamfer::Chamfer),
    Datum(datum::DatumPlane),
    Hole(hole::Hole),
    Shell(shell::Shell),
    Revolve(revolve::Revolve),
    Sweep(sweep::Sweep),
    Loft(loft::Loft),
    Pattern(pattern::Pattern),
    Move(move_body::MoveBody),
    ReferenceImage(reference_image::ReferenceImage),
    Import(import::Import),
    Combine(combine::Combine),
    Coil(coil::Coil),
    Split(split::Split),
    Gear(gear::Gear),
    Rib(rib::Rib),
    Draft(draft::DraftFaces),
    DeleteFace(delete_face::DeleteFace),
    OffsetFace(offset_face::OffsetFace),
    MoveFace(move_face::MoveFace),
    Thicken(thicken::Thicken),
    Lid(lid::Lid),
    ContourFlange(contour_flange::ContourFlange),
    Flange(flange::Flange),
    ConvertToSheet(convert_to_sheet::ConvertToSheet),
    Scale(scale::Scale),
    Thread(thread_step::ThreadStep),
}

/// A change to the operation of one step.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ModelingChange {
    Sketch(sketch::SketchChange),
    Extrude(extrude::ExtrudeChange),
    Fillet(fillet::FilletChange),
    Chamfer(chamfer::ChamferChange),
    Datum(datum::DatumChange),
    Hole(hole::HoleChange),
    Shell(shell::ShellChange),
    Revolve(revolve::RevolveChange),
    Sweep(sweep::SweepChange),
    Loft(loft::LoftChange),
    Pattern(pattern::PatternChange),
    Move(move_body::MoveBodyChange),
    ReferenceImage(reference_image::ReferenceImageChange),
    /// Turns a fillet into a chamfer of the same edges and size.
    ToChamfer,
    /// Turns a chamfer into a fillet of the same edges with its distance as the radius, dropping a second size.
    ToFillet,
    Combine(combine::CombineChange),
    Coil(coil::CoilChange),
    Split(split::SplitChange),
    Gear(gear::GearChange),
    Import(import::ImportChange),
    Rib(rib::RibChange),
    Draft(draft::DraftFacesChange),
    DeleteFace(delete_face::DeleteFaceChange),
    OffsetFace(offset_face::OffsetFaceChange),
    MoveFace(move_face::MoveFaceChange),
    Thicken(thicken::ThickenChange),
    Lid(lid::LidChange),
    ContourFlange(contour_flange::ContourFlangeChange),
    Flange(flange::FlangeChange),
    ConvertToSheet(convert_to_sheet::ConvertToSheetChange),
    Scale(scale::ScaleChange),
    Thread(thread_step::ThreadChange),
}

impl ModelingChange {
    #[must_use]
    pub fn undo_name(&self) -> &'static str {
        match self {
            Self::Sketch(c) => c.undo_name(),
            Self::Extrude(c) => c.undo_name(),
            Self::Fillet(c) => c.undo_name(),
            Self::Chamfer(c) => c.undo_name(),
            Self::Datum(c) => c.undo_name(),
            Self::Hole(c) => c.undo_name(),
            Self::Shell(c) => c.undo_name(),
            Self::Revolve(c) => c.undo_name(),
            Self::Sweep(c) => c.undo_name(),
            Self::Loft(c) => c.undo_name(),
            Self::Pattern(c) => c.undo_name(),
            Self::Move(c) => c.undo_name(),
            Self::ReferenceImage(c) => c.undo_name(),
            Self::ToChamfer => "Make chamfer",
            Self::ToFillet => "Make fillet",
            Self::Combine(c) => c.undo_name(),
            Self::Coil(c) => c.undo_name(),
            Self::Split(c) => c.undo_name(),
            Self::Gear(c) => c.undo_name(),
            Self::Import(c) => c.undo_name(),
            Self::Rib(c) => c.undo_name(),
            Self::Draft(c) => c.undo_name(),
            Self::DeleteFace(c) => c.undo_name(),
            Self::OffsetFace(c) => c.undo_name(),
            Self::MoveFace(c) => c.undo_name(),
            Self::Thicken(c) => c.undo_name(),
            Self::Lid(c) => c.undo_name(),
            Self::ContourFlange(c) => c.undo_name(),
            Self::Flange(c) => c.undo_name(),
            Self::ConvertToSheet(c) => c.undo_name(),
            Self::Scale(c) => c.undo_name(),
            Self::Thread(c) => c.undo_name(),
        }
    }

    /// Whether this change sets the same whole field as `earlier`, so applying both equals applying this one.
    ///
    /// Every variant of every change enum sets one whole field, except sketch
    /// changes, which edit parts of the sketch and can read earlier positions, and moves, which
    /// set some numbers of where a body or an image lies.
    #[must_use]
    pub fn sets_same_field(&self, earlier: &Self) -> bool {
        use std::mem::discriminant as kind;
        match (self, earlier) {
            (Self::Extrude(a), Self::Extrude(b)) => kind(a) == kind(b),
            (Self::Fillet(a), Self::Fillet(b)) => a.sets_same_field(b),
            (Self::Chamfer(a), Self::Chamfer(b)) => a.sets_same_field(b),
            (Self::Datum(a), Self::Datum(b)) => kind(a) == kind(b),
            (Self::Hole(a), Self::Hole(b)) => kind(a) == kind(b),
            (Self::Shell(a), Self::Shell(b)) => kind(a) == kind(b),
            (Self::Revolve(a), Self::Revolve(b)) => kind(a) == kind(b),
            (Self::Sweep(a), Self::Sweep(b)) => kind(a) == kind(b),
            (Self::Loft(a), Self::Loft(b)) => kind(a) == kind(b),
            (Self::Pattern(a), Self::Pattern(b)) => kind(a) == kind(b),
            (Self::Move(a), Self::Move(b)) => a.covers(b),
            (Self::ReferenceImage(a), Self::ReferenceImage(b)) => a.covers(b),
            (Self::Combine(a), Self::Combine(b)) => kind(a) == kind(b),
            (Self::Import(a), Self::Import(b)) => kind(a) == kind(b),
            (Self::Coil(a), Self::Coil(b)) => a.sets_same_field(b),
            (Self::Rib(a), Self::Rib(b)) => kind(a) == kind(b),
            (Self::Draft(a), Self::Draft(b)) => kind(a) == kind(b),
            (Self::DeleteFace(a), Self::DeleteFace(b)) => kind(a) == kind(b),
            (Self::OffsetFace(a), Self::OffsetFace(b)) => kind(a) == kind(b),
            (Self::MoveFace(a), Self::MoveFace(b)) => kind(a) == kind(b),
            (Self::Thicken(a), Self::Thicken(b)) => kind(a) == kind(b),
            (Self::Lid(a), Self::Lid(b)) => kind(a) == kind(b),
            (Self::ContourFlange(a), Self::ContourFlange(b)) => kind(a) == kind(b),
            (Self::Flange(a), Self::Flange(b)) => kind(a) == kind(b),
            (Self::ConvertToSheet(a), Self::ConvertToSheet(b)) => kind(a) == kind(b),
            (Self::Split(a), Self::Split(b)) => kind(a) == kind(b),
            (Self::Scale(a), Self::Scale(b)) => kind(a) == kind(b),
            (Self::Gear(a), Self::Gear(b)) => kind(a) == kind(b),
            (Self::Thread(a), Self::Thread(b)) => kind(a) == kind(b),
            (
                Self::Sketch(_)
                | Self::Extrude(_)
                | Self::Fillet(_)
                | Self::Chamfer(_)
                | Self::Datum(_)
                | Self::Hole(_)
                | Self::Shell(_)
                | Self::Revolve(_)
                | Self::Sweep(_)
                | Self::Loft(_)
                | Self::Pattern(_)
                | Self::Move(_)
                | Self::ReferenceImage(_)
                | Self::Import(_)
                | Self::Combine(_)
                | Self::Coil(_)
                | Self::Split(_)
                | Self::Gear(_)
                | Self::Rib(_)
                | Self::Draft(_)
                | Self::DeleteFace(_)
                | Self::OffsetFace(_)
                | Self::MoveFace(_)
                | Self::Thicken(_)
                | Self::Lid(_)
                | Self::ContourFlange(_)
                | Self::Flange(_)
                | Self::ConvertToSheet(_)
                | Self::Scale(_)
                | Self::Thread(_)
                | Self::ToChamfer
                | Self::ToFillet,
                _,
            ) => false,
        }
    }
}

impl ModelingOperation {
    /// Whether the New body it makes holds no face, edge or corner of another one, `None` when it
    /// makes no New body that could.
    pub(crate) fn new_body_owns_faces(&self) -> Option<bool> {
        let (mode, owns_faces) = match self {
            Self::Extrude(e) => (e.mode(), e.owns_faces),
            Self::Revolve(r) => (r.mode, r.owns_faces),
            Self::Loft(l) => (l.mode, l.owns_faces),
            Self::Sketch(_)
            | Self::Fillet(_)
            | Self::Chamfer(_)
            | Self::Datum(_)
            | Self::Hole(_)
            | Self::Shell(_)
            | Self::Sweep(_)
            | Self::Pattern(_)
            | Self::Move(_)
            | Self::ReferenceImage(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Coil(_)
            | Self::Split(_)
            | Self::Gear(_)
            | Self::Rib(_)
            | Self::Draft(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Thicken(_)
            | Self::Lid(_)
            | Self::ContourFlange(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::Scale(_)
            | Self::Thread(_) => return None,
        };
        (mode == extrude::ExtrudeMode::NewBody).then_some(owns_faces)
    }
}

impl Operation for ModelingOperation {
    type Change = ModelingChange;

    fn apply_change(&mut self, change: ModelingChange) {
        match (self, change) {
            (Self::Sketch(op), ModelingChange::Sketch(c)) => op.apply_change(c),
            (Self::Extrude(op), ModelingChange::Extrude(c)) => op.apply_change(c),
            (Self::Fillet(op), ModelingChange::Fillet(c)) => op.apply_change(c),
            (Self::Chamfer(op), ModelingChange::Chamfer(c)) => op.apply_change(c),
            (Self::Datum(op), ModelingChange::Datum(c)) => op.apply_change(c),
            (Self::Hole(op), ModelingChange::Hole(c)) => op.apply_change(c),
            (Self::Shell(op), ModelingChange::Shell(c)) => op.apply_change(c),
            (Self::Revolve(op), ModelingChange::Revolve(c)) => op.apply_change(c),
            (Self::Sweep(op), ModelingChange::Sweep(c)) => op.apply_change(c),
            (Self::Loft(op), ModelingChange::Loft(c)) => op.apply_change(c),
            (Self::Pattern(op), ModelingChange::Pattern(c)) => op.apply_change(c),
            (Self::Move(op), ModelingChange::Move(c)) => op.apply_change(c),
            (Self::ReferenceImage(op), ModelingChange::ReferenceImage(c)) => op.apply_change(c),
            (Self::Combine(op), ModelingChange::Combine(c)) => op.apply_change(c),
            (Self::Coil(op), ModelingChange::Coil(c)) => op.apply_change(c),
            (Self::Split(op), ModelingChange::Split(c)) => op.apply_change(c),
            (Self::Gear(op), ModelingChange::Gear(c)) => op.apply_change(c),
            (Self::Import(op), ModelingChange::Import(c)) => op.apply_change(c),
            (Self::Rib(op), ModelingChange::Rib(c)) => op.apply_change(c),
            (Self::Draft(op), ModelingChange::Draft(c)) => op.apply_change(c),
            (Self::DeleteFace(op), ModelingChange::DeleteFace(c)) => op.apply_change(c),
            (Self::OffsetFace(op), ModelingChange::OffsetFace(c)) => op.apply_change(c),
            (Self::MoveFace(op), ModelingChange::MoveFace(c)) => op.apply_change(c),
            (Self::Thicken(op), ModelingChange::Thicken(c)) => op.apply_change(c),
            (Self::Lid(op), ModelingChange::Lid(c)) => op.apply_change(c),
            (Self::ContourFlange(op), ModelingChange::ContourFlange(c)) => op.apply_change(c),
            (Self::Flange(op), ModelingChange::Flange(c)) => op.apply_change(c),
            (Self::ConvertToSheet(op), ModelingChange::ConvertToSheet(c)) => op.apply_change(c),
            (Self::Scale(op), ModelingChange::Scale(c)) => op.apply_change(c),
            (Self::Thread(op), ModelingChange::Thread(c)) => op.apply_change(c),
            (operation @ Self::Fillet(_), ModelingChange::ToChamfer) => {
                if let Self::Fillet(fillet) = &*operation {
                    if let Some(chamfer) = fillet.to_chamfer() {
                        *operation = Self::Chamfer(chamfer);
                    }
                }
            }
            (operation @ Self::Chamfer(_), ModelingChange::ToFillet) => {
                if let Self::Chamfer(chamfer) = &*operation {
                    *operation = Self::Fillet(chamfer.to_fillet());
                }
            }
            // A change of another kind. A new kind of step needs its arm above.
            (
                Self::Sketch(_)
                | Self::Extrude(_)
                | Self::Fillet(_)
                | Self::Chamfer(_)
                | Self::Datum(_)
                | Self::Hole(_)
                | Self::Shell(_)
                | Self::Revolve(_)
                | Self::Sweep(_)
                | Self::Loft(_)
                | Self::Pattern(_)
                | Self::Move(_)
                | Self::ReferenceImage(_)
                | Self::Import(_)
                | Self::Combine(_)
                | Self::Coil(_)
                | Self::Split(_)
                | Self::Gear(_)
                | Self::Rib(_)
                | Self::Draft(_)
                | Self::DeleteFace(_)
                | Self::OffsetFace(_)
                | Self::MoveFace(_)
                | Self::Thicken(_)
                | Self::Lid(_)
                | Self::ContourFlange(_)
                | Self::Flange(_)
                | Self::ConvertToSheet(_)
                | Self::Scale(_)
                | Self::Thread(_),
                _,
            ) => {}
        }
    }

    /// Empty when the kinds differ, except a fillet and a chamfer that convert into each other.
    fn changes_to(&self, target: &Self) -> Vec<ModelingChange> {
        fn wrap<C>(changes: Vec<C>, kind: fn(C) -> ModelingChange) -> Vec<ModelingChange> {
            changes.into_iter().map(kind).collect()
        }
        match (self, target) {
            (Self::Sketch(a), Self::Sketch(b)) => wrap(a.changes_to(b), ModelingChange::Sketch),
            (Self::Extrude(a), Self::Extrude(b)) => wrap(a.changes_to(b), ModelingChange::Extrude),
            (Self::Fillet(a), Self::Fillet(b)) => wrap(a.changes_to(b), ModelingChange::Fillet),
            (Self::Chamfer(a), Self::Chamfer(b)) => wrap(a.changes_to(b), ModelingChange::Chamfer),
            (Self::Datum(a), Self::Datum(b)) => wrap(a.changes_to(b), ModelingChange::Datum),
            (Self::Hole(a), Self::Hole(b)) => wrap(a.changes_to(b), ModelingChange::Hole),
            (Self::Shell(a), Self::Shell(b)) => wrap(a.changes_to(b), ModelingChange::Shell),
            (Self::Revolve(a), Self::Revolve(b)) => wrap(a.changes_to(b), ModelingChange::Revolve),
            (Self::Sweep(a), Self::Sweep(b)) => wrap(a.changes_to(b), ModelingChange::Sweep),
            (Self::Loft(a), Self::Loft(b)) => wrap(a.changes_to(b), ModelingChange::Loft),
            (Self::Pattern(a), Self::Pattern(b)) => wrap(a.changes_to(b), ModelingChange::Pattern),
            (Self::Move(a), Self::Move(b)) => wrap(a.changes_to(b), ModelingChange::Move),
            (Self::ReferenceImage(a), Self::ReferenceImage(b)) => {
                wrap(a.changes_to(b), ModelingChange::ReferenceImage)
            }
            (Self::Combine(a), Self::Combine(b)) => wrap(a.changes_to(b), ModelingChange::Combine),
            (Self::Coil(a), Self::Coil(b)) => wrap(a.changes_to(b), ModelingChange::Coil),
            (Self::Split(a), Self::Split(b)) => wrap(a.changes_to(b), ModelingChange::Split),
            (Self::Gear(a), Self::Gear(b)) => wrap(a.changes_to(b), ModelingChange::Gear),
            (Self::Import(a), Self::Import(b)) => wrap(a.changes_to(b), ModelingChange::Import),
            (Self::Rib(a), Self::Rib(b)) => wrap(a.changes_to(b), ModelingChange::Rib),
            (Self::Draft(a), Self::Draft(b)) => wrap(a.changes_to(b), ModelingChange::Draft),
            (Self::DeleteFace(a), Self::DeleteFace(b)) => {
                wrap(a.changes_to(b), ModelingChange::DeleteFace)
            }
            (Self::OffsetFace(a), Self::OffsetFace(b)) => {
                wrap(a.changes_to(b), ModelingChange::OffsetFace)
            }
            (Self::MoveFace(a), Self::MoveFace(b)) => {
                wrap(a.changes_to(b), ModelingChange::MoveFace)
            }
            (Self::Thicken(a), Self::Thicken(b)) => wrap(a.changes_to(b), ModelingChange::Thicken),
            (Self::Lid(a), Self::Lid(b)) => wrap(a.changes_to(b), ModelingChange::Lid),
            (Self::ContourFlange(a), Self::ContourFlange(b)) => {
                wrap(a.changes_to(b), ModelingChange::ContourFlange)
            }
            (Self::Flange(a), Self::Flange(b)) => wrap(a.changes_to(b), ModelingChange::Flange),
            (Self::ConvertToSheet(a), Self::ConvertToSheet(b)) => {
                wrap(a.changes_to(b), ModelingChange::ConvertToSheet)
            }
            (Self::Scale(a), Self::Scale(b)) => wrap(a.changes_to(b), ModelingChange::Scale),
            (Self::Thread(a), Self::Thread(b)) => wrap(a.changes_to(b), ModelingChange::Thread),
            (Self::Fillet(a), Self::Chamfer(b)) => a.to_chamfer().map_or_else(Vec::new, |a| {
                std::iter::once(ModelingChange::ToChamfer)
                    .chain(wrap(a.changes_to(b), ModelingChange::Chamfer))
                    .collect()
            }),
            (Self::Chamfer(a), Self::Fillet(b)) => std::iter::once(ModelingChange::ToFillet)
                .chain(wrap(a.to_fillet().changes_to(b), ModelingChange::Fillet))
                .collect(),
            // The kinds differ. A new kind of step needs its arm above.
            (
                Self::Sketch(_)
                | Self::Extrude(_)
                | Self::Fillet(_)
                | Self::Chamfer(_)
                | Self::Datum(_)
                | Self::Hole(_)
                | Self::Shell(_)
                | Self::Revolve(_)
                | Self::Sweep(_)
                | Self::Loft(_)
                | Self::Pattern(_)
                | Self::Move(_)
                | Self::ReferenceImage(_)
                | Self::Import(_)
                | Self::Combine(_)
                | Self::Coil(_)
                | Self::Split(_)
                | Self::Gear(_)
                | Self::Rib(_)
                | Self::Draft(_)
                | Self::DeleteFace(_)
                | Self::OffsetFace(_)
                | Self::MoveFace(_)
                | Self::Thicken(_)
                | Self::Lid(_)
                | Self::ContourFlange(_)
                | Self::Flange(_)
                | Self::ConvertToSheet(_)
                | Self::Scale(_)
                | Self::Thread(_),
                _,
            ) => vec![],
        }
    }
}

impl ModelingOperation {
    /// How the operation combines with the part, for operations that offer a choice.
    #[must_use]
    pub const fn mode(&self) -> Option<extrude::ExtrudeMode> {
        match self {
            // These always make bodies of their own.
            Self::Lid(_) | Self::Import(_) => None,
            operation => operation.material_mode(),
        }
    }

    /// The profiles picked in the sketch of an Extrude, Revolve or Sweep.
    pub const fn regions_mut(&mut self) -> Option<&mut extrude::RegionSelection> {
        match self {
            Self::Extrude(e) => Some(&mut e.regions),
            Self::Revolve(r) => Some(&mut r.regions),
            Self::Sweep(s) => Some(&mut s.regions),
            Self::Sketch(_)
            | Self::Fillet(_)
            | Self::Chamfer(_)
            | Self::Datum(_)
            | Self::Hole(_)
            | Self::Shell(_)
            | Self::Loft(_)
            | Self::Pattern(_)
            | Self::Move(_)
            | Self::ReferenceImage(_)
            | Self::Import(_)
            | Self::Combine(_)
            | Self::Coil(_)
            | Self::Split(_)
            | Self::Gear(_)
            | Self::Rib(_)
            | Self::Draft(_)
            | Self::DeleteFace(_)
            | Self::OffsetFace(_)
            | Self::MoveFace(_)
            | Self::Thicken(_)
            | Self::Lid(_)
            | Self::ContourFlange(_)
            | Self::Flange(_)
            | Self::ConvertToSheet(_)
            | Self::Scale(_)
            | Self::Thread(_) => None,
        }
    }
}
