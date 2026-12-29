//! A pick names an actual projected edge or round face. Recreate it from the
//! original and current model, including its placement path. A nearer piece
//! of geometry, a trail or an old projected line is never a substitute.
use super::{
    dimensions::{kind, Projection},
    id, input, point, DrawingModule, Edit, Editor, Error, ModelCache, ProjectView, Sheet, Tx,
};
use desktop_mcp::policy::{Selection, SelectionKind, PAGE_SIZE};
use drawing_module::{Area, Dimension, DimensionChange, ItemRef, View};
use drawing_workspace::place::fine;
use model_cache::Contents;
use model_io::dimension::{self, Trust, Writing};
use project::DocumentId;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use uuid::Uuid;

struct Candidates {
    projection: Projection,
    center: [f64; 2],
    objects: BTreeMap<Uuid, ItemRef>,
}

impl Editor<'_> {
    fn candidates_in(
        &self,
        sheet: &Sheet,
        view: &View,
        snapshot: Uuid,
    ) -> Result<Candidates, Error> {
        let mut items = Vec::new();
        let projection = self.projection(view, Some(&mut items))?;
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
        ))
        .map_err(|_| Error::Failed)?;
        let scope = Uuid::new_v5(&snapshot, &scope);
        let mut objects = BTreeMap::new();
        for item in items {
            if item.path.len() > 64 {
                return Err(Error::TooLarge);
            }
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
        view_id: Uuid,
        picks: &[Selection],
    ) -> Result<(Candidates, Vec<ItemRef>), Error> {
        let view = sheet
            .views()
            .iter()
            .find(|v| v.id == view_id)
            .ok_or(Error::Stale)?;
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
    ) -> Result<(Uuid, Vec<Tx>), Error> {
        let (view, old, chosen, decimals, at_mm) = match edit {
            Edit::AddDimension {
                view,
                kind,
                decimals,
                at_mm,
                ..
            } => {
                let precision = match decimals {
                    Some(input::Precision::Digits(n)) => Some(*n),
                    _ => None,
                };
                (id(view)?, None, *kind, precision, *at_mm)
            }
            Edit::RepickDimension {
                dimension, kind, ..
            } => {
                let key = id(dimension)?;
                let old = sheet
                    .dimensions()
                    .iter()
                    .find(|d| d.id == key)
                    .ok_or(Error::Stale)?;
                (old.view, Some(old), *kind, old.decimals, None)
            }
            _ => return Err(Error::Invalid),
        };
        let (candidates, items) = self.selected(sheet, view, edit.selections())?;
        let Candidates {
            projection, center, ..
        } = candidates;
        let Projection {
            looking,
            model,
            size,
            ..
        } = projection;
        let flats = looking.items(&model, &items).ok_or(Error::Stale)?;
        let kinds = looking.kinds(&flats, decimals);
        let at = at_mm
            .map(|p| point(sheet, p))
            .transpose()?
            .map(|p| [0, 1].map(|i| p[i].get() - center[i]));
        let kind = chosen
            .map(kind)
            .or_else(|| at.and_then(|p| looking.kind_at(&flats, decimals, p)))
            .or_else(|| kinds.first().copied())
            .filter(|kind| kinds.contains(kind))
            .ok_or(Error::Invalid)?;
        let pointed = at.or_else(|| {
            old.map(|d| {
                let anchor = dimension::anchor(kind, &flats);
                [0, 1].map(|i| anchor[i] + d.at[i].get())
            })
        });
        let rays = looking.rays(&flats, pointed);
        let measures = dimension::measures(kind, &items, rays).ok_or(Error::Invalid)?;
        let writing = Writing {
            unit: self.drawing.length(),
            decimals,
        };
        let read = looking.measure(&model, &measures, writing);
        if read.trust != Trust::Sure || read.value().is_none() {
            return Err(Error::Stale);
        }
        if let Some(old) = old {
            let change = DimensionChange::SetMeasures(Box::new(measures));
            return Ok((old.id, vec![Tx::EditDimension { id: old.id, change }]));
        }
        let offset = at.map_or_else(
            || read.beside(Area::around([0.; 2], size))[0],
            |p| [0, 1].map(|i| p[i] - read.anchor[i]),
        );
        let d = Dimension {
            id: new_id,
            view,
            measures,
            at: offset.map(fine),
            decimals,
        };
        Ok((new_id, vec![Tx::AddDimension(Box::new(d))]))
    }
}

fn open<'a>(
    view: &'a Arc<ProjectView>,
    cache: &'a ModelCache,
    document: Uuid,
) -> Result<Editor<'a>, Error> {
    let doc = view
        .open_document(DocumentId::from_uuid(document))
        .ok_or(Error::Stale)?;
    let drawing = view
        .open_data_by_id::<DrawingModule>(doc.primary())
        .ok_or(Error::Invalid)?
        .persistent;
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
