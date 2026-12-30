//! Sheet creation adds a separate base view. Associating an exploded view
//! never authorizes switching the model or writing the Assembly itself.
use super::{
    AssemblyModule, Change, DocumentId, DrawingEdit as Edit, DrawingModule, ModelCache,
    ProjectView, Uuid,
};
use desktop_mcp::policy::drawing_edit::{base_view_id, Explosion};
use drawing_module::{DrawingTransaction as Tx, Shows, ViewChange};
use std::sync::Arc;

pub(super) fn permitted(tx: &Tx) -> bool {
    match tx {
        Tx::AddSheet(sheet) => {
            sheet.views().is_empty() && sheet.notes().is_empty() && sheet.dimensions().is_empty()
        }
        Tx::AddView { view, .. } => !matches!(
            view.shows,
            Shows::Model {
                explosion: Some(_),
                ..
            }
        ),
        Tx::EditView {
            change: ViewChange::SetExplosion(Some(id)),
            ..
        } => !id.is_nil(),
        Tx::RemoveSheet(_) => false,
        Tx::SetAngle(_)
        | Tx::SetLength(_)
        | Tx::EditSheet { .. }
        | Tx::EditView { .. }
        | Tx::RemoveView(_)
        | Tx::AddNote { .. }
        | Tx::EditNote { .. }
        | Tx::RemoveNote(_)
        | Tx::AddDimension(_)
        | Tx::EditDimension { .. }
        | Tx::RemoveDimension(_) => true,
    }
}

fn association(
    view: &ProjectView,
    drawing: &drawing_module::Drawing,
    edit: &Edit,
    group: &[Change],
) -> bool {
    let Edit::SetExplosion {
        sheet,
        view: target,
        source_document,
        explosion,
    } = edit
    else {
        return false;
    };
    let Some((page, base)) = target.id().and_then(|id| drawing.view(id)) else {
        return false;
    };
    let Shows::Model {
        source,
        explosion: old,
        ..
    } = base.shows
    else {
        return false;
    };
    let source_doc = DocumentId::from_uuid(*source_document);
    let Some(assembly) = view.open_data_by_id::<AssemblyModule>(source) else {
        return false;
    };
    let selected = match explosion {
        Explosion::Id(id) if assembly.persistent.explosion(*id).is_some() => Some(*id),
        Explosion::Assembled(_) => None,
        Explosion::Id(_) => return false,
    };
    group.len() == 1
        && old != selected
        && sheet.id() == Some(page.id)
        && view.owner_of(source) == Some(source_doc)
        && view
            .open_document(source_doc)
            .is_some_and(|doc| doc.primary() == source)
        && group[0].transaction::<DrawingModule>().map(|(_, t)| t)
            == Some(&Tx::EditView {
                id: base.id,
                change: ViewChange::SetExplosion(selected),
            })
}

pub(super) fn matches(
    view: &ProjectView,
    cache: &ModelCache,
    document: DocumentId,
    edit: &Edit,
    seed: Uuid,
    group: &[Change],
) -> bool {
    let Some(doc) = view.open_document(document) else {
        return false;
    };
    let Some(drawing) = doc.open_data_by_id::<DrawingModule>(doc.primary()) else {
        return false;
    };
    let drawing = drawing.persistent;
    let tx = |i: usize| group.get(i)?.transaction::<DrawingModule>().map(|(_, t)| t);
    match edit {
        Edit::SetExplosion { .. } => return association(view, drawing, edit, group),
        Edit::StartSheet {
            source_document, ..
        }
        | Edit::AddSheet {
            source_document, ..
        } => {
            let Some(Tx::AddSheet(sheet)) = tx(0) else {
                return false;
            };
            let Some(Tx::AddView {
                sheet: page,
                view: base,
            }) = tx(1)
            else {
                return false;
            };
            let Shows::Model {
                source,
                explosion: None,
                ..
            } = base.shows
            else {
                return false;
            };
            let source_doc = DocumentId::from_uuid(*source_document);
            if group.len() != 2
                || sheet.id != seed
                || *page != seed
                || base.id != base_view_id(seed)
                || drawing.sheet(seed).is_some()
                || drawing.view(base.id).is_some()
                || view.owner_of(source) != Some(source_doc)
                || view
                    .open_document(source_doc)
                    .is_none_or(|d| d.primary() != source)
            {
                return false;
            }
        }
        Edit::EditView {
            sheet,
            view: target,
            ..
        } => {
            let Some((page, item)) = target.id().and_then(|id| drawing.view(id)) else {
                return false;
            };
            if sheet.id() != Some(page.id) || !group.iter().all(|c| matches!(
                c.transaction::<DrawingModule>(), Some((_, Tx::EditView { id, .. })) if *id == item.id
            )) {
                return false;
            }
        }
        _ => return false,
    }
    // The layout sets the scale and center. A source change can also reset
    // the explosion. Compare every field write, in order, including omissions.
    design_tools::drawing_edit::plan(&Arc::new(view.clone()), cache, document.uuid(), edit, seed)
        .is_ok_and(|plan| {
            plan.data == doc.primary()
                && group
                    .iter()
                    .map(Change::transaction::<DrawingModule>)
                    .eq(plan.writes.iter().map(|tx| Some((plan.data, tx))))
        })
}
