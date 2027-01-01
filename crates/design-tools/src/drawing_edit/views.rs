//! View creation and changes keep links to models, parents and inherited settings.
use super::{
    dimensions::Projection, id, input, point, refused, scale, Edit, Editor, Error, Sheet, Writes,
};
use crate::layout::{extent, lines::frame_of, model_size};
use assembly_module::AssemblyModule;
use design_commands::Limit;
use drawing_module::tool::{
    middle,
    place::{clear_place, fine, over},
    ViewEdit, SIDE_GAP,
};
use drawing_module::{Area, Cut, Direction, Drawing, Finite, Shows, Side, View};
use model_cache::{ProjectionBudget, ViewParts};
use modeling_module::{persistent_data::BuiltModel, ModelingModule};
use project::{DataId, DocumentId};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;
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

fn parts(parts: Option<&Vec<Uuid>>) -> BTreeSet<Uuid> {
    parts.into_iter().flatten().copied().collect()
}

/// Where a command cuts a view.
pub fn cut(line: [[f64; 2]; 2], flip: Option<bool>, whole: Option<&Vec<Uuid>>) -> Cut {
    Cut {
        line: line.map(|end| end.map(fine)),
        flipped: flip.unwrap_or(false),
        whole: parts(whole),
    }
}

/// How each view shows its model.
pub(super) type Projections = BTreeMap<Uuid, Projection>;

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
            return Err(input(untranslated("source_document has to be a Part or an Assembly. Find the kind of each with documents.")));
        }
        let model = self
            .cache
            .built(self.view, data)
            .map_err(|_| Error::Failed)?;
        if !model.errors.is_empty() || model.shape.faces().next().is_none() {
            return Err(Error::Design(
                untranslated("Choose a model with a completed shape.").to_owned(),
            ));
        }
        Ok((data, model))
    }

    // Each base or side uses one view from the whole drawing's export budget.
    fn check_view_limit(&self) -> Result<(), Error> {
        let sheets = self.drawing.sheets();
        let views = sheets.iter().map(|s| s.views().len()).sum::<usize>() + 1;
        if views > input::MAX_VIEWS {
            let what = untranslated("Views in one drawing");
            return Err(Limit::new(what, input::MAX_VIEWS as u64, views as u64).into());
        }
        Ok(())
    }

    /// The first sheet of an empty drawing, or one more. Each comes with a base view of a model
    /// without failures, and an assistant can't make more of them than a PDF takes.
    pub(super) fn start(&self, edit: &Edit, new_id: Uuid) -> Result<(Uuid, Uuid, Writes), Error> {
        let sheets = self.drawing.sheets().len();
        let (document, from, name) = match edit {
            Edit::StartSheet {
                source_document,
                direction,
            } if sheets == 0 => (*source_document, *direction, None),
            Edit::AddSheet {
                source_document,
                direction,
                name,
            } if sheets > 0 => (*source_document, *direction, name.as_deref()),
            _ => return Err(Error::Invalid),
        };
        if sheets >= input::MAX_SHEETS {
            let what = untranslated("Sheets in one drawing");
            return Err(Limit::new(what, input::MAX_SHEETS as u64, sheets as u64 + 1).into());
        }
        let tool = self.tool();
        tool.sheet_name(name).map_err(refused)?;
        self.check_view_limit()?;
        let base = input::base_view_id(new_id);
        for id in [new_id, base] {
            if id.is_nil() {
                return Err(Error::Invalid);
            }
            tool.check_unused(id).map_err(refused)?;
        }
        let (source, model) = self.source(document)?;
        let direction = direction(from);
        let seen = model_size(&model).map(|sides| extent(sides, direction.into()));
        let sheet = tool.new_sheet(new_id, name, seen).map_err(refused)?;
        let view = View {
            id: base,
            ..View::new(Shows::Model {
                source,
                direction,
                at: middle(&sheet),
                explosion: None,
                left_out: BTreeSet::new(),
            })
        };
        let writes = tool.add_sheet(sheet, view).map_err(refused)?;
        Ok((new_id, new_id, writes))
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
            ref left_out,
            ..
        } = base.shows
        else {
            return Err(Error::Invalid);
        };
        let model = crate::inspection::complete(self.cache, self.view, source)?;
        let placed = &model.occurrences;
        if !placed.is_empty() && placed.iter().all(|part| left_out.contains(&part.id)) {
            return Err(refused(drawing_module::tool::Refusal::NothingLeft));
        }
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
    ) -> Result<(Uuid, Writes), Error> {
        let tool = self.tool();
        let find = |id| {
            sheet
                .views()
                .iter()
                .find(|v| v.id == id)
                .ok_or(Error::Stale)
        };
        let view = match edit {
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
                View {
                    id: new_id,
                    ..View::new(Shows::Model {
                        source,
                        direction,
                        at,
                        explosion: None,
                        left_out: BTreeSet::new(),
                    })
                }
            }
            Edit::AddSide {
                parent,
                side: which,
                gap_mm,
                ..
            } => {
                self.check_view_limit()?;
                let parent = find(id(parent)?)?;
                let (source, _) = self.drawing.seen(parent.id).ok_or(Error::Stale)?;
                if self.view.owner_of(source).is_none() {
                    return Err(input(untranslated(
                        "The document this view shows was removed, so no side view can follow it.",
                    )));
                }
                // Making room for it moves other views, which this command never does.
                let gap = fine(gap_mm.unwrap_or(SIDE_GAP));
                tool.side_view(new_id, parent.id, side(*which), gap)
                    .map_err(refused)?
            }
            Edit::AddSection { .. } => return self.section(sheet, edit, new_id),
            Edit::DeleteView { view, .. } => {
                let id = find(id(view)?)?.id;
                return Ok((id, tool.remove_view(id).map_err(refused)?));
            }
            Edit::SetExplosion {
                view,
                source_document,
                explosion,
                ..
            } => {
                let old = find(id(view)?)?;
                let Shows::Model { source, .. } = old.shows else {
                    return Err(input(untranslated("A side view follows its base view. Set the exploded view on the base view.")));
                };
                if self.primary(*source_document)? != source {
                    return Err(Error::Stale);
                }
                if self
                    .view
                    .open_data_by_id::<AssemblyModule>(source)
                    .is_none()
                {
                    return Err(input(untranslated(
                        "Only a view of an Assembly shows an exploded view.",
                    )));
                }
                let edit = ViewEdit {
                    explosion: Some(explosion.id()),
                    ..ViewEdit::default()
                };
                return Ok((old.id, tool.edit_view(old.id, edit).map_err(refused)?));
            }
            Edit::EditView { view, .. } => {
                let old = find(id(view)?)?;
                let edit = self.view_edit(sheet, old, edit)?;
                return Ok((old.id, tool.edit_view(old.id, edit).map_err(refused)?));
            }
            _ => return Err(Error::Invalid),
        };
        let writes = tool.add_view(sheet.id, view, None).map_err(refused)?;
        Ok((new_id, writes))
    }

    /// A new section, which has to cut something.
    fn section(&self, sheet: &Sheet, edit: &Edit, new_id: Uuid) -> Result<(Uuid, Writes), Error> {
        let Edit::AddSection {
            parent,
            line_mm,
            flip,
            whole,
            at_mm,
            ..
        } = edit
        else {
            return Err(Error::Invalid);
        };
        self.check_view_limit()?;
        let parent = id(parent)?;
        if !sheet.views().iter().any(|view| view.id == parent) {
            return Err(Error::Stale);
        }
        let (source, _) = self.drawing.seen(parent).ok_or(Error::Stale)?;
        if self.view.owner_of(source).is_none() {
            return Err(Error::Invalid);
        }
        let cut = cut(*line_mm, *flip, whole.as_ref());
        self.check_placed(source, &cut.whole)?;
        let tool = self.tool();
        let mut view = tool.section_view(new_id, parent, cut).map_err(refused)?;
        let writes = tool.add_view(sheet.id, view.clone(), None);
        let tried = tool.applied(writes.map_err(refused)?);
        let with_it = Editor {
            drawing: &tried,
            ..*self
        };
        let new = with_it.project(&view)?.size;
        let place = if let Some(at) = at_mm {
            point(sheet, *at)?
        } else {
            let views = sheet.views().iter();
            let projections: Projections = views
                .filter_map(|view| Some((view.id, self.project(view).ok()?)))
                .collect();
            let mut marks = self.marks(sheet, &self.areas(sheet, &projections), &projections);
            marks.extend(self.lists_taken(sheet));
            let size_of = |_: &Drawing, view: &View| {
                let known = projections.get(&view.id);
                known.map_or(if view.id == new_id { new } else { [0.; 2] }, |p| p.size)
            };
            tool.section_place(&view, &size_of, &marks)
                .ok_or(Error::Stale)?
        };
        if let Shows::Section { at, .. } = &mut view.shows {
            *at = place;
        }
        let writes = tool.add_view(sheet.id, view, None).map_err(refused)?;
        Ok((new_id, writes))
    }

    /// Refuses `parts` that the assembly `source` does not place.
    fn check_placed(&self, source: DataId, parts: &BTreeSet<Uuid>) -> Result<(), Error> {
        if parts.is_empty() {
            return Ok(());
        }
        let model = crate::inspection::complete(self.cache, self.view, source)?;
        let known = |id: &Uuid| model.occurrences.iter().any(|part| part.id == *id);
        parts.iter().all(known).then_some(()).ok_or(Error::Stale)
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
            .drawing_projection(self.view, source, &ViewParts::All, frame, false)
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
        let areas = self.areas(sheet, &projections);
        if areas.len() != projections.len() {
            return Err(Error::Stale);
        }
        let taken: Vec<_> = areas.iter().map(|(_, area)| *area).collect();
        let mut marks = self.marks(sheet, &areas, &projections);
        marks.extend(self.lists_taken(sheet));
        let at = clear_place(sheet, &taken, &marks, size).map(fine);
        let bounds = Area::around(at.map(Finite::get), size);
        if over(sheet, &bounds).is_some() || taken.iter().chain(&marks).any(|a| a.overlaps(&bounds))
        {
            return Err(Error::Design(
                untranslated(
                    "No clear place for this view. Change the scale, move a view or supply at_mm.",
                )
                .to_owned(),
            ));
        }
        Ok(at)
    }

    /// What the views of `sheet` take of it, one without a projection only a point.
    pub(super) fn areas(&self, sheet: &Sheet, projections: &Projections) -> Vec<(Uuid, Area)> {
        self.tool().areas(sheet.id, &|_, view| {
            (projections.get(&view.id)).map_or([0.; 2], |projection| projection.size)
        })
    }

    pub(super) fn marks(
        &self,
        sheet: &Sheet,
        areas: &[(Uuid, Area)],
        projections: &Projections,
    ) -> Vec<Area> {
        let middle = |view| Some(projections.get(&view)?.looking.middle);
        model_io::sheet::marks(self.drawing, sheet, areas, middle, |d| {
            let Projection { model, looking, .. } = projections.get(&d.view)?;
            let measured = looking.read(model, d, self.drawing.length());
            Some(measured.mark(d.at.map(Finite::get)))
        })
    }

    /// Those of the views of `sheet` whose model is there.
    pub(super) fn projections(&self, sheet: &Sheet) -> Projections {
        (sheet.views().iter())
            .filter_map(|view| Some((view.id, self.project(view).ok()?)))
            .collect()
    }

    /// What the number of a new dimension of the view `own` keeps clear of on `sheet`. A view
    /// whose model is missing takes nothing.
    pub(super) fn taken(&self, sheet: &Sheet, own: Uuid) -> Vec<Area> {
        let projections = self.projections(sheet);
        let areas = self.areas(sheet, &projections);
        let mut taken = self.marks(sheet, &areas, &projections);
        let others = areas.into_iter().filter(|(id, _)| *id != own);
        taken.extend(others.map(|(_, area)| area));
        taken.extend(self.lists_taken(sheet));
        taken
    }

    /// The fields an edit of the view `old` names. The tool refuses those it does not have.
    fn view_edit(&self, sheet: &Sheet, old: &View, edit: &Edit) -> Result<ViewEdit, Error> {
        let Edit::EditView {
            source_document,
            direction: from,
            explosion,
            left_out,
            at_mm,
            side: which,
            gap_mm,
            line_mm,
            flip,
            whole,
            scale: ratio,
            hidden,
            tangent,
            centers,
            center_lines,
            ..
        } = edit
        else {
            return Err(Error::Invalid);
        };
        // Fields of the two kinds of view don't mix, which counts before the model is built.
        if source_document.is_some()
            && (old.parent().is_some() || which.is_some() || gap_mm.is_some())
        {
            return Err(input(untranslated("source_document goes with a base view alone. A side view shows what its base view shows, so change that one.")));
        }
        let source = source_document.map(|document| self.source(document));
        let ratio = ratio.map(|ratio| match ratio {
            input::ViewScale::Ratio(s) => scale(s).map(Some),
            input::ViewScale::Inherit(_) => Ok(None),
        });
        let source = source.transpose()?;
        if let Some(left_out) = left_out.as_ref().filter(|parts| !parts.is_empty()) {
            let model = match (&source, &old.shows) {
                (Some((_, model)), _) => Arc::clone(model),
                (None, Shows::Model { source, .. }) => {
                    crate::inspection::complete(self.cache, self.view, *source)?
                }
                (None, Shows::Side { .. } | Shows::Section { .. }) => return Err(input(untranslated(
                    "A side view or a section leaves out what its base view leaves out. Change the base view.",
                ))),
            };
            let known = |id: &Uuid| model.occurrences.iter().any(|part| part.id == *id);
            if !left_out.iter().all(known) {
                return Err(Error::Stale);
            }
        }
        // The parts of a side view and of a section are those of the view they belong to.
        if left_out.is_some() && old.parent().is_some() {
            return Err(input(untranslated("A side view or a section leaves out what its base view leaves out. Change the base view.")));
        }
        let source = source.map(|(source, _)| source);
        let shown = left_out.as_ref().map(|left_out| {
            let left_out = parts(Some(left_out));
            self.tool().leaving_out(old.id, source, &left_out)
        });
        if let Some(whole) = whole {
            let (source, _) = self.drawing.seen(old.id).ok_or(Error::Stale)?;
            self.check_placed(source, &parts(Some(whole)))?;
        }
        Ok(ViewEdit {
            source,
            parts: shown.unwrap_or_default(),
            explosion: explosion.map(input::Explosion::id),
            direction: from.map(direction),
            at: at_mm.map(|at| point(sheet, at)).transpose()?,
            side: which.map(side),
            gap: gap_mm.map(fine),
            cut_line: line_mm.map(|line| line.map(|end| end.map(fine))),
            flipped: *flip,
            whole: (whole.as_ref())
                .map_or_default(|whole| self.tool().keeping_whole(old.id, &parts(Some(whole)))),
            scale: ratio.transpose()?,
            hidden: *hidden,
            smooth: *tangent,
            centers: *centers,
            axes: *center_lines,
        })
    }
}
