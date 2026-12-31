//! Geometry requests refer to a single document and its placed components.
use super::{Selection, SelectionKind, Tool, MAX_OFFSET};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum GeometryQuery {
    Bodies,
    Faces,
    Edges,
    Vertices,
    Datums,
    Regions,
    Lost,
    Dependencies,
    /// The steps that build on one step, which goes wrong without it.
    Dependents,
    Diagnostics,
    Measure,
    Properties,
}

pub(super) fn valid(tool: &Tool) -> bool {
    let Tool::Geometry {
        document,
        snapshot,
        path,
        query,
        offset,
        sketch,
        step,
        first,
        second,
    } = tool
    else {
        return false;
    };
    let valid_path = |ids: &[uuid::Uuid]| ids.len() <= 128 && ids.iter().all(|id| !id.is_nil());
    let valid_pick = |s: &Selection| {
        s.document == *document
            && Some(s.snapshot) == *snapshot
            && !s.id.is_nil()
            && valid_path(&s.path)
            && matches!(
                s.kind,
                SelectionKind::Body
                    | SelectionKind::Face
                    | SelectionKind::Edge
                    | SelectionKind::Vertex
                    | SelectionKind::Datum
            )
    };
    if document.is_nil()
        || snapshot.is_some_and(|id| id.is_nil())
        || *offset > MAX_OFFSET
        || (*offset != 0 && snapshot.is_none())
        || !valid_path(path)
        || sketch.is_some_and(|id| id.is_nil())
        || (*query == GeometryQuery::Regions) != sketch.is_some()
        || step.is_some_and(|id| id.is_nil())
        || (*query == GeometryQuery::Dependents) != step.is_some()
    {
        return false;
    }
    match query {
        GeometryQuery::Measure => {
            path.is_empty()
                && *offset == 0
                && first.as_ref().is_some_and(valid_pick)
                && second.as_ref().is_none_or(valid_pick)
        }
        GeometryQuery::Properties => {
            path.is_empty()
                && *offset == 0
                && second.is_none()
                && first
                    .as_ref()
                    .is_some_and(|s| valid_pick(s) && s.kind == SelectionKind::Body)
        }
        _ => first.is_none() && second.is_none(),
    }
}
