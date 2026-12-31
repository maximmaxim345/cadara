//! Views on a sheet, and the room a new side view finds beside the one it belongs to.

use super::place::{clear_place, fine, over, way_clear};
use super::sheet::check_scale;
use super::{written, DrawingTool, Refusal, Writes};
use crate::{
    Area, Cut, Direction, Drawing, DrawingTransaction, Finite, ProjectionAngle, Scale, Sheet,
    Shows, Side, View, ViewChange,
};
use module::DataSection;
use project::DataId;
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

/// Millimeters of paper between a view and a new side view of it, which leave room for dimensions.
///
/// What a drag or a command offers as a gap is theirs to bound. A drawing takes any, and the sheet
/// shows a side view where it lies.
pub const SIDE_GAP: f64 = 20.0;
/// In the order a new side view tries them.
const SIDES: [Side; 4] = [Side::Right, Side::Above, Side::Left, Side::Below];

/// Gives the width and height a view takes on paper.
type SizeOf<'a> = &'a dyn Fn(&Drawing, &View) -> [f64; 2];

/// The fields of a view to set, the others stay. `Some(None)` sets none, as on the view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ViewEdit {
    /// Ends the exploded view and brings back what was left out, unless the next two say else.
    pub source: Option<DataId>,
    pub explosion: Option<Option<Uuid>>,
    /// Whether each of these parts shows, which leaves the others as they are.
    pub parts: BTreeMap<Uuid, bool>,
    pub direction: Option<Direction>,
    pub at: Option<[Finite; 2]>,
    pub side: Option<Side>,
    pub gap: Option<Finite>,
    pub cut_line: Option<[[Finite; 2]; 2]>,
    pub flipped: Option<bool>,
    /// Whether a section keeps each of these parts whole.
    pub whole: BTreeMap<Uuid, bool>,
    pub scale: Option<Option<Scale>>,
    pub hidden: Option<bool>,
    pub smooth: Option<bool>,
    pub centers: Option<bool>,
    pub axes: Option<bool>,
}

impl ViewEdit {
    /// What differs between `opened` and `now`.
    #[must_use]
    pub fn between(opened: &View, now: &View) -> Self {
        fn new<T: PartialEq>(old: &T, new: T) -> Option<T> {
            (*old != new).then_some(new)
        }
        let mut edit = Self {
            scale: new(&opened.scale, now.scale),
            hidden: new(&opened.hidden, now.hidden),
            smooth: new(&opened.smooth, now.smooth),
            centers: new(&opened.centers, now.centers),
            axes: new(&opened.axes, now.axes),
            ..Self::default()
        };
        match (&opened.shows, &now.shows) {
            (
                Shows::Model {
                    source: old_source,
                    direction: old_direction,
                    at: old_at,
                    explosion: old_explosion,
                    left_out: old_left_out,
                },
                Shows::Model {
                    source,
                    direction,
                    at,
                    explosion,
                    left_out,
                },
            ) => {
                edit.source = new(old_source, *source);
                // Another source ends the exploded view on its own.
                let old_explosion = edit.source.map_or(*old_explosion, |_| None);
                edit.explosion = new(&old_explosion, *explosion);
                let none = BTreeSet::new();
                let old_left_out = edit.source.map_or(old_left_out, |_| &none);
                edit.parts = parts_between(old_left_out, left_out);
                edit.direction = new(old_direction, *direction);
                edit.at = new(old_at, *at);
            }
            (
                Shows::Side {
                    side: old_side,
                    gap: old_gap,
                    ..
                },
                &Shows::Side { side, gap, .. },
            ) => {
                edit.side = new(old_side, side);
                edit.gap = new(old_gap, gap);
            }
            (
                Shows::Section {
                    cut: old, at: from, ..
                },
                Shows::Section { cut, at, .. },
            ) => {
                edit.cut_line = new(&old.line, cut.line);
                edit.flipped = new(&old.flipped, cut.flipped);
                edit.whole = whole_between(&old.whole, &cut.whole);
                edit.at = new(from, *at);
            }
            // A view never becomes another kind.
            (Shows::Model { .. } | Shows::Side { .. } | Shows::Section { .. }, _) => {}
        }
        edit
    }

    fn of_model(&self) -> bool {
        self.source.is_some()
            || self.explosion.is_some()
            || !self.parts.is_empty()
            || self.direction.is_some()
    }

    const fn of_side(&self) -> bool {
        self.side.is_some() || self.gap.is_some()
    }

    fn of_section(&self) -> bool {
        self.cut_line.is_some() || self.flipped.is_some() || !self.whole.is_empty()
    }

    fn changes(self) -> impl Iterator<Item = ViewChange> {
        // Another source ends the exploded view and what is left out, so those come after it.
        let parts = self.parts.into_iter();
        let parts = parts.map(|(part, shown)| ViewChange::SetPartShown { part, shown });
        let whole = self.whole.into_iter();
        let whole = whole.map(|(part, whole)| ViewChange::SetPartWhole { part, whole });
        let of_model = [
            self.source.map(ViewChange::SetSource),
            self.explosion.map(ViewChange::SetExplosion),
        ];
        let others = [
            self.direction.map(ViewChange::SetDirection),
            self.at.map(ViewChange::SetPlace),
            self.side.map(ViewChange::SetSide),
            self.gap.map(ViewChange::SetGap),
            self.cut_line.map(ViewChange::SetCutLine),
            self.flipped.map(ViewChange::SetFlipped),
            self.scale.map(ViewChange::SetScale),
            self.hidden.map(ViewChange::SetHidden),
            self.smooth.map(ViewChange::SetSmooth),
            self.centers.map(ViewChange::SetCenters),
            self.axes.map(ViewChange::SetAxes),
        ];
        (of_model.into_iter().flatten())
            .chain(parts)
            .chain(others.into_iter().flatten())
            .chain(whole)
    }
}

/// Whether each part shows that only one of the two leaves out.
fn parts_between(old: &BTreeSet<Uuid>, new: &BTreeSet<Uuid>) -> BTreeMap<Uuid, bool> {
    let differ = old.symmetric_difference(new);
    differ.map(|part| (*part, old.contains(part))).collect()
}

/// Whether each part stays whole that only one of the two keeps whole.
fn whole_between(old: &BTreeSet<Uuid>, new: &BTreeSet<Uuid>) -> BTreeMap<Uuid, bool> {
    let differ = old.symmetric_difference(new);
    differ.map(|part| (*part, new.contains(part))).collect()
}

/// The place a view moves to, with its sides, so that a new side view finds room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    pub view: Uuid,
    pub at: [Finite; 2],
}

/// Whether a new side view finds room on the sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    AsIs,
    /// Once the views it belongs to moved.
    Moved(Moved),
    Not,
}

impl Fit {
    /// What has to move for it.
    #[must_use]
    pub const fn moved(self) -> Option<Moved> {
        match self {
            Self::Moved(moved) => Some(moved),
            Self::AsIs | Self::Not => None,
        }
    }
}

impl DrawingTool<'_> {
    /// Whether the view `id` can have side views and sections, which no Iso view and no section has.
    #[must_use]
    pub fn takes_sides(&self, id: Uuid) -> bool {
        let seen = self.drawing.seen(id);
        seen.is_some_and(|(_, seen)| seen.side(Side::Left).is_some())
    }

    /// Whether the view `id` has side views or sections, which keep it from turning to Iso.
    #[must_use]
    pub fn has_sides(&self, id: Uuid) -> bool {
        let mut views = self.drawing.sheets().iter().flat_map(Sheet::views);
        views.any(|view| view.parent() == Some(id))
    }

    /// The view of `sheet` a new side view belongs to: the `selected` one, else the first that
    /// takes sides.
    ///
    /// # Errors
    /// Says which view to add or to select first when that one takes none.
    pub fn side_parent(
        &self,
        sheet: Option<&Sheet>,
        selected: Option<Uuid>,
    ) -> Result<Uuid, Refusal> {
        let views = sheet.map_or(&[][..], Sheet::views);
        let first = || (views.iter().map(|view| view.id)).find(|id| self.takes_sides(*id));
        let found = selected.map_or_else(first, |id| Some(id).filter(|id| self.takes_sides(*id)));
        found.ok_or_else(|| {
            if views.is_empty() {
                Refusal::NoBaseView
            } else if first().is_some() {
                Refusal::Iso
            } else {
                Refusal::OnlyIso
            }
        })
    }

    /// Why a view of a model can't be written yet, `None` when it can. `known` says whether the
    /// project holds the model, `None` while none is picked, `brings_sheet` whether it is the first
    /// of its sheet, and `extent` how large the model is built.
    #[must_use]
    pub fn source_blocker(
        known: Option<bool>,
        brings_sheet: bool,
        extent: impl FnOnce() -> Option<[f64; 3]>,
    ) -> Option<Refusal> {
        match known {
            None => Some(Refusal::NoSource),
            Some(false) => Some(Refusal::SourceGone),
            // The scale of a new sheet comes from what its view shows.
            Some(true) => (brings_sheet && extent().is_none()).then_some(Refusal::NotBuilt),
        }
    }

    /// A new view of the `side` of the view `of`, with the hidden and smooth lines and center marks
    /// of that one.
    ///
    /// # Errors
    /// Refuses a view that is gone and an Iso view.
    pub fn side_view(&self, id: Uuid, of: Uuid, side: Side, gap: Finite) -> Result<View, Refusal> {
        let (_, parent) = self.drawing.view(of).ok_or(Refusal::Gone)?;
        if !self.takes_sides(of) {
            return Err(Refusal::Iso);
        }
        Ok(View {
            id,
            shows: Shows::Side { of, side, gap },
            scale: None,
            hidden: parent.hidden,
            smooth: parent.smooth,
            centers: parent.centers,
            axes: parent.axes,
        })
    }

    /// A new section of the view `of` along `cut`, with the next free letter and the tangent edges,
    /// center marks and center lines of that view. A section leaves hidden lines out. It lies where
    /// [`Self::section_place`] puts it.
    ///
    /// # Errors
    /// Refuses a view that is gone, one that can't be cut and a line without length.
    pub fn section_view(&self, id: Uuid, of: Uuid, cut: Cut) -> Result<View, Refusal> {
        let (_, parent) = self.drawing.view(of).ok_or(Refusal::Gone)?;
        self.check_cut(of, &cut)?;
        Ok(View {
            id,
            shows: Shows::Section {
                of,
                letter: self.drawing.next_letter(),
                cut,
                at: [Finite::ZERO; 2],
            },
            scale: None,
            hidden: false,
            smooth: parent.smooth,
            centers: parent.centers,
            axes: parent.axes,
        })
    }

    fn check_cut(&self, of: Uuid, cut: &Cut) -> Result<(), Refusal> {
        if !self.takes_sides(of) {
            return Err(Refusal::NoCut);
        }
        check_line(cut)
    }

    /// Where the new section `view` lies until it is dragged: beside the view it cuts, on the side
    /// the projection angle puts what its arrows look at, else a place clear of the other views and
    /// of `marks`.
    #[must_use]
    pub fn section_place(
        &self,
        view: &View,
        size_of: SizeOf<'_>,
        marks: &[Area],
    ) -> Option<[Finite; 2]> {
        let (of, (_, cut)) = view.parent().zip(view.section())?;
        let (sheet, _) = self.drawing.view(of)?;
        let mut tried = self.drawing.clone();
        tried.apply(DrawingTransaction::AddView {
            sheet: sheet.id,
            view: view.clone(),
        });
        let size = size_of(&tried, tried.view(view.id)?.1);
        let others = areas(self.drawing, sheet.id, size_of);
        let (_, parent) = others.iter().find(|(id, _)| *id == of)?;
        let [_, look] = cut.ways()?;
        let way = match self.drawing.angle() {
            ProjectionAngle::First => look,
            ProjectionAngle::Third => look.map(|side| -side),
        };
        let half = |size: [f64; 2]| (way[0].abs()).mul_add(size[0], way[1].abs() * size[1]) / 2.0;
        let away = half(parent.size()) + SIDE_GAP + half(size);
        let middle = parent.middle();
        let beside = [0, 1].map(|axis| way[axis].mul_add(away, middle[axis]));
        let new = Area::around(beside, size);
        let taken: Vec<Area> = others.iter().map(|(_, area)| *area).collect();
        let is_clear = over(sheet, &new).is_none()
            && !taken.iter().chain(marks).any(|other| other.overlaps(&new));
        let at = if is_clear {
            beside
        } else {
            clear_place(sheet, &taken, marks, size)
        };
        Some(at.map(fine))
    }

    /// Adds `view` to `sheet`, after what `moved` for it.
    ///
    /// # Errors
    /// Refuses an id in use, a sheet that is gone, a scale out of bounds, a side or a section of a
    /// view that has none or is not on it, a letter in use and a line without length.
    pub fn add_view(
        &self,
        sheet: Uuid,
        view: View,
        moved: Option<Moved>,
    ) -> Result<Writes, Refusal> {
        self.check_unused(view.id)?;
        let on = self.sheet(sheet)?;
        view.scale.map_or(Ok(()), check_scale)?;
        if let Some(of) = view.parent() {
            if !on.views().iter().any(|view| view.id == of) {
                return Err(Refusal::Gone);
            }
            if let Some((letter, cut)) = view.section() {
                self.check_cut(of, cut)?;
                if !self.drawing.is_free_letter(letter) {
                    return Err(Refusal::Taken);
                }
            } else if !self.takes_sides(of) {
                return Err(Refusal::Iso);
            }
        }
        let mut writes = Writes::new();
        if let Some(Moved { view, at }) = moved {
            writes.then(self.move_view(view, at)?);
        }
        writes.persistent(DrawingTransaction::AddView { sheet, view });
        Ok(writes)
    }

    /// What [`ViewEdit::parts`] takes for the view `id` to leave out `parts` and nothing else, once
    /// it shows `source`.
    #[must_use]
    pub fn leaving_out(
        &self,
        id: Uuid,
        source: Option<DataId>,
        parts: &BTreeSet<Uuid>,
    ) -> BTreeMap<Uuid, bool> {
        let none = BTreeSet::new();
        let shown = self.drawing.seen(id).map(|(shown, _)| shown);
        let ends = source.is_some_and(|source| shown != Some(source));
        let old = if ends {
            &none
        } else {
            self.drawing.left_out(id)
        };
        parts_between(old, parts)
    }

    /// What [`ViewEdit::whole`] takes for the section `id` to keep `parts` whole and nothing else.
    #[must_use]
    pub fn keeping_whole(&self, id: Uuid, parts: &BTreeSet<Uuid>) -> BTreeMap<Uuid, bool> {
        let none = BTreeSet::new();
        let view = self.drawing.view(id);
        let cut = view.and_then(|(_, view)| view.section());
        whole_between(cut.map_or(&none, |(_, cut)| &cut.whole), parts)
    }

    /// Sets the fields of `edit` of the view `id`.
    ///
    /// # Errors
    /// Refuses a view that is gone, fields only another kind of view has, another scale that is out
    /// of bounds, a line without length, and Iso for a view with sides or sections.
    pub fn edit_view(&self, id: Uuid, edit: ViewEdit) -> Result<Writes, Refusal> {
        let (_, view) = self.drawing.view(id).ok_or(Refusal::Gone)?;
        let other = match view.shows {
            Shows::Model { .. } => edit.of_side() || edit.of_section(),
            Shows::Side { .. } => edit.of_model() || edit.of_section() || edit.at.is_some(),
            Shows::Section { .. } => edit.of_model() || edit.of_side(),
        };
        if other {
            return Err(Refusal::OtherKind);
        }
        if let Some((line, (_, cut))) = edit.cut_line.zip(view.section()) {
            check_line(&Cut {
                line,
                ..cut.clone()
            })?;
        }
        if edit.direction == Some(Direction::Iso) && self.has_sides(id) {
            return Err(Refusal::HasSides);
        }
        if let Some(Some(scale)) = edit.scale.filter(|new| *new != view.scale) {
            check_scale(scale)?;
        }
        Ok(written(
            (edit.changes()).map(|change| DrawingTransaction::EditView { id, change }),
        ))
    }

    /// Sets what a dialog changed of a view between `opened` and `now`. An Iso picked before
    /// someone else added a side view is left out, so the rest is written.
    ///
    /// # Errors
    /// As for [`Self::edit_view`].
    pub fn change_view(&self, opened: &View, now: &View) -> Result<Writes, Refusal> {
        let mut edit = ViewEdit::between(opened, now);
        // Setting the source only ends an explosion if the source actually changes.
        if let Some(source) = edit.source {
            let current = self.drawing.seen(now.id).map(|(shown, _)| shown);
            let exploded = matches!(
                opened.shows,
                Shows::Model {
                    explosion: Some(_),
                    ..
                }
            );
            if current == Some(source) && exploded && edit.explosion.is_none() {
                edit.explosion = Some(None);
            }
        }
        let has_sides = self.has_sides(now.id);
        (edit.direction).take_if(|to| *to == Direction::Iso && has_sides);
        self.edit_view(now.id, edit)
    }

    /// Puts the middle of the section or view of a model `id` at a place, and its side views with it.
    ///
    /// # Errors
    /// Refuses a view that is gone and a side view.
    pub fn move_view(&self, id: Uuid, at: [Finite; 2]) -> Result<Writes, Refusal> {
        let edit = ViewEdit {
            at: Some(at),
            ..ViewEdit::default()
        };
        self.edit_view(id, edit)
    }

    /// Moves the side view `id` toward the view it belongs to or away from it.
    ///
    /// # Errors
    /// Refuses a view that is gone and one of a model.
    pub fn set_gap(&self, id: Uuid, gap: Finite) -> Result<Writes, Refusal> {
        let edit = ViewEdit {
            gap: Some(gap),
            ..ViewEdit::default()
        };
        self.edit_view(id, edit)
    }

    /// Removes the view `id` with its side views and sections, theirs and all their dimensions.
    ///
    /// # Errors
    /// Returns [`Refusal::Gone`] without that view.
    pub fn remove_view(&self, id: Uuid) -> Result<Writes, Refusal> {
        self.drawing.view(id).ok_or(Refusal::Gone)?;
        Ok(written([DrawingTransaction::RemoveView(id)]))
    }

    /// What each view of `sheet` takes of it.
    #[must_use]
    pub fn areas(&self, sheet: Uuid, size_of: SizeOf<'_>) -> Vec<(Uuid, Area)> {
        areas(self.drawing, sheet, size_of)
    }

    /// The side of the view `of` a new one at `scale`, `gap` away, takes, and where the views it
    /// belongs to move for it.
    ///
    /// It is the first side without a view where the new one lies inside the border, clear of the
    /// title block and the others, else the first where it does once they moved, else the first
    /// without a view.
    #[must_use]
    pub fn free_side(
        &self,
        of: Uuid,
        gap: Finite,
        scale: Option<Scale>,
        size_of: SizeOf<'_>,
    ) -> (Side, Option<Moved>) {
        let Some((sheet, _)) = self.drawing.view(of) else {
            return (Side::Right, None);
        };
        let taken = |side: Side| {
            (sheet.views().iter()).any(
                |view| matches!(view.shows, Shows::Side { of: o, side: s, .. } if o == of && s == side),
            )
        };
        let free: Vec<_> = (SIDES.into_iter())
            .filter(|side| !taken(*side))
            .map(|side| (side, self.fit_side(of, side, gap, scale, size_of)))
            .collect();
        (free.iter().find(|(_, fit)| *fit == Fit::AsIs))
            .or_else(|| free.iter().find(|(_, fit)| *fit != Fit::Not))
            .or_else(|| free.first())
            .map_or((Side::Right, None), |(side, fit)| (*side, fit.moved()))
    }

    /// Whether a new view of the `side` of `of` finds room on the sheet, `gap` away from it.
    #[must_use]
    pub fn fit_side(
        &self,
        of: Uuid,
        side: Side,
        gap: Finite,
        scale: Option<Scale>,
        size_of: SizeOf<'_>,
    ) -> Fit {
        /// Each move may give the gap back what the edge of the paper took from it, so the next
        /// one goes a little further.
        const TRIES: usize = 4;
        let Some((sheet, _)) = self.drawing.view(of) else {
            return Fit::Not;
        };
        let view = View {
            scale,
            ..View::new(Shows::Side { of, side, gap })
        };
        let new = view.id;
        let mut tried = self.drawing.clone();
        tried.apply(DrawingTransaction::AddView {
            sheet: sheet.id,
            view,
        });
        let Some(root) = root_of(&tried, new) else {
            return Fit::Not;
        };
        let mut moved = None;
        for _ in 0..TRIES {
            let areas = areas(&tried, sheet.id, size_of);
            let clear = |(id, area): &(Uuid, Area)| {
                over(sheet, area).is_none()
                    && !(areas.iter()).any(|(other, beside)| other != id && beside.overlaps(area))
            };
            let (along, others): (Vec<_>, Vec<_>) =
                (areas.iter().copied()).partition(|(id, _)| root_of(&tried, *id) == Some(root));
            // What was in the way before is not for the new view to clear.
            let fits = match moved {
                None => along.iter().filter(|(id, _)| *id == new).all(clear),
                Some(_) => along.iter().all(clear),
            };
            if fits {
                return moved.map_or(Fit::AsIs, Fit::Moved);
            }
            let only = |views: &[(Uuid, Area)]| -> Vec<Area> {
                views.iter().map(|(_, area)| *area).collect()
            };
            let Some(way) = way_clear(sheet, &only(&along), &only(&others)) else {
                return Fit::Not;
            };
            let Some((_, area)) = along.iter().find(|(id, _)| *id == root) else {
                return Fit::Not;
            };
            let middle = area.middle();
            let at = [0, 1].map(|axis| fine(middle[axis] + way[axis]));
            moved = Some(Moved { view: root, at });
            tried.apply(DrawingTransaction::EditView {
                id: root,
                change: ViewChange::SetPlace(at),
            });
        }
        Fit::Not
    }
}

/// The shortest line of a section, in millimeters of the model.
const SHORTEST: f64 = 0.01;

fn check_line(cut: &Cut) -> Result<(), Refusal> {
    let is_line = cut.length() >= SHORTEST && cut.is_valid();
    is_line.then_some(()).ok_or(Refusal::NoLine)
}

fn areas(drawing: &Drawing, sheet: Uuid, size_of: SizeOf<'_>) -> Vec<(Uuid, Area)> {
    let size = |view: &View| size_of(drawing, view);
    (drawing.places(sheet, size).into_iter())
        .filter_map(|(id, at)| Some((id, Area::around(at, size(drawing.view(id)?.1)))))
        .collect()
}

/// The view of a model that the view `id` moves with, itself unless it is a side view.
fn root_of(drawing: &Drawing, id: Uuid) -> Option<Uuid> {
    let (sheet, mut view) = drawing.view(id)?;
    while let Some(of) = view.side_of() {
        view = sheet.views().iter().find(|view| view.id == of)?;
    }
    Some(view.id)
}
