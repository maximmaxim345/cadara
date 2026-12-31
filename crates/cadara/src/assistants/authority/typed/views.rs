//! Sheet creation adds a separate base view. Associating an exploded view
//! never authorizes switching the model or writing the Assembly itself.
use super::{
    AssemblyModule, Change, DocumentId, DrawingEdit as Edit, DrawingModule, ModelCache,
    ProjectView, Uuid,
};
use desktop_mcp::policy::drawing_edit::Explosion;
use drawing_module::{DrawingTransaction as Tx, Shows, ViewChange};
use std::sync::Arc;

pub(super) fn permitted(tx: &Tx) -> bool {
    match tx {
        Tx::AddSheet(sheet) => {
            sheet.views().is_empty() && sheet.notes().is_empty() && sheet.dimensions().is_empty()
        }
        // A new view comes whole and assembled.
        Tx::AddView { view, .. } => match &view.shows {
            Shows::Model {
                explosion,
                left_out,
                ..
            } => explosion.is_none() && left_out.is_empty(),
            Shows::Side { .. } | Shows::Section { .. } => true,
        },
        Tx::EditView {
            change: ViewChange::SetExplosion(Some(id)),
            ..
        } => !id.is_nil(),
        Tx::RemoveSheet(_) => false,
        Tx::SetAngle(_)
        | Tx::SetLength(_)
        | Tx::EditSheet { .. }
        | Tx::MoveSheet { .. }
        | Tx::EditView { .. }
        | Tx::RemoveView(_)
        | Tx::AddNote { .. }
        | Tx::EditNote { .. }
        | Tx::RemoveNote(_)
        | Tx::AddPartsTable(_)
        | Tx::EditPartsTable { .. }
        | Tx::RemovePartsTable(_)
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

/// Beyond the declared sheets, views and fields: the exploded view exists in
/// the model shown, and scale, place and every other value are the planned ones.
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
    if matches!(edit, Edit::SetExplosion { .. }) {
        return doc
            .open_data_by_id::<DrawingModule>(doc.primary())
            .is_some_and(|drawing| association(view, drawing.persistent, edit, group));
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

/// Beyond the declared list and fields: the parts get the numbers the window
/// counts for them itself.
pub(super) fn numbered(
    view: &ProjectView,
    cache: &ModelCache,
    document: DocumentId,
    group: &[Change],
) -> bool {
    let writes = group
        .iter()
        .filter_map(Change::transaction::<DrawingModule>);
    design_tools::drawing_edit::gives_free_numbers(
        &Arc::new(view.clone()),
        cache,
        document.uuid(),
        writes.map(|(_, write)| write),
    )
}
