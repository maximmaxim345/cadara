//! A pick names an actual projected edge or round face. Recreate it from the
//! original and current model, including its placement path. A nearer piece
//! of geometry, a trail or an old projected line is never a substitute.
use super::{
    dimensions::{kind, own_text, tolerance, Projection},
    id, input, open_drawing, overall, point, read, refused, DataId, Edit, Editor, Error,
    ModelCache, ProjectView, Sheet, Writes,
};
use design_commands::{Selection, SelectionKind, PAGE_SIZE};
use drawing_module::tool::DimensionEdit;
use drawing_module::{Area, Dimension, ItemRef, View};
use model_cache::Contents;
use model_io::dimension::{self, Trust, Writing};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use texts::untranslated;
use uuid::Uuid;

struct Candidates {
    projection: Projection,
    center: [f64; 2],
    objects: BTreeMap<Uuid, ItemRef>,
}

fn target<'a>(sheet: &'a Sheet, edit: &Edit) -> Result<(&'a View, Option<&'a Dimension>), Error> {
    let (view, old) = match edit {
        Edit::AddDimension { view, .. } => (id(view)?, None),
        Edit::RepickDimension { dimension, .. } => {
            let key = id(dimension)?;
            let old = sheet
                .dimensions()
                .iter()
                .find(|d| d.id == key)
                .ok_or(Error::Stale)?;
            (old.view, Some(old))
        }
        _ => return Err(Error::Invalid),
    };
    let view = sheet
        .views()
        .iter()
        .find(|v| v.id == view)
        .ok_or(Error::Stale)?;
    Ok((view, old))
}

/// The kind, the decimals and the place of its number an edit asks for.
type Asked = (Option<input::Kind>, Option<u8>, Option<[f64; 2]>);

/// What `edit` asks for, in place of `old`.
fn asked(edit: &Edit, old: Option<&Dimension>) -> Result<Asked, Error> {
    match edit {
        Edit::AddDimension {
            kind,
            decimals,
            at_mm,
            ..
        } => {
            let precision = match decimals {
                Some(input::Precision::Digits(n)) => Some(*n),
                _ => None,
            };
            Ok((*kind, precision, *at_mm))
        }
        Edit::RepickDimension { kind, at_mm, .. } => {
            Ok((*kind, old.and_then(|d| d.decimals), *at_mm))
        }
        _ => Err(Error::Invalid),
    }
}

/// `new` with the tolerance and the own text `edit` gives it.
fn with_words(mut new: Dimension, edit: &Edit) -> Result<Dimension, Error> {
    let Edit::AddDimension {
        tolerance: off,
        text,
        ..
    } = edit
    else {
        return Err(Error::Invalid);
    };
    if let Some(off) = off {
        new.give(tolerance(off, &new.measures)?);
    }
    new.text = text.as_ref().and_then(own_text);
    Ok(new)
}

/// The model the planner must check before measuring an overall span.
/// Explicit selections keep their own evidence.
///
/// # Errors
/// Rejects a missing document, sheet, dimension or view.
pub fn overall_source(
    view: &ProjectView,
    document: Uuid,
    edit: &Edit,
) -> Result<Option<DataId>, Error> {
    if edit.overall().is_none() {
        return Ok(None);
    }
    let (_, drawing) = open_drawing(view, document)?;
    let sheet = drawing
        .sheet(id(edit.sheet().ok_or(Error::Invalid)?)?)
        .ok_or(Error::Stale)?;
    let (view, _) = target(sheet, edit)?;
    let (source, _) = drawing.seen(view.id).ok_or(Error::Stale)?;
    Ok(Some(source))
}

impl Editor<'_> {
    fn candidates_in(
        &self,
        sheet: &Sheet,
        view: &View,
        snapshot: Uuid,
    ) -> Result<Candidates, Error> {
        let projection = self.project(view)?;
        let items = projection.references(view.hidden)?;
        let center = self.center(sheet, view.id, &projection)?;
        let (source, _) = self.drawing.seen(view.id).ok_or(Error::Stale)?;
        let content = Contents::new(self.view).of(source).ok_or(Error::Stale)?;
        let looking = &projection.looking;
        let scope = serde_json::to_vec(&(
            self.document,
            sheet.id,
            view,
            content,
            center,
            looking.frame.right(),
            looking.frame.up(),
            looking.factor,
            self.drawing.explosion(view.id),
            self.drawing.left_out(view.id),
        ))
        .map_err(|_| Error::Failed)?;
        let scope = Uuid::new_v5(&snapshot, &scope);
        let mut objects = BTreeMap::new();
        for item in items {
            let bytes = serde_json::to_vec(&item).map_err(|_| Error::Failed)?;
            let id = Uuid::new_v5(&scope, &bytes);
            if objects.insert(id, item).is_some() {
                // Distinct projected sources produced identical evidence.
                return Err(Error::Stale);
            }
        }
        Ok(Candidates {
            projection,
            center,
            objects,
        })
    }

    fn selected(
        &self,
        sheet: &Sheet,
        view: &View,
        picks: &[Selection],
    ) -> Result<(Candidates, Vec<ItemRef>), Error> {
        let snapshot = picks.first().ok_or(Error::Invalid)?.snapshot;
        let candidates = self.candidates_in(sheet, view, snapshot)?;
        let mut items = Vec::new();
        for pick in picks {
            let item = candidates.objects.get(&pick.id).ok_or(Error::Stale)?;
            if pick.document != self.document
                || pick.snapshot != snapshot
                || pick.kind != SelectionKind::DrawingItem
                || item.path != pick.path
            {
                return Err(Error::Stale);
            }
            items.push(item.clone());
        }
        Ok((candidates, items))
    }

    pub(super) fn pick_dimension(
        &self,
        sheet: &Sheet,
        edit: &Edit,
        new_id: Uuid,
    ) -> Result<(Uuid, Writes, Value), Error> {
        let (view, old) = target(sheet, edit)?;
        let (chosen, decimals, at_mm) = asked(edit, old)?;
        let at = at_mm.map(|p| point(sheet, p)).transpose()?;
        let relative = |center: [f64; 2]| at.map(|p| [0, 1].map(|i| p[i].get() - center[i]));
        let (projection, items, center, expected) = if let Some(extent) = edit.overall() {
            if self.drawing.explosion(view.id).is_some() {
                return Err(Error::Design(
                    untranslated("Choose a view without an explosion.").to_owned(),
                ));
            }
            let projection = self.project(view)?;
            let center = self.center(sheet, view.id, &projection)?;
            let (items, span) = projection.overall(extent, relative(center))?;
            (projection, items, center, Some(span))
        } else {
            let (candidates, items) = self.selected(sheet, view, edit.selections())?;
            (candidates.projection, items, candidates.center, None)
        };
        let at = relative(center);
        let Projection {
            looking,
            model,
            size,
            ..
        } = projection;
        let flats = looking.items(&model, &items).ok_or(Error::Stale)?;
        let kinds = looking.kinds(&flats, decimals);
        let kind = expected
            .map(|_| dimension::Kind::Aligned)
            .or_else(|| chosen.map(kind))
            .or_else(|| looking.suggested(&flats, decimals, at))
            .filter(|kind| kinds.contains(kind))
            .ok_or_else(|| input(untranslated("These picks do not take a dimension of this kind. drawing_items lists the kinds each pick takes, or leave out kind.")))?;
        let measures = looking
            .measures(kind, &items, &flats, at, old.map(|d| d.at))
            .ok_or_else(|| input(untranslated("These picks have no dimension of this kind where at_mm puts it. Choose another place or another kind.")))?;
        let writing = Writing {
            unit: self.drawing.length(),
            decimals,
        };
        let read = looking.measure(&model, &measures, writing);
        let value = read.value().ok_or(Error::Stale)?;
        if read.trust != Trust::Sure
            || expected.is_some_and(|span| (span - value).abs() > overall::TOLERANCE)
        {
            return Err(Error::Stale);
        }
        let shown = |dimension: &Dimension| {
            let read = looking.read(&model, dimension, self.drawing.length());
            let mut report =
                json!({"view":view.id,"kind":format!("{kind:?}").to_lowercase(),"trust":"sure"});
            read::measurement(&mut report, kind, &read, center, dimension.at);
            report
        };
        let tool = self.tool();
        if let Some(old) = old {
            let offset = at.map(|p| read.offset(p));
            let edit = DimensionEdit {
                measures: Some(measures),
                at: offset.filter(|offset| *offset != old.at),
                ..DimensionEdit::default()
            };
            let writes = tool.edit_dimension(old.id, edit).map_err(refused)?;
            let after = tool.applied(writes.clone());
            let after = after.dimension(old.id).ok_or(Error::Failed)?;
            return Ok((old.id, writes, shown(after)));
        }
        let new = Dimension {
            id: new_id,
            view: view.id,
            measures,
            at: read.offset(read.anchor),
            decimals,
            tolerance: None,
            text: None,
        };
        let new = with_words(new, edit)?;
        let mut new = tool.settled(new).map_err(refused)?;
        // All of its words are to find room there.
        let read = looking.read(&model, &new, self.drawing.length());
        new.at = at.map_or_else(
            || {
                read.new_place(sheet, Area::around(center, size), || {
                    self.taken(sheet, view.id)
                })
            },
            |p| read.offset(p),
        );
        let report = shown(&new);
        let writes = tool.add_dimension(new).map_err(refused)?;
        Ok((new_id, writes, report))
    }
}

fn open<'a>(
    view: &'a Arc<ProjectView>,
    cache: &'a ModelCache,
    document: Uuid,
) -> Result<Editor<'a>, Error> {
    let (_, drawing) = open_drawing(view, document)?;
    Ok(Editor {
        document,
        view,
        cache,
        drawing,
    })
}

/// The host checks snapshot ownership and calls this against the pre-batch
/// view. Planning repeats the geometric lookup on the evolving replica.
///
/// # Errors
/// Rejects invalid edits and selections outside the named sheet and view.
pub fn validate_picks(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    edit: &Edit,
) -> Result<(), Error> {
    if !edit.valid() {
        return Err(Error::Invalid);
    }
    if edit.selections().is_empty() {
        return Ok(());
    }
    let editor = open(view, cache, document)?;
    let sheet = editor
        .drawing
        .sheet(id(edit.sheet().ok_or(Error::Invalid)?)?)
        .ok_or(Error::Stale)?;
    editor.pick_dimension(sheet, edit, Uuid::nil()).map(|_| ())
}

/// A page of model items visible in drawing views, with scoped selections.
///
/// # Errors
/// Returns an error for an invalid target, failed projection or oversized view.
pub fn candidates(
    view: &Arc<ProjectView>,
    cache: &ModelCache,
    document: Uuid,
    snapshot: Uuid,
    offset: usize,
) -> Result<Value, Error> {
    if snapshot.is_nil() {
        return Err(Error::Invalid);
    }
    let editor = open(view, cache, document)?;
    let mut items = Vec::new();
    let mut skip = offset;
    for sheet in editor.drawing.sheets() {
        for drawing_view in sheet.views() {
            let candidates = match editor.candidates_in(sheet, drawing_view, snapshot) {
                Ok(found) => found,
                Err(Error::Stale) => continue,
                Err(e) => return Err(e),
            };
            let Candidates {
                projection,
                center,
                objects,
            } = candidates;
            let Projection { model, looking, .. } = projection;
            for (id, item) in objects {
                let Some(flats) = looking.items(&model, std::slice::from_ref(&item)) else {
                    continue;
                };
                let [flat] = flats.as_slice() else { continue };
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                if items.len() == PAGE_SIZE {
                    return Ok(json!({"items":items,"next_offset":offset+PAGE_SIZE}));
                }
                let points = flat
                    .outline()
                    .into_iter()
                    .flatten()
                    .map(|p| [0, 1].map(|i| center[i] + p[i]));
                let bounds = Area::of(points).ok_or(Error::Failed)?;
                let kinds = looking
                    .kinds(&flats, None)
                    .iter()
                    .map(|k| format!("{k:?}").to_lowercase())
                    .collect::<Vec<_>>();
                let selection = Selection {
                    snapshot,
                    document,
                    id,
                    kind: SelectionKind::DrawingItem,
                    path: item.path,
                };
                items.push(
                    json!({"sheet":sheet.id,"view":drawing_view.id,"selection":selection,
                    "name":flat.name(),"bounds_mm":[bounds.low,bounds.high],"single_kinds":kinds}),
                );
            }
        }
    }
    Ok(json!({"items":items,"next_offset":null}))
}
