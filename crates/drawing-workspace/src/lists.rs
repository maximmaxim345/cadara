//! The parts lists of the sheets: what each lists, and where its numbers go around the view.

use crate::lines::{Lines, Picture, Subject};
use crate::sheet_view::{PlacedBalloon, PlacedList, PlacedView, Shown};
use assembly_module::AssemblyModule;
use design_tools::layout::parts::{counted, numbers_on_view, rows};
use drawing_module::tool::Refusal;
use drawing_module::{Area, Drawing, Finite, Part, PartsTable, Sheet};
use model_cache::{ModelCache, PartQuantity, PartsListError, Soon};
use model_io::balloons::{on_sheet, Balloon, Laid, Shown as Seen};
use model_io::parts_table::{Row, Table};
use project::{DataId, ProjectView};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use uuid::Uuid;
use view_lines::ViewLine;

/// How many of each part an assembly takes.
#[derive(Debug)]
struct Counted {
    /// The project it was counted in.
    view: Weak<ProjectView>,
    quantities: Result<Vec<PartQuantity>, PartsListError>,
    /// The assembly is built anew, and these are of the one before.
    waiting: bool,
}

/// What a list showed last.
#[derive(Debug, Default)]
struct Kept {
    view: Weak<ProjectView>,
    list: Option<PartsTable>,
    quantities: Vec<PartQuantity>,
    rows: Vec<Row>,
    /// The lines whose solids have the `numbers`.
    lines: Weak<Vec<ViewLine>>,
    numbers: Vec<Option<u32>>,
    drawn: Option<(Table, Arc<Picture>)>,
}

/// A list, the number of the part of each solid in the lines of its view, and where that view lies.
type ListAround = (PartsTable, Vec<Option<u32>>, Option<(Laid, [f64; 2])>);

/// What the numbers around the views of a sheet are placed by.
#[derive(Debug, Clone, PartialEq)]
struct Around {
    lists: Vec<ListAround>,
    tables: Vec<Table>,
    areas: Vec<(Uuid, Area)>,
    marks: Vec<Area>,
}

#[derive(Debug, Default)]
struct Arranged {
    around: Option<Around>,
    lines: Vec<Weak<Vec<ViewLine>>>,
    balloons: Vec<Vec<Balloon>>,
}

#[derive(Debug)]
pub struct Lists {
    cache: Arc<ModelCache>,
    counted: HashMap<DataId, Counted>,
    kept: HashMap<Uuid, Kept>,
    /// By sheet.
    arranged: HashMap<Uuid, Arranged>,
}

fn is_same<T>(kept: &Weak<T>, now: &Arc<T>) -> bool {
    std::ptr::eq(kept.as_ptr(), Arc::as_ptr(now))
}

impl Lists {
    pub fn new(cache: Arc<ModelCache>) -> Self {
        Self {
            cache,
            counted: HashMap::new(),
            kept: HashMap::new(),
            arranged: HashMap::new(),
        }
    }

    /// Counts the parts of the assembly `source` again once the project changed.
    pub fn count(&mut self, view: &Arc<ProjectView>, source: DataId) {
        let known = self.counted.get(&source);
        if known.is_some_and(|known| !known.waiting && is_same(&known.view, view)) {
            return;
        }
        let quantities = self.cache.parts_list(view, source);
        let waiting = quantities == Err(PartsListError::Building);
        let new = Counted {
            view: Arc::downgrade(view),
            quantities,
            waiting,
        };
        match self.counted.get_mut(&source) {
            // Those of before stand in for the ones being built.
            Some(known) if waiting => known.waiting = true,
            _ => {
                self.counted.insert(source, new);
            }
        }
    }

    /// The parts of the assembly `source` as they were counted last.
    ///
    /// # Errors
    /// Returns why there are none.
    pub fn parts(&self, view: &ProjectView, source: DataId) -> Result<Vec<Part>, String> {
        if view.open_data_by_id::<AssemblyModule>(source).is_none() {
            return Err(Refusal::NoParts.text().to_owned());
        }
        let known = self.counted.get(&source);
        let quantities = known.map_or(&Err(PartsListError::Building), |known| &known.quantities);
        match quantities {
            Ok(quantities) if quantities.is_empty() => Err(Refusal::NoParts.text().to_owned()),
            Ok(quantities) => Ok(counted(quantities)),
            Err(why) => Err(why.to_string()),
        }
    }

    /// Whether the parts of an assembly are still being counted.
    pub fn waits(&self) -> bool {
        self.counted.values().any(|counted| counted.waiting)
    }

    /// Forgets every list but those `shown`.
    pub fn keep(&mut self, shown: impl Fn(Uuid) -> bool) {
        self.kept.retain(|id, _| shown(*id));
    }

    /// What the lists of the sheet `sheet` took of it last with their numbers.
    pub fn taken(&self, sheet: Uuid) -> Vec<Area> {
        let Some(arranged) = self.arranged.get(&sheet) else {
            return Vec::new();
        };
        let Some(around) = &arranged.around else {
            return Vec::new();
        };
        let places = around.lists.iter().zip(&arranged.balloons);
        let balloons = places.filter_map(|((_, _, laid), balloons)| {
            let (_, at) = (*laid)?;
            Some(balloons.iter().map(move |balloon| balloon.area(at)))
        });
        let tables = around.tables.iter().flat_map(|table| table.areas.clone());
        tables.chain(balloons.flatten()).collect()
    }

    /// The table of `list` with what draws it, and why it has no rows. The numbers of the parts in
    /// `shown`, the lines of its view, go into what it keeps.
    fn read(
        &mut self,
        view: &Arc<ProjectView>,
        drawing: &Drawing,
        sheet: &Sheet,
        list: &PartsTable,
        lines: &Lines,
    ) -> (Table, Arc<Picture>, Option<String>) {
        let source = drawing.seen(list.view).map(|(source, _)| source);
        if let Some(source) = source {
            self.count(view, source);
        }
        let why = source.map_or_else(
            || Some(Refusal::NoParts.text().to_owned()),
            |source| self.parts(view, source).err(),
        );
        let quantities = source.and_then(|source| self.counted.get(&source));
        let quantities = quantities.and_then(|counted| counted.quantities.as_ref().ok());
        let kept = self.kept.entry(list.id).or_default();
        let is_new = !is_same(&kept.view, view)
            || kept.list.as_ref() != Some(list)
            || quantities != Some(&kept.quantities);
        if let Some((source, quantities)) = source.zip(quantities).filter(|_| is_new) {
            if let Soon::Built(Ok(model)) = self.cache.built_now(view, source) {
                kept.rows = rows(view, source, &model, list, quantities);
                kept.view = Arc::downgrade(view);
                kept.list = Some(list.clone());
                kept.quantities.clone_from(quantities);
                kept.lines = Weak::new();
            }
        }
        kept.number(view, drawing, list, lines);
        let table = why.as_ref().map_or_else(
            || Table::of(sheet, &kept.rows, list.at),
            |why| Table::without_rows(sheet, why, list.at),
        );
        let picture = match &kept.drawn {
            Some((drawn, picture)) if *drawn == table => Arc::clone(picture),
            _ => {
                let picture = Arc::new(Picture::of_lines(&table.lines));
                kept.drawn = Some((table.clone(), Arc::clone(&picture)));
                picture
            }
        };
        (table, picture, why)
    }

    /// The lists of `sheet` of `drawing`, whose numbers go onto its `views`.
    pub fn lay(
        &mut self,
        view: &Arc<ProjectView>,
        drawing: &Drawing,
        sheet: &Sheet,
        lines: &Lines,
        views: &mut [PlacedView],
    ) -> Vec<PlacedList> {
        let lists = sheet.parts_tables();
        if lists.is_empty() {
            self.arranged.remove(&sheet.id);
            return Vec::new();
        }
        let read = lists.iter();
        let read: Vec<_> = read
            .map(|list| self.read(view, drawing, sheet, list, lines))
            .collect();
        let areas: Vec<_> = (views.iter())
            .map(|view| (view.id, Area::around(view.at, view.size)))
            .collect();
        let middle = |id| {
            let (_, view) = drawing.view(id)?;
            lines.middle_of(&Subject::of(drawing, view)?)
        };
        let marks = model_io::sheet::marks(drawing, sheet, &areas, middle, |of| {
            let mut placed = views.iter().flat_map(|view| &view.dimensions);
            let placed = placed.find(|placed| placed.id == of.id)?;
            Some(placed.measured.mark(of.at.map(Finite::get)))
        });
        let mut shown_lines = Vec::new();
        let around = Around {
            lists: (lists.iter())
                .map(|list| {
                    let shown = Self::laid(drawing, list, lines, views);
                    let numbers = self.kept.get(&list.id);
                    let numbers = numbers.map_or_default(|kept| kept.numbers.clone());
                    let laid = shown.as_ref().map(|(_, laid, at)| (*laid, *at));
                    shown_lines.push(shown.map(|(lines, ..)| lines));
                    (list.clone(), numbers, laid)
                })
                .collect(),
            tables: read.iter().map(|(table, ..)| table.clone()).collect(),
            areas,
            marks,
        };
        let arranged = self.arranged.entry(sheet.id).or_default();
        // The numbers stay where they are until the new lines land.
        let waits = arranged.balloons.len() == lists.len()
            && (lists.iter().zip(&read)).any(|(list, (.., why))| {
                // Without parts there are no lines to wait for.
                why.is_none() && Self::awaited(drawing, list, lines)
            });
        let same = || {
            let same_lines = (shown_lines.iter().zip(&arranged.lines))
                .all(|(now, kept)| now.as_ref().is_none_or(|now| is_same(kept, now)));
            arranged.lines.len() == shown_lines.len()
                && same_lines
                && arranged.around.as_ref() == Some(&around)
        };
        if !waits && !same() {
            let shown: Vec<_> = (around.lists.iter().zip(&around.tables).zip(&shown_lines))
                .map(|(((list, numbers, laid), table), lines)| {
                    let shown = laid.zip(lines.as_ref()).map(|((laid, at), lines)| Seen {
                        lines,
                        numbers,
                        laid,
                        at,
                    });
                    (list, table, shown)
                })
                .collect();
            arranged.balloons = on_sheet(sheet, &shown, &around.areas, &around.marks);
            arranged.lines = (shown_lines.iter())
                .map(|lines| lines.as_ref().map_or_default(Arc::downgrade))
                .collect();
            arranged.around = Some(around);
        }
        for (list, balloons) in lists.iter().zip(&arranged.balloons) {
            let mut shown = views.iter_mut();
            // One without lines has no numbers, also while the numbers of another view wait.
            let Some(view) = shown.find(|view| view.id == list.view && view.picture.0.is_some())
            else {
                continue;
            };
            view.balloons = (balloons.iter())
                .map(|balloon| PlacedBalloon::new(list.id, *balloon))
                .collect();
        }
        (lists.iter().zip(read))
            .map(|(list, (table, picture, why))| PlacedList {
                id: list.id,
                view: list.view,
                by: [0.0; 2],
                table,
                picture: Shown(Some(picture)),
                why,
            })
            .collect()
    }

    /// Whether the lines of the view of `list` are still worked out. A view that shows nothing gets none.
    fn awaited(drawing: &Drawing, list: &PartsTable, lines: &Lines) -> bool {
        let view = drawing.view(list.view);
        let subject = view.and_then(|(_, view)| Subject::of(drawing, view));
        subject.is_some_and(|subject| matches!(lines.settled(&subject), Ok((None, _))))
    }

    /// The lines of the view of `list` and how they lie, `None` until they are there.
    fn laid(
        drawing: &Drawing,
        list: &PartsTable,
        lines: &Lines,
        views: &[PlacedView],
    ) -> Option<(Arc<Vec<ViewLine>>, Laid, [f64; 2])> {
        let (_, view) = drawing.view(list.view)?;
        let subject = Subject::of(drawing, view)?;
        let placed = views.iter().find(|placed| placed.id == list.view)?;
        let laid = Laid {
            middle: lines.middle_of(&subject)?,
            factor: drawing.scale_of(list.view)?.factor(),
            size: placed.size,
        };
        Some((lines.settled(&subject).ok()?.0?, laid, placed.at))
    }
}

impl Kept {
    /// Finds out which number the part of each solid has in the settled lines of the view.
    fn number(
        &mut self,
        view: &Arc<ProjectView>,
        drawing: &Drawing,
        list: &PartsTable,
        lines: &Lines,
    ) {
        let numbers = || {
            let (_, on) = drawing.view(list.view)?;
            let subject = Subject::of(drawing, on)?;
            let shown = lines.settled(&subject).ok()?.0?;
            if is_same(&self.lines, &shown) {
                return None;
            }
            let (model, _) = lines.looking(&subject, drawing.scale_of(list.view)?)?;
            let parts = subject.parts();
            let numbers =
                numbers_on_view(view, subject.source, &model, &parts, list, &self.quantities);
            Some((Arc::downgrade(&shown), numbers))
        };
        if let Some((lines, numbers)) = numbers() {
            self.lines = lines;
            self.numbers = numbers;
        }
    }
}
