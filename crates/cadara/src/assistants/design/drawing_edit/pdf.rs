//! Rebuild every view from the committed model and use the desktop sheet layout.
use super::{DataId, DocumentId, DrawingModule, Editor, Error, Finite, ModelCache, ProjectView};
use drawing_workspace::{page_of, Written};
use model_io::dimension::{Trust, Writing};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use uuid::Uuid;

/// Export every sheet, refusing incomplete sources and unconfirmed dimensions.
///
/// # Errors
/// Returns an error if a sheet or one of its views cannot be reproduced.
pub fn pdf(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    check_source: impl Fn(DataId) -> Result<(), Error>,
) -> Result<Vec<u8>, Error> {
    let doc = view
        .open_document(DocumentId::from_uuid(document))
        .ok_or(Error::Stale)?;
    let drawing = view
        .open_data_by_id::<DrawingModule>(doc.primary())
        .ok_or(Error::Invalid)?
        .persistent;
    let editor = Editor {
        document,
        view,
        cache,
        drawing,
    };
    let name = doc.name();
    let mut pages = Vec::new();
    let mut checked = BTreeSet::new();
    if drawing.sheets().is_empty() {
        return Err(Error::Invalid);
    }
    if drawing.sheets().len() > 32
        || drawing
            .sheets()
            .iter()
            .map(|s| s.views().len())
            .sum::<usize>()
            > 128
    {
        return Err(Error::TooLarge);
    }
    for sheet in drawing.sheets() {
        if sheet.views().is_empty() {
            return Err(Error::Invalid);
        }
        let mut projections = BTreeMap::new();
        let mut views = Vec::new();
        for v in sheet.views() {
            let (source, _) = drawing.seen(v.id).ok_or(Error::Stale)?;
            if checked.insert(source) {
                check_source(source)?;
            }
            let p = editor.project(v)?;
            views.push((v, Arc::clone(&p.lines)));
            projections.insert(v.id, p);
        }
        let mut written = Written::default();
        for d in sheet.dimensions() {
            let p = projections.get(&d.view).ok_or(Error::Stale)?;
            let measured = p.looking.measure(
                &p.model,
                &d.measures,
                Writing {
                    unit: drawing.length(),
                    decimals: d.decimals,
                },
            );
            if !matches!(measured.trust, Trust::Sure) {
                return Err(Error::Design(
                    texts::untranslated(
                        "Check lost or repaired dimensions in the drawing before exporting.",
                    )
                    .to_owned(),
                ));
            }
            written
                .marks
                .push((d.view, measured.mark(d.at.map(Finite::get))));
        }
        for note in sheet.notes() {
            written
                .notes
                .extend(model_io::sheet::note(note, note.at.map(Finite::get)));
        }
        let page = page_of(drawing, sheet, &views, written, &name, |v| {
            projections[&v.id].size
        });
        pages.push(page);
    }
    model_io::page::pdf(&pages, &name).map_err(|_| Error::Failed)
}
