//! Rebuild every view from the committed model and use the desktop sheet layout.
use super::{drawing_edit, DocumentId, DrawingModule, Error, ModelCache, ProjectView};
use drawing_module::{Drawing, Finite, Sheet};
use drawing_workspace::{page_of, Written};
use model_cache::ProjectionBudget;
use model_io::dimension::Trust;
use model_io::page::Page;
use project::DataId;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

texts::area!(drawing_words, "drawing");

const MAX_VIEWS: usize = 128;
/// Straight pieces of line in all views. An assembly with threads has tens of thousands per view.
pub(super) const MAX_SEGMENTS: usize = 1_048_576;
/// How many of the views a refusal lists with their lines.
const LISTED_VIEWS: usize = 4;
pub(super) const MAX_CHARACTERS: usize = 16_384;

/// One allowance for the entire request, including pages kept for the PDF.
struct Budget {
    projection: ProjectionBudget,
    segments: usize,
    annotations: usize,
    characters: usize,
}

impl Budget {
    fn text(&mut self, words: &str) -> Result<(), Error> {
        let count = words.chars().take(self.characters + 1).count();
        self.characters = self.characters.checked_sub(count).ok_or(Error::TooLarge)?;
        Ok(())
    }

    /// Check the source text before normalizing, splitting or fitting it.
    fn sheet(&mut self, sheet: &Sheet) -> Result<(), Error> {
        let lists = sheet.parts_tables().len();
        for count in [sheet.notes().len(), sheet.dimensions().len(), lists] {
            self.annotations = self.annotations.checked_sub(count).ok_or(Error::TooLarge)?;
        }
        let title = &sheet.title;
        for words in [
            &title.title,
            &title.number,
            &title.author,
            &title.date,
            &title.material,
        ] {
            self.text(words)?;
        }
        for note in sheet.notes() {
            self.text(&note.text)?;
        }
        Ok(())
    }
}

/// PNG and PDF use the same projected geometry, placed marks and title block.
pub(super) struct Pages<'a> {
    view: &'a Arc<ProjectView>,
    cache: &'a ModelCache,
    document: Uuid,
    drawing: &'a Drawing,
    name: String,
    checked: BTreeSet<DataId>,
    budget: Budget,
    /// The views so far with how many pieces of line each has.
    drawn: Vec<(usize, Uuid)>,
}

/// The refusal of a drawing whose view `last` no longer fits after those `drawn`. The `lines` it
/// draws can be too many, or the work to find them.
fn too_detailed(last: Uuid, drawn: &mut [(usize, Uuid)], lines: bool) -> Error {
    drawn.sort_unstable_by(|a, b| b.cmp(a));
    let limit = if lines {
        let most = untranslated(
            "The views drawn together have too many lines. At most this many straight pieces fit:",
        );
        format!("{most} {MAX_SEGMENTS}.")
    } else {
        untranslated("The views drawn together are too detailed.").to_owned()
    };
    let at = untranslated("No room was left for this view:");
    let help = untranslated("Put views on another sheet, leave parts out of them or show a simpler source. A smaller picture does not help.");
    let mut why = format!("{limit} {at} {last}.");
    if !drawn.is_empty() {
        let most = drawn.iter().take(LISTED_VIEWS);
        let most: Vec<_> = most
            .map(|(count, view)| format!("{view} {count}"))
            .collect();
        let costly = untranslated("The views with the most pieces before it:");
        why = format!("{why} {costly} {}.", most.join(", "));
    }
    Error::TooMuch(format!("{why} {help}"))
}

impl<'a> Pages<'a> {
    pub fn open(
        view: &'a Arc<ProjectView>,
        cache: &'a ModelCache,
        document: Uuid,
    ) -> Result<Self, Error> {
        let doc = view
            .open_document(DocumentId::from_uuid(document))
            .ok_or(Error::Stale)?;
        let drawing = view
            .open_data_by_id::<DrawingModule>(doc.primary())
            .ok_or_else(|| Error::input(design_tools::commands::NO_DRAWING))?
            .persistent;
        let mut budget = Budget {
            projection: ProjectionBudget {
                inputs: 4_000_000,
                looks: 64_000_000,
            },
            segments: MAX_SEGMENTS,
            annotations: 4096,
            characters: MAX_CHARACTERS,
        };
        let name = doc.name();
        budget.text(&name)?;
        Ok(Self {
            view,
            cache,
            document,
            drawing,
            name: name.into_owned(),
            budget,
            checked: BTreeSet::new(),
            drawn: Vec::new(),
        })
    }

    pub fn selected(mut self, id: Uuid) -> Result<Page, Error> {
        let sheet = self.drawing.sheet(id).ok_or(Error::Stale)?;
        if sheet.views().len() > MAX_VIEWS {
            return Err(Error::TooLarge);
        }
        self.page(sheet)
    }

    fn page(&mut self, sheet: &Sheet) -> Result<Page, Error> {
        let drawing = self.drawing;
        if sheet.views().is_empty() {
            return Err(Error::input(untranslated(
                "A sheet without a view cannot be drawn. Add a view first.",
            )));
        }
        self.budget.sheet(sheet)?;
        let mut projections = BTreeMap::new();
        let mut views = Vec::new();
        for v in sheet.views() {
            let (source, _) = drawing.seen(v.id).ok_or(Error::Stale)?;
            if self.checked.insert(source) {
                design_tools::inspection::complete(self.cache, self.view, source)?;
            }
            let left = self.budget.segments;
            let p = drawing_edit::projection_bounded(
                self.view,
                self.cache,
                self.document,
                v.id,
                &mut self.budget.projection,
                &mut self.budget.segments,
            )
            .map_err(|error| match Error::from(error) {
                // Only the lines themselves have a limit to name.
                error if error.code() == "too_large" => {
                    too_detailed(v.id, &mut self.drawn, error.limit().is_some())
                }
                error => error,
            })?;
            self.drawn.push((left - self.budget.segments, v.id));
            views.push((v, Arc::clone(&p.lines)));
            projections.insert(v.id, p);
        }
        let mut written = Written::default();
        for d in sheet.dimensions() {
            let p = projections.get(&d.view).ok_or(Error::Stale)?;
            let measured = p.looking.read(&p.model, d, drawing.length());
            if !matches!(measured.trust, Trust::Sure) {
                return Err(Error::Design(
                    untranslated(
                        "Check lost or repaired dimensions in the drawing before rendering or exporting it.",
                    )
                    .to_owned(),
                ));
            }
            let mark = measured.mark(d.at.map(Finite::get));
            self.budget.text(mark.text.words())?;
            written.marks.push((d.view, mark));
        }
        for note in sheet.notes() {
            written
                .notes
                .extend(model_io::sheet::note(note, note.at.map(Finite::get)));
        }
        // Its views fit the budget by now, and each part has one row.
        for listed in drawing_edit::parts_lists(self.view, self.cache, self.document, sheet.id)? {
            for text in &listed.table.texts {
                self.budget.text(text.words())?;
            }
            if listed.table.left_over > 0 {
                let why = drawing_words::drawing_list_left_over(listed.table.left_over);
                return Err(Error::Design(why));
            }
            written.tables.push(listed.table);
            let view = listed.view;
            written
                .balloons
                .extend(listed.balloons.into_iter().map(|balloon| (view, balloon)));
        }
        Ok(page_of(drawing, sheet, &views, written, &self.name, |v| {
            projections[&v.id].size
        }))
    }
}

/// Export every sheet, refusing incomplete sources and unconfirmed dimensions.
///
/// # Errors
/// Returns an error if a sheet or one of its views cannot be reproduced.
pub fn pdf(view: &Arc<ProjectView>, cache: &ModelCache, document: Uuid) -> Result<Vec<u8>, Error> {
    let mut source = Pages::open(view, cache, document)?;
    let drawing = source.drawing;
    if drawing.sheets().is_empty() {
        return Err(Error::input(untranslated(
            "The Drawing has no sheet yet. Start one first.",
        )));
    }
    if drawing.sheets().len() > 32
        || drawing
            .sheets()
            .iter()
            .map(|s| s.views().len())
            .sum::<usize>()
            > MAX_VIEWS
    {
        return Err(Error::TooLarge);
    }
    let mut pages = Vec::new();
    for sheet in drawing.sheets() {
        pages.push(source.page(sheet)?);
    }
    model_io::page::pdf(&pages, &source.name).map_err(|_| Error::Failed)
}
