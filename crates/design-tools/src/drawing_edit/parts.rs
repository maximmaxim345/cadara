//! The parts list of an assembly on a sheet, with its rows and the numbers on its view.
use super::{fine, id, input, open_drawing, point, refused, Edit, Editor, Error, Sheet, Writes};
use crate::layout::lines::Subject;
use crate::layout::parts::{counted, numbers_on_view, rows};
use assembly_module::build::BuiltAssembly;
use assembly_module::AssemblyModule;
use design_commands::sentence;
use drawing_module::tool::{PartsTableEdit, Refusal};
use drawing_module::{Area, DrawingTransaction, Finite, PartNumber, PartsTable, PartsTableChange};
use model_cache::{ModelCache, PartQuantity};
use model_io::balloons::{on_sheet, Balloon, Laid, Shown};
use model_io::parts_table::{Row, Table};
use project::{DataId, ProjectView};
use std::sync::Arc;
use uuid::Uuid;

/// A parts list as it lies on its sheet.
#[derive(Debug, Clone)]
pub struct Listed {
    pub id: Uuid,
    pub view: Uuid,
    /// In the order of their numbers.
    pub rows: Vec<Row>,
    pub table: Table,
    /// Placed from the middle of the view.
    pub balloons: Vec<Balloon>,
    /// Where the middle of the view lies.
    pub at: [f64; 2],
}

impl Editor<'_> {
    /// The parts of the assembly `source` with how many of each it takes.
    fn quantities(&self, source: DataId) -> Result<(Arc<BuiltAssembly>, Vec<PartQuantity>), Error> {
        let assembly = self.view.open_data_by_id::<AssemblyModule>(source);
        if assembly.is_none() {
            return Err(refused(Refusal::NoParts));
        }
        let built = crate::assembly_edit::build(self.cache, self.view, source)?;
        let quantities = (self.cache).count_parts(self.view, source, &built);
        let quantities = quantities.map_err(|why| {
            let name = why.name();
            Error::Design(sentence(&why.to_string(), name))
        })?;
        Ok((built, quantities))
    }

    pub(super) fn parts_list_changes(
        &self,
        sheet: &Sheet,
        edit: &Edit,
        new_id: Uuid,
    ) -> Result<(Uuid, Writes), Error> {
        let tool = self.tool();
        let list = match edit {
            Edit::AddPartsList {
                view,
                at_mm,
                balloons,
                ..
            } => {
                let view = id(view)?;
                if !sheet.views().iter().any(|on| on.id == view) {
                    return Err(Error::Stale);
                }
                let of = tool.check_listable(view).map_err(refused)?;
                let (source, _) = self.drawing.seen(of).ok_or(Error::Stale)?;
                let parts = counted(&self.quantities(source)?.1);
                let at = match at_mm {
                    Some(at) => Some(point(sheet, *at)?),
                    None => self.list_place(sheet, parts.len()),
                };
                let edit = PartsTableEdit {
                    at: Some(at),
                    balloons: *balloons,
                    ..PartsTableEdit::default()
                };
                let writes = tool.add_parts_table(new_id, of, &edit, &parts);
                return Ok((new_id, writes.map_err(refused)?));
            }
            Edit::EditPartsList { parts_list, .. } | Edit::DeletePartsList { parts_list, .. } => {
                let list = id(parts_list)?;
                let mut lists = sheet.parts_tables().iter();
                lists.find(|on| on.id == list).ok_or(Error::Stale)?
            }
            _ => return Err(Error::Invalid),
        };
        let Edit::EditPartsList {
            at_mm,
            balloons,
            balloon,
            ..
        } = edit
        else {
            let writes = tool.remove_parts_table(list.id);
            return Ok((list.id, writes.map_err(refused)?));
        };
        let on = |place: input::BasePlace| match place {
            input::BasePlace::Point(at) => point(sheet, at).map(Some),
            input::BasePlace::Auto(_) => Ok(None),
        };
        let balloon = balloon.map(|balloon| {
            let Some(at) = on(balloon.at_mm)? else {
                return Ok::<_, Error>((balloon.number, None));
            };
            let (_, view) = self.drawing.view(list.view).ok_or(Error::Stale)?;
            let center = self.center(sheet, list.view, &self.project(view)?)?;
            let from_view = [0, 1].map(|axis| fine(at[axis].get() - center[axis]));
            Ok((balloon.number, Some(from_view)))
        });
        let edit = PartsTableEdit {
            at: at_mm.map(on).transpose()?,
            balloons: *balloons,
            placed: balloon.transpose()?.into_iter().collect(),
        };
        // An assembly that does not build now has no parts to number, and its list still moves.
        let (source, _) = self.drawing.seen(list.view).ok_or(Error::Stale)?;
        let parts = (self.quantities(source)).map_or_default(|(_, parts)| counted(&parts));
        let writes = tool.edit_parts_table(list.id, edit, &parts);
        Ok((list.id, writes.map_err(refused)?))
    }

    /// Where a new list of so many `rows` goes on `sheet` as [`Table::free_place`] has it.
    fn list_place(&self, sheet: &Sheet, rows: usize) -> Option<[Finite; 2]> {
        let projections = self.projections(sheet);
        let areas = self.areas(sheet, &projections);
        let mut marks = self.marks(sheet, &areas, &projections);
        marks.extend(self.lists_taken(sheet));
        let views: Vec<_> = areas.iter().map(|(_, area)| *area).collect();
        Table::free_place(sheet, rows, &views, &marks)
    }

    /// What the parts lists of `sheet` and their numbers take of it, nothing while one of their
    /// assemblies does not build.
    pub(super) fn lists_taken(&self, sheet: &Sheet) -> Vec<Area> {
        let listed = self.all_listed(sheet).unwrap_or_default();
        (listed.iter())
            .flat_map(|list| {
                let numbers = list.balloons.iter().map(|balloon| balloon.area(list.at));
                (list.table.areas.iter().copied()).chain(numbers)
            })
            .collect()
    }

    /// `list` of `sheet` as it lies there.
    pub(super) fn listed(&self, sheet: &Sheet, list: &PartsTable) -> Result<Listed, Error> {
        let mut all = self.all_listed(sheet)?;
        let at = all.iter().position(|on| on.id == list.id);
        Ok(all.swap_remove(at.ok_or(Error::Failed)?))
    }

    /// The parts lists of `sheet` as they lie there.
    ///
    /// They are laid out together, since the numbers of one keep clear of the others.
    pub(super) fn all_listed(&self, sheet: &Sheet) -> Result<Vec<Listed>, Error> {
        let lists = sheet.parts_tables();
        if lists.is_empty() {
            return Ok(Vec::new());
        }
        let projections = self.projections(sheet);
        let areas = self.areas(sheet, &projections);
        let marks = self.marks(sheet, &areas, &projections);
        let mut known = Vec::new();
        for list in lists {
            let (source, _) = self.drawing.seen(list.view).ok_or(Error::Stale)?;
            let (built, quantities) = self.quantities(source)?;
            let rows = rows(self.view, source, &built.model, list, &quantities);
            let table = Table::of(sheet, &rows, list.at);
            let subject = (self.drawing.view(list.view))
                .and_then(|(_, view)| Subject::of(self.drawing, view));
            let shown = projections.get(&list.view).zip(subject);
            let numbers = shown.map_or_default(|(shown, subject)| {
                let parts = subject.parts();
                numbers_on_view(self.view, source, &shown.model, &parts, list, &quantities)
            });
            known.push((list, rows, table, numbers));
        }
        let place = |view| {
            let (_, area) = areas.iter().find(|(id, _)| *id == view)?;
            Some(area.middle())
        };
        let shown: Vec<_> = (known.iter())
            .map(|(list, _, table, numbers)| {
                let shown = projections.get(&list.view).zip(place(list.view));
                let shown = shown.map(|(projection, at)| Shown {
                    lines: &projection.lines,
                    numbers,
                    laid: Laid {
                        middle: projection.looking.middle,
                        factor: projection.looking.factor,
                        size: projection.size,
                    },
                    at,
                });
                (*list, table, shown)
            })
            .collect();
        let balloons = on_sheet(sheet, &shown, &areas, &marks);
        let listed = known.into_iter().zip(balloons);
        Ok(listed
            .map(|((list, rows, table, _), balloons)| Listed {
                id: list.id,
                view: list.view,
                rows,
                table,
                balloons,
                at: place(list.view).unwrap_or_default(),
            })
            .collect())
    }
}

/// The parts lists of the sheet `sheet` of a drawing as they lie on it.
///
/// # Errors
/// Returns an error if the document or the sheet is missing, or if an assembly has no reliable
/// quantities.
pub fn parts_lists(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    sheet: Uuid,
) -> Result<Vec<Listed>, Error> {
    let (_, drawing) = open_drawing(view, document)?;
    let editor = Editor {
        document,
        view,
        cache,
        drawing,
    };
    editor.all_listed(drawing.sheet(sheet).ok_or(Error::Stale)?)
}

/// Whether each number `writes` give a part in the parts lists of `document` is the one the list
/// has for it: that of a part of its assembly now which none saved yet.
#[must_use]
pub fn gives_free_numbers<'a>(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    writes: impl IntoIterator<Item = &'a DrawingTransaction>,
) -> bool {
    let Ok((_, drawing)) = open_drawing(view, document) else {
        return false;
    };
    let editor = Editor {
        document,
        view,
        cache,
        drawing,
    };
    let free = |list: &PartsTable, given: &[PartNumber]| {
        let (source, _) = drawing.seen(list.view)?;
        let (_, parts) = editor.quantities(source).ok()?;
        Some(list.unsaved(&counted(&parts)) == given)
    };
    writes.into_iter().all(|write| {
        let free = match write {
            DrawingTransaction::AddPartsTable(list) => {
                free(&PartsTable::new(list.id, list.view), &list.numbers)
            }
            DrawingTransaction::EditPartsTable {
                id,
                change: PartsTableChange::GiveNumbers(given),
            } => drawing.parts_table(*id).and_then(|list| free(list, given)),
            _ => Some(true),
        };
        free == Some(true)
    })
}
