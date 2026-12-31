//! View creation and changes keep links to models, parents and inherited settings.
use super::{id, input, point, read, scale, Edit, Editor, Error, Sheet, Tx};
use crate::layout::{
    lines::frame_of,
    place::{clear_place, fine, over},
};
use assembly_module::AssemblyModule;
use drawing_module::{Area, Direction, Finite, Shows, Side, View, ViewChange};
use model_cache::ProjectionBudget;
use model_io::dimension::Writing;
use modeling_module::{persistent_data::BuiltModel, ModelingModule};
use project::{DataId, DocumentId};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

const fn direction(value: input::Direction) -> Direction {
    match value {
        input::Direction::Front => Direction::Front,
        input::Direction::Top => Direction::Top,
        input::Direction::Back => Direction::Back,
        input::Direction::Bottom => Direction::Bottom,
        input::Direction::Left => Direction::Left,
        input::Direction::Right => Direction::Right,
        input::Direction::Iso => Direction::Iso,
    }
}

const fn side(value: input::Side) -> Side {
    match value {
        input::Side::Left => Side::Left,
        input::Side::Right => Side::Right,
        input::Side::Above => Side::Above,
        input::Side::Below => Side::Below,
    }
}

impl Editor<'_> {
    fn primary(&self, document: Uuid) -> Result<DataId, Error> {
        let document = DocumentId::from_uuid(document);
        let data = self
            .view
            .open_document(document)
            .ok_or(Error::Stale)?
            .primary();
        if self.view.owner_of(data) != Some(document) {
            return Err(Error::Stale);
        }
        Ok(data)
    }

    fn source(&self, document: Uuid) -> Result<(DataId, Arc<BuiltModel>), Error> {
        let data = self.primary(document)?;
        if self.view.open_data_by_id::<ModelingModule>(data).is_none()
            && self.view.open_data_by_id::<AssemblyModule>(data).is_none()
        {
            return Err(Error::Invalid);
        }
        let model = self
            .cache
            .built(self.view, data)
            .map_err(|_| Error::Failed)?;
        if !model.errors.is_empty() || model.shape.faces().next().is_none() {
            return Err(Error::Design(
                texts::untranslated("Choose a model with a completed shape.").to_owned(),
            ));
        }
        Ok((data, model))
    }

    // Each base or side uses one view from the whole drawing's export budget.
    fn check_view_limit(&self) -> Result<(), Error> {
        let sheets = self.drawing.sheets();
        if sheets.iter().map(|s| s.views().len()).sum::<usize>() >= input::MAX_VIEWS {
            return Err(Error::TooLarge);
        }
        Ok(())
    }

    fn sheet_name(&self, requested: Option<&str>) -> Result<String, Error> {
        let sheets = self.drawing.sheets();
        if sheets.is_empty() {
            return Err(Error::Invalid);
        }
        if sheets.len() >= input::MAX_SHEETS {
            return Err(Error::TooLarge);
        }
        let used = |name: &str| sheets.iter().any(|sheet| sheet.name.trim() == name);
        if let Some(name) = requested.map(str::trim) {
            return if used(name) {
                Err(Error::Invalid)
            } else {
                Ok(name.to_owned())
            };
        }
        let prefix = texts::untranslated("Sheet");
        let mut number = sheets.len() + 1;
        loop {
            let name = format!("{prefix} {number}");
            if !used(&name) {
                return Ok(name);
            }
            number += 1;
        }
    }

    pub(super) fn start(&self, edit: &Edit, new_id: Uuid) -> Result<(Uuid, Uuid, Vec<Tx>), Error> {
        let (document, from, name) = match edit {
            Edit::StartSheet {
                source_document,
                direction,
            } if self.drawing.sheets().is_empty() => (*source_document, *direction, None),
            Edit::AddSheet {
                source_document,
                direction,
                name,
            } => (
                *source_document,
                *direction,
                Some(self.sheet_name(name.as_deref())?),
            ),
            _ => return Err(Error::Invalid),
        };
        self.check_view_limit()?;
        let base = input::base_view_id(new_id);
        // The module ignores duplicate IDs. Never return just half of a sheet creation.
        if [new_id, base].into_iter().any(|id| {
            id.is_nil()
                || self.drawing.sheet(id).is_some()
                || self.drawing.view(id).is_some()
                || self.drawing.dimension(id).is_some()
                || self.drawing.note(id).is_some()
        }) {
            return Err(Error::Invalid);
        }
        let (source, model) = self.source(document)?;
        let (mut sheet, mut view) =
            crate::layout::first_sheet(source, direction(from), crate::layout::model_size(&model))
                .map_err(|_| Error::Invalid)?;
        if let Some(name) = name {
            sheet.name = name;
        }
        sheet.id = new_id;
        view.id = base;
        Ok((
            new_id,
            new_id,
            vec![
                Tx::AddSheet(sheet),
                Tx::AddView {
                    sheet: new_id,
                    view,
                },
            ],
        ))
    }

    pub(super) fn fitted_base(&self, sheet: &Sheet) -> Result<Uuid, Error> {
        let [base] = sheet.views() else {
            return Err(Error::Failed);
        };
        // The layout uses its smallest scale even if no standard scale fits.
        if !sheet.room().holds(&self.check_base(base)?) {
            return Err(Error::TooLarge);
        }
        Ok(base.id)
    }

    /// Validate the resulting base against the committed model and return its
    /// bounds on paper. The interactive renderer can show a partial assembly
    /// or fall back to an assembled pose.
    pub(super) fn check_base(&self, base: &View) -> Result<Area, Error> {
        let Shows::Model {
            source,
            explosion,
            at,
            ..
        } = base.shows
        else {
            return Err(Error::Invalid);
        };
        let model = crate::inspection::complete(self.cache, self.view, source)?;
        if let Some(id) = explosion {
            let saved = self
                .view
                .open_data_by_id::<AssemblyModule>(source)
                .and_then(|a| a.persistent.explosion(id))
                .ok_or(Error::Stale)?;
            crate::assembly_edit::validate_explosion(saved, &model)?;
        }
        // A single new projection must fit the rendering budget for one sheet.
        let mut budget = ProjectionBudget {
            inputs: 1_000_000,
            looks: 16_000_000,
        };
        let mut remaining = 262_144;
        let projection = self.project_bounded(base, &mut budget, &mut remaining)?;
        if !projection
            .size
            .into_iter()
            .all(|side| side.is_finite() && side > 0.)
        {
            return Err(Error::Failed);
        }
        Ok(Area::around(at.map(Finite::get), projection.size))
    }

    pub(super) fn view_changes(
        &self,
        sheet: &Sheet,
        edit: &Edit,
        new_id: Uuid,
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let find = |id| {
            sheet
                .views()
                .iter()
                .find(|v| v.id == id)
                .ok_or(Error::Stale)
        };
        let mut view = match edit {
            Edit::AddBase {
                source_document,
                direction: from,
                at_mm,
                ..
            } => {
                self.check_view_limit()?;
                let source = self.source(*source_document)?.0;
                let direction = direction(*from);
                let at = match at_mm {
                    input::BasePlace::Point(at) => point(sheet, *at)?,
                    input::BasePlace::Auto(_) => self.free_place(sheet, source, direction)?,
                };
                View::new(Shows::Model {
                    source,
                    direction,
                    at,
                    explosion: None,
                })
            }
            Edit::AddSide {
                parent,
                side: which,
                gap_mm,
                ..
            } => {
                self.check_view_limit()?;
                let parent = find(id(parent)?)?;
                let (source, seen) = self.drawing.seen(parent.id).ok_or(Error::Stale)?;
                if seen.side(side(*which)).is_none() || self.view.owner_of(source).is_none() {
                    return Err(Error::Invalid);
                }
                let shows = Shows::Side {
                    of: parent.id,
                    side: side(*which),
                    gap: fine(gap_mm.unwrap_or(20.0)),
                };
                View {
                    hidden: parent.hidden,
                    smooth: parent.smooth,
                    centers: parent.centers,
                    ..View::new(shows)
                }
            }
            Edit::DeleteView { view, .. } => {
                let id = find(id(view)?)?.id;
                return Ok((id, vec![Tx::RemoveView(id)]));
            }
            Edit::SetExplosion {
                view,
                source_document,
                explosion,
                ..
            } => {
                let old = find(id(view)?)?;
                let Shows::Model { source, .. } = old.shows else {
                    return Err(Error::Invalid);
                };
                if self.primary(*source_document)? != source {
                    return Err(Error::Stale);
                }
                if self
                    .view
                    .open_data_by_id::<AssemblyModule>(source)
                    .is_none()
                {
                    return Err(Error::Invalid);
                }
                let change = ViewChange::SetExplosion(explosion.id());
                return Ok((old.id, vec![Tx::EditView { id: old.id, change }]));
            }
            Edit::EditView { view, .. } => {
                let old = find(id(view)?)?;
                let writes = self
                    .update_view(sheet, old, edit)?
                    .into_iter()
                    .map(|change| Tx::EditView { id: old.id, change })
                    .collect();
                return Ok((old.id, writes));
            }
            _ => return Err(Error::Invalid),
        };
        view.id = new_id;
        Ok((
            new_id,
            vec![Tx::AddView {
                sheet: sheet.id,
                view,
            }],
        ))
    }

    /// Use the same search as the view dialog, but reject its fallback
    /// onto existing objects when there is no clear place.
    fn free_place(
        &self,
        sheet: &Sheet,
        source: DataId,
        direction: Direction,
    ) -> Result<[Finite; 2], Error> {
        if sheet.notes().len() + sheet.dimensions().len() > design_commands::MAX_OPERATIONS {
            return Err(Error::TooLarge);
        }
        let frame = frame_of(direction.into());
        let lines = self
            .cache
            .drawing_projection(self.view, source, None, frame, false)
            .map_err(|_| Error::Failed)?;
        let size = model_io::sheet::seen(&lines)
            .size()
            .map(|n| n * sheet.scale.factor());
        if !size.iter().all(|n| n.is_finite() && *n > 0.) {
            return Err(Error::Stale);
        }
        let mut projections = BTreeMap::new();
        for view in sheet.views() {
            projections.insert(view.id, self.project(view)?);
        }
        let centers = self.drawing.places(sheet.id, |v| projections[&v.id].size);
        if centers.len() != projections.len() {
            return Err(Error::Stale);
        }
        let mut taken = Vec::new();
        let mut marks = sheet
            .notes()
            .iter()
            .filter_map(read::note_area)
            .collect::<Vec<_>>();
        for (id, center) in centers {
            let projection = &projections[&id];
            taken.push(Area::around(center, projection.size));
            let scale = self.drawing.scale_of(id).ok_or(Error::Stale)?;
            if let Some(label) = model_io::sheet::scale_below(scale, sheet.scale, projection.size) {
                marks.extend(Area::of(label.moved(center).corners()));
            }
            for d in sheet.dimensions().iter().filter(|d| d.view == id) {
                let writing = Writing {
                    unit: self.drawing.length(),
                    decimals: d.decimals,
                };
                let measurement =
                    projection
                        .looking
                        .measure(&projection.model, &d.measures, writing);
                let mark = measurement.mark(d.at.map(Finite::get)).moved(center);
                marks.extend(Area::of(mark.points()));
            }
        }
        let at = clear_place(sheet, &taken, &marks, size).map(fine);
        let bounds = Area::around(at.map(Finite::get), size);
        if over(sheet, &bounds).is_some() || taken.iter().chain(&marks).any(|a| a.overlaps(&bounds))
        {
            return Err(Error::Design(
                texts::untranslated(
                    "No clear place for this view. Change the scale, move a view or supply at_mm.",
                )
                .to_owned(),
            ));
        }
        Ok(at)
    }

    fn update_view(
        &self,
        sheet: &Sheet,
        old: &View,
        edit: &Edit,
    ) -> Result<Vec<ViewChange>, Error> {
        let Edit::EditView {
            source_document,
            direction: from,
            explosion,
            at_mm,
            side: which,
            gap_mm,
            scale: ratio,
            hidden,
            tangent,
            centers,
            ..
        } = edit
        else {
            return Err(Error::Invalid);
        };
        let mut changes = Vec::new();
        match old.shows {
            Shows::Model { .. } => {
                if which.is_some() || gap_mm.is_some() {
                    return Err(Error::Invalid);
                }
                if let Some(document) = source_document {
                    changes.push(ViewChange::SetSource(self.source(*document)?.0));
                }
                if let Some(from) = from {
                    let direction = direction(*from);
                    if direction == Direction::Iso
                        && sheet.views().iter().any(|v| v.side_of() == Some(old.id))
                    {
                        return Err(Error::Invalid);
                    }
                    changes.push(ViewChange::SetDirection(direction));
                }
                if let Some(explosion) = explosion {
                    changes.push(ViewChange::SetExplosion(explosion.id()));
                }
                if let Some(at) = at_mm {
                    changes.push(ViewChange::SetPlace(point(sheet, *at)?));
                }
            }
            Shows::Side { .. } => {
                if source_document.is_some()
                    || from.is_some()
                    || explosion.is_some()
                    || at_mm.is_some()
                {
                    return Err(Error::Invalid);
                }
                if let Some(which) = which {
                    changes.push(ViewChange::SetSide(side(*which)));
                }
                if let Some(gap) = gap_mm {
                    changes.push(ViewChange::SetGap(fine(*gap)));
                }
            }
        }
        if let Some(ratio) = ratio {
            let ratio = match ratio {
                input::ViewScale::Ratio(s) => Some(scale(*s)?),
                input::ViewScale::Inherit(_) => None,
            };
            changes.push(ViewChange::SetScale(ratio));
        }
        changes.extend(hidden.map(ViewChange::SetHidden));
        changes.extend(tangent.map(ViewChange::SetSmooth));
        changes.extend(centers.map(ViewChange::SetCenters));
        Ok(changes)
    }
}
