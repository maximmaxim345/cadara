//! Recompute the mark from its saved references. Offsets in the drawing
//! count from a projected midpoint or corner, never from the page origin.
use super::{input, point, refused, Edit, Editor, Error, Sheet, Writes};
use crate::layout::lines::frame_of;
use assembly_module::{explosion::Extent, AssemblyModule};
use drawing_module::tool::{place::fine, DimensionEdit};
use drawing_module::{Area, Dimension, DimensionText, ItemRef, Measures, Seen, Tolerance, View};
use model_cache::{LinesError, ModelCache, ProjectionBudget, ViewParts};
use model_io::dimension::{self, Kind, Looking, Trust, Writing};
use modeling_module::persistent_data::BuiltModel;
use project::{DataId, ProjectView};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use uuid::Uuid;

pub const fn kind(value: input::Kind) -> Kind {
    match value {
        input::Kind::Aligned => Kind::Aligned,
        input::Kind::Horizontal => Kind::Horizontal,
        input::Kind::Vertical => Kind::Vertical,
        input::Kind::Diameter => Kind::Diameter,
        input::Kind::Radius => Kind::Radius,
        input::Kind::Angle => Kind::Angle,
    }
}

/// The tolerance a command names for `measures`, whose limits have the unit of its number.
pub(super) fn tolerance(
    value: &input::Tolerance,
    measures: &Measures,
) -> Result<Option<Tolerance>, Error> {
    let (degrees, tolerance) = deviation(value)?;
    (tolerance.is_none() || degrees == measures.is_angle())
        .then_some(tolerance)
        .ok_or(Error::Invalid)
}

/// The tolerance a command names, and whether its limits are degrees.
pub fn deviation(value: &input::Tolerance) -> Result<(bool, Option<Tolerance>), Error> {
    let number = |limit: f64| limit.try_into().map_err(|_| Error::Invalid);
    let (degrees, tolerance) = match value {
        input::Tolerance::Symmetric { symmetric_mm } => {
            (false, Tolerance::Symmetric(number(*symmetric_mm)?))
        }
        input::Tolerance::SymmetricAngle { symmetric_deg } => {
            (true, Tolerance::Symmetric(number(*symmetric_deg)?))
        }
        input::Tolerance::Limits { upper_mm, lower_mm } => {
            let (upper, lower) = (number(*upper_mm)?, number(*lower_mm)?);
            (false, Tolerance::Limits { upper, lower })
        }
        input::Tolerance::LimitsAngle {
            upper_deg,
            lower_deg,
        } => {
            let (upper, lower) = (number(*upper_deg)?, number(*lower_deg)?);
            (true, Tolerance::Limits { upper, lower })
        }
        input::Tolerance::Fit { fit } => (false, Tolerance::Fit(fit.clone())),
        input::Tolerance::None(_) => return Ok((false, None)),
    };
    Ok((degrees, Some(tolerance)))
}

pub fn own_text(value: &input::DimensionText) -> Option<DimensionText> {
    match value {
        input::DimensionText::Instead { instead } => Some(DimensionText::Instead(instead.clone())),
        input::DimensionText::Around { before, after } => Some(DimensionText::Around {
            before: before.clone(),
            after: after.clone(),
        }),
        input::DimensionText::Measured(_) => None,
    }
}

/// Paper position, scale and hidden lines do not change the projected outline.
#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct ProjectionSource {
    pub source: DataId,
    pub explosion: Option<Uuid>,
    pub left_out: BTreeSet<Uuid>,
    pub seen: Seen,
    pub smooth: bool,
}

impl ProjectionSource {
    pub(super) fn project(
        self,
        cache: &ModelCache,
        view: &Arc<ProjectView>,
        budget: &mut ProjectionBudget,
        remaining: &mut usize,
    ) -> Result<(crate::layout::SheetLines, Area), Error> {
        let lines = cache
            .drawing_projection_bounded(
                view,
                self.source,
                &ViewParts::OnSheet {
                    explosion: self.explosion,
                    left_out: self.left_out,
                },
                frame_of(self.seen),
                self.smooth,
                budget,
            )
            .map_err(|error| match error {
                LinesError::CutOff => Error::TooLarge,
                _ => Error::Failed,
            })?;
        if lines.is_empty() {
            return Err(Error::Stale);
        }
        let area = model_io::sheet::seen_bounded(&lines, remaining).ok_or(Error::TooLarge)?;
        Ok((lines, area))
    }
}

pub struct Projection {
    pub lines: crate::layout::SheetLines,
    pub model: Arc<BuiltModel>,
    pub looking: Looking,
    pub size: [f64; 2],
}

impl Projection {
    /// Each source once, however many stretches of it are drawn.
    pub(super) fn references(&self, hidden: bool) -> Result<Vec<ItemRef>, Error> {
        let mut items = Vec::new();
        let mut used = std::collections::HashSet::new();
        let parts = ViewParts::OnSheet {
            explosion: None,
            left_out: self.looking.left_out.clone(),
        };
        for line in self
            .lines
            .iter()
            .filter(|line| model_io::sheet::pen(line, hidden).is_some())
        {
            if !used.insert(line.from) {
                continue;
            }
            let Some((instance, body)) = parts.body(&self.model, line.from.solid) else {
                continue;
            };
            if let Some(reference) =
                dimension::reference(&self.model, instance, &body, line.from.item)
            {
                if reference.path.len() > 64 || items.len() >= 4096 {
                    return Err(Error::TooLarge);
                }
                items.push(reference);
            }
        }
        Ok(items)
    }
}

impl Editor<'_> {
    pub(super) fn project(&self, view: &View) -> Result<Projection, Error> {
        let mut remaining = usize::MAX;
        let mut budget = ProjectionBudget::UNLIMITED;
        self.project_bounded(view, &mut budget, &mut remaining)
    }

    pub(super) fn project_bounded(
        &self,
        view: &View,
        budget: &mut ProjectionBudget,
        remaining: &mut usize,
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
        let left_out = self.drawing.left_out(view.id).clone();
        let (lines, area) = ProjectionSource {
            source,
            explosion,
            left_out: left_out.clone(),
            seen,
            smooth: view.smooth,
        }
        .project(self.cache, self.view, budget, remaining)?;
        let looking = Looking {
            frame,
            seen,
            factor,
            middle: area.middle(),
            apart,
            left_out,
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
    ) -> Result<Writes, Error> {
        let write = |edit| self.tool().edit_dimension(d.id, edit).map_err(refused);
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
            let updated = dimension::confirmed_measures(model, &d.measures).ok_or(Error::Stale)?;
            if looking.measure(model, &updated, writing).trust != Trust::Sure {
                return Err(Error::Stale);
            }
            return write(DimensionEdit {
                measures: Some(updated),
                ..DimensionEdit::default()
            });
        }
        let Edit::EditDimension {
            decimals,
            kind: chosen,
            at_mm,
            tolerance: off,
            text,
            ..
        } = edit
        else {
            return Err(Error::Invalid);
        };
        let mut edit = DimensionEdit::default();
        let mut writing = writing;
        if let Some(decimals) = decimals {
            writing.decimals = match decimals {
                input::Precision::Digits(n) => Some(*n),
                input::Precision::Auto(_) => None,
            };
            edit.decimals = Some(writing.decimals);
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
            edit.measures = Some(updated);
        }
        let measures = edit.measures.as_ref().unwrap_or(&d.measures);
        edit.tolerance = (off.as_ref())
            .map(|value| tolerance(value, measures))
            .transpose()?;
        edit.text = text.as_ref().map(own_text);
        if let Some(at) = at_mm {
            point(sheet, *at)?;
            let center = self.center(sheet, d.view, &projection)?;
            edit.at = Some([0, 1].map(|i| fine(at[i] - center[i] - anchor[i])));
        }
        write(edit)
    }
}
