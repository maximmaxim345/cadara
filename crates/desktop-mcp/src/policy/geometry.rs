//! Geometry requests refer to a single document and its placed components.
use super::{check_page, named, schema, Error, GeometryFilter, Selection, SelectionKind, Tool};
use serde::Deserialize;
use texts::untranslated;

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

pub(super) fn check(tool: &Tool) -> Result<(), Error> {
    let Tool::Geometry {
        document,
        inline_part,
        snapshot,
        path,
        query,
        offset,
        sketch,
        step,
        filter,
        first,
        second,
    } = tool
    else {
        return Err(Error::Invalid);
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
    check_page(*document, *snapshot, *offset)?;
    schema(valid_path(path) && [sketch, step].into_iter().flatten().all(|id| !id.is_nil()))?;
    schema(named(*document, *inline_part))?;
    if inline_part.is_some() && !path.is_empty() {
        return Err(Error::input(untranslated(
            "path leads to a placed component. inline_part already names the part, so leave path out.",
        )));
    }
    if (*query == GeometryQuery::Regions) != sketch.is_some() {
        return Err(Error::input(untranslated("The query regions needs the step ID of a sketch in sketch. No other query takes sketch.")));
    }
    if (*query == GeometryQuery::Dependents) != step.is_some() {
        return Err(Error::input(untranslated(
            "The query dependents needs the step ID of a step in step. No other query takes step.",
        )));
    }
    if let Some(filter) = filter {
        check_filter(*query, filter)?;
    }
    if !matches!(query, GeometryQuery::Measure | GeometryQuery::Properties) {
        return if first.is_none() && second.is_none() {
            Ok(())
        } else {
            Err(Error::input(untranslated(
                "first and second belong to the queries measure and properties only.",
            )))
        };
    }
    if !path.is_empty() || *offset != 0 {
        return Err(Error::input(untranslated("The queries measure and properties take no path and no offset. The selections already hold their placement paths.")));
    }
    let Some(picked) = first else {
        return Err(Error::input(untranslated("The queries measure and properties need a complete selection of this snapshot in first.")));
    };
    if !valid_pick(picked) || !second.as_ref().is_none_or(valid_pick) {
        return Err(Error::input(untranslated("Pass document, snapshot and the complete selections of one geometry answer. All three must belong together, and a selection has to be a body, face, edge, vertex or datum.")));
    }
    if *query == GeometryQuery::Properties
        && (second.is_some() || picked.kind != SelectionKind::Body)
    {
        return Err(Error::input(untranslated(
            "The query properties takes one body selection in first and no second.",
        )));
    }
    Ok(())
}

fn check_filter(query: GeometryQuery, filter: &GeometryFilter) -> Result<(), Error> {
    schema(
        [filter.step, filter.body_step]
            .iter()
            .flatten()
            .all(|id| !id.is_nil()),
    )?;
    let shaped = filter.geometry.is_some() || filter.radius_mm.is_some();
    match query {
        GeometryQuery::Faces | GeometryQuery::Edges => {}
        GeometryQuery::Vertices if !shaped => {}
        GeometryQuery::Bodies if !shaped && filter.body_step.is_none() => {}
        _ => {
            return Err(Error::input(untranslated("filter takes step, body_step, type and radius_mm for faces and edges, step and body_step for vertices, and step for bodies. No other query takes a filter.")))
        }
    }
    if filter
        .geometry
        .is_some_and(|g| g.is_curve() != (query == GeometryQuery::Edges))
    {
        return Err(Error::input(untranslated("filter.type of an edge is line, circle or other_curve, and of a face plane, cylinder, cone, sphere, torus or other_surface.")));
    }
    if filter
        .radius_mm
        .is_some_and(|r| !(r > 0. && r <= super::MAX_VALUE))
        || (filter.radius_mm.is_some() && filter.geometry.is_some_and(|g| !g.has_radius()))
    {
        return Err(Error::input(untranslated(
            "filter.radius_mm is a radius above 0 mm of a cylinder, sphere, torus or circle.",
        )));
    }
    Ok(())
}
