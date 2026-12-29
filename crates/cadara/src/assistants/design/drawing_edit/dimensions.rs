//! Recompute the mark from its saved references. Offsets in the drawing
//! count from a projected midpoint or corner, never from the page origin.
use super::{input, point, Edit, Editor, Error, Sheet, Tx};
use assembly_module::{explosion::Extent, AssemblyModule};
use drawing_module::{Dimension, DimensionChange as Change, View};
use drawing_workspace::{lines::frame_of, place::fine};
use model_io::dimension::{self, Kind, Looking, Trust, Writing};
use modeling_module::persistent_data::BuiltModel;
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

pub(super) const fn kind(value: input::Kind) -> Kind {
    match value {
        input::Kind::Aligned => Kind::Aligned,
        input::Kind::Horizontal => Kind::Horizontal,
        input::Kind::Vertical => Kind::Vertical,
        input::Kind::Diameter => Kind::Diameter,
        input::Kind::Radius => Kind::Radius,
        input::Kind::Angle => Kind::Angle,
    }
}

pub(super) struct Projection {
    pub lines: drawing_workspace::SheetLines,
    pub model: Arc<BuiltModel>,
    pub looking: Looking,
    pub size: [f64; 2],
}

impl Editor<'_> {
    pub(super) fn project(&self, view: &View) -> Result<Projection, Error> {
        self.projection(view, None)
    }

    pub(super) fn projection(
        &self,
        view: &View,
        items: Option<&mut Vec<drawing_module::ItemRef>>,
    ) -> Result<Projection, Error> {
        let (source, seen) = self.drawing.seen(view.id).ok_or(Error::Stale)?;
        let factor = self.drawing.scale_of(view.id).ok_or(Error::Stale)?.factor();
        let model = self
            .cache
            .built(self.view, source)
            .map_err(|_| Error::Stale)?;
        let frame = frame_of(seen);
        let explosion = self.drawing.explosion(view.id);
        let apart = if let Some(id) = explosion {
            let steps = self
                .view
                .open_data_by_id::<AssemblyModule>(source)
                .and_then(|a| a.persistent.explosion(id))
                .ok_or(Error::Stale)?;
            let places = model
                .occurrences
                .iter()
                .map(|p| (p.id, p.placement))
                .collect();
            steps.shifts(&places, Extent::APART, &|part| {
                assembly_module::tool::explode::middle_in(&model, part)
            })
        } else {
            BTreeMap::new()
        };
        let lines = self
            .cache
            .drawing_projection(self.view, source, explosion, frame, view.smooth)
            .map_err(|_| Error::Failed)?;
        if lines.is_empty() {
            return Err(Error::Stale);
        }
        if let Some(items) = items {
            let mut used = std::collections::HashSet::new();
            for line in lines
                .iter()
                .filter(|line| model_io::sheet::pen(line, view.hidden).is_some())
            {
                if !used.insert(line.from) {
                    continue;
                }
                let Some((instance, body)) =
                    model_cache::ViewParts::All.body(&model, line.from.solid)
                else {
                    continue;
                };
                if let Some(reference) =
                    dimension::reference(&model, instance, &body, line.from.item)
                {
                    items.push(reference);
                    if items.len() > 4096 {
                        return Err(Error::TooLarge);
                    }
                }
            }
        }
        let area = model_io::sheet::seen(&lines);
        let looking = Looking {
            frame,
            seen,
            factor,
            middle: area.middle(),
            apart,
        };
        Ok(Projection {
            lines,
            model,
            looking,
            size: area.size().map(|v| v * factor),
        })
    }

    /// Only ancestors along the rail affect the center. A missing model in an
    /// independent view must not prevent a placement on this view.
    pub(super) fn center(
        &self,
        sheet: &Sheet,
        id: Uuid,
        projection: &Projection,
    ) -> Result<[f64; 2], Error> {
        let mut sizes = BTreeMap::from([(id, projection.size)]);
        let mut parent = self.drawing.view(id).ok_or(Error::Stale)?.1.side_of();
        while let Some(of) = parent {
            let (_, view) = self.drawing.view(of).ok_or(Error::Stale)?;
            sizes.insert(of, self.project(view)?.size);
            parent = view.side_of();
        }
        self.drawing
            .places(sheet.id, |v| sizes.get(&v.id).copied().unwrap_or_default())
            .into_iter()
            .find(|(view, _)| *view == id)
            .map(|(_, at)| at)
            .ok_or(Error::Stale)
    }

    pub(super) fn dimension_changes(
        &self,
        sheet: &Sheet,
        d: &Dimension,
        edit: &Edit,
    ) -> Result<Vec<Tx>, Error> {
        let change = |change| Tx::EditDimension { id: d.id, change };
        let view = sheet
            .views()
            .iter()
            .find(|v| v.id == d.view)
            .ok_or(Error::Stale)?;
        let projection = self.project(view)?;
        let Projection { model, looking, .. } = &projection;
        let writing = Writing {
            unit: self.drawing.length(),
            decimals: d.decimals,
        };
        let read = looking.measure(model, &d.measures, writing);
        let rays = dimension::rays_of(&d.measures);
        if matches!(edit, Edit::ConfirmDimension { .. }) {
            if read.trust != Trust::Repaired {
                return Err(Error::Invalid);
            }
            let items = d
                .measures
                .items()
                .map(|item| dimension::confirmed(model, item))
                .collect::<Option<Vec<_>>>()
                .ok_or(Error::Stale)?;
            let updated = dimension::measures(dimension::kind_of(&d.measures), &items, rays)
                .ok_or(Error::Stale)?;
            if looking.measure(model, &updated, writing).trust != Trust::Sure {
                return Err(Error::Stale);
            }
            return Ok(vec![change(Change::SetMeasures(Box::new(updated)))]);
        }
        let Edit::EditDimension {
            decimals,
            kind: chosen,
            at_mm,
            ..
        } = edit
        else {
            return Err(Error::Invalid);
        };
        let mut changes = Vec::new();
        let mut writing = writing;
        if let Some(decimals) = decimals {
            writing.decimals = match decimals {
                input::Precision::Digits(n) => Some(*n),
                input::Precision::Auto(_) => None,
            };
            changes.push(change(Change::SetDecimals(writing.decimals)));
        }
        let mut anchor = read.anchor;
        if let Some(value) = chosen {
            let kind = kind(*value);
            let items = d.measures.items().cloned().collect::<Vec<_>>();
            let flat = looking.items(model, &items).ok_or(Error::Stale)?;
            if !looking.kinds(&flat, writing.decimals).contains(&kind) {
                return Err(Error::Invalid);
            }
            let updated = dimension::measures(kind, &items, rays).ok_or(Error::Invalid)?;
            anchor = looking.measure(model, &updated, writing).anchor;
            changes.push(change(Change::SetMeasures(Box::new(updated))));
        }
        if let Some(at) = at_mm {
            point(sheet, *at)?;
            let center = self.center(sheet, d.view, &projection)?;
            let offset = [0, 1].map(|i| fine(at[i] - center[i] - anchor[i]));
            changes.push(change(Change::SetPlace(offset)));
        }
        Ok(changes)
    }
}
