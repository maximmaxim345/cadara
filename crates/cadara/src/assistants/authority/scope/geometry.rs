//! Any page of the current snapshot may be read, in any order. A selection is
//! backed by exact geometry evidence. Neither a row position nor an ID suffices alone.
use super::super::super::design::inspection::{self, Kind};
use super::{
    Error, Evidence, GeometryKey, Project, Scope, Selection, SelectionKind, Tool, Uuid, Value,
    PAGE_SIZE,
};
use desktop_mcp::policy::GeometryQuery;
use model_cache::ModelCache;
use modeling_module::topo::name::SubshapeKind;
use std::sync::Arc;

const MAX_KEY: usize = 64 * 1024;
const MAX_RETAINED: usize = 8 * 1024 * 1024;

// Only enumeration queries can page. Measurement inputs are checked
// separately and never turn into cursors.
struct Page {
    document: Uuid,
    inline_part: Option<Uuid>,
    path: Box<[Uuid]>,
    query: GeometryQuery,
    sketch: Option<Uuid>,
    offset: usize,
}

impl Page {
    fn new(tool: &Tool) -> Result<Self, Error> {
        let Tool::Geometry {
            document,
            inline_part,
            path,
            query,
            sketch,
            offset,
            ..
        } = tool
        else {
            return Err(Error::Invalid);
        };
        Ok(Self {
            document: *document,
            inline_part: *inline_part,
            path: path.clone().into_boxed_slice(),
            query: *query,
            sketch: *sketch,
            offset: *offset,
        })
    }

    fn accepts(&self, key: &GeometryKey) -> bool {
        if key.document().uuid() != self.document || !key.path().eq(self.path.iter().copied()) {
            return false;
        }
        if self
            .inline_part
            .is_some_and(|part| key.source().uuid() != part)
        {
            return false;
        }
        match (self.query, key.kind()) {
            (GeometryQuery::Regions, Kind::Region(id)) => self.sketch == Some(id),
            (GeometryQuery::Bodies, Kind::Body)
            | (GeometryQuery::Faces, Kind::Topology(SubshapeKind::Face))
            | (GeometryQuery::Edges, Kind::Topology(SubshapeKind::Edge))
            | (GeometryQuery::Vertices, Kind::Topology(SubshapeKind::Vertex))
            | (GeometryQuery::Datums, Kind::Datum)
            | (GeometryQuery::Lost, Kind::Lost) => true,
            _ => false,
        }
    }
}

pub(super) fn pick(snapshot: Uuid, key: &GeometryKey) -> Selection {
    let kind = match key.kind() {
        Kind::Body => SelectionKind::Body,
        Kind::Topology(SubshapeKind::Face) => SelectionKind::Face,
        Kind::Topology(SubshapeKind::Edge) => SelectionKind::Edge,
        Kind::Topology(SubshapeKind::Vertex) => SelectionKind::Vertex,
        Kind::Region(_) => SelectionKind::Region,
        Kind::Datum => SelectionKind::Datum,
        Kind::Lost => SelectionKind::Lost,
    };
    Selection {
        snapshot,
        document: key.document().uuid(),
        kind,
        id: Uuid::new_v4(),
        path: key.path().collect(),
    }
}

/// Only the requested inputs go to a worker.
pub(in super::super) struct Geometry {
    snapshot: Uuid,
    inputs: Vec<GeometryKey>,
}

impl Scope {
    pub(in super::super) fn geometry(
        &mut self,
        requested: Option<Uuid>,
        tool: &Tool,
    ) -> Result<(Uuid, Geometry), Error> {
        let Tool::Geometry {
            document,
            first,
            second,
            ..
        } = tool
        else {
            return Err(Error::Invalid);
        };
        Page::new(tool)?;
        let inputs = first
            .iter()
            .chain(second)
            .map(|selection| {
                if selection.document != *document || Some(selection.snapshot) != requested {
                    return Err(Error::Stale);
                }
                let Evidence::Geometry(key) = self.evidence(selection)? else {
                    return Err(Error::Denied);
                };
                Ok(key.as_ref().clone())
            })
            .collect::<Result<_, _>>()?;
        let snapshot = self.token(requested)?;
        Ok((snapshot, Geometry { snapshot, inputs }))
    }

    // Called after the live grant, revision, response size and channel have
    // all been checked. An element that already has an ID in this snapshot,
    // from a page with another filter or offset, keeps it in its row and
    // leaves `picks`. Returns what the new ones make the scope retain.
    pub(super) fn publish_geometry(
        &mut self,
        tool: &Tool,
        result: &mut Value,
        picks: &mut Vec<(Selection, Evidence)>,
    ) -> Result<usize, Error> {
        let page = Page::new(tool)?;
        if matches!(
            page.query,
            GeometryQuery::Measure | GeometryQuery::Properties
        ) {
            return if picks.is_empty() && result["next_offset"].is_null() {
                Ok(self.retained)
            } else {
                Err(Error::Failed)
            };
        }
        let next = result["next_offset"].clone();
        let items = result["items"].as_array_mut().ok_or(Error::Failed)?;
        if items.len() > PAGE_SIZE {
            return Err(Error::TooLarge);
        }
        if !next.is_null() {
            let offset = page
                .offset
                .checked_add(items.len())
                .ok_or(Error::TooLarge)?;
            if items.is_empty() || next.as_u64() != Some(offset as u64) {
                return Err(Error::Failed);
            }
        }
        let mut bytes = self.retained;
        let mut fresh: Vec<(Selection, Evidence)> = Vec::with_capacity(picks.len());
        for (index, (selection, evidence)) in std::mem::take(picks).into_iter().enumerate() {
            let Evidence::Geometry(key) = &evidence else {
                return Err(Error::Failed);
            };
            let same =
                |pair: &&(Selection, Evidence)| pair.0.kind == selection.kind && pair.1 == evidence;
            let known = self.picks.values().find(same);
            if let Some((known, _)) = known.or_else(|| fresh.iter().find(same)) {
                items.get_mut(index).ok_or(Error::Failed)?["selection"] = serde_json::json!(known);
                continue;
            }
            if self.picks.contains_key(&selection.id) {
                return Err(Error::Stale);
            }
            bytes = bytes.saturating_add(key.retained_bytes()).saturating_add(
                size_of_val(&selection.path[..]) + size_of::<Selection>() + size_of::<Uuid>(),
            );
            fresh.push((selection, evidence));
        }
        if bytes > MAX_RETAINED {
            return Err(self.no_room());
        }
        *picks = fresh;
        Ok(bytes)
    }
}

impl Geometry {
    pub(in super::super) fn read(
        self,
        project: &Project,
        cache: &ModelCache,
        tool: &Tool,
        picks: &mut Vec<(Selection, Evidence)>,
    ) -> Result<Value, Error> {
        let view = Arc::new(
            project
                .create_view(&modules::registry())
                .map_err(|_| Error::Failed)?,
        );
        let (mut value, keys) = inspection::read(&view, cache, tool, &self.inputs)?;
        let page = Page::new(tool)?;
        if matches!(
            page.query,
            GeometryQuery::Measure
                | GeometryQuery::Properties
                | GeometryQuery::Dependencies
                | GeometryQuery::Dependents
                | GeometryQuery::Diagnostics
        ) {
            return if keys.is_empty() {
                Ok(value)
            } else {
                Err(Error::Failed)
            };
        }
        let items = value["items"].as_array_mut().ok_or(Error::Failed)?;
        if items.len() != keys.len() || items.len() > PAGE_SIZE {
            return Err(Error::Failed);
        }
        for (row, key) in items.iter_mut().zip(keys) {
            if !page.accepts(&key) {
                return Err(Error::Stale);
            }
            if key.retained_bytes() > MAX_KEY {
                return Err(Error::TooLarge);
            }
            let selection = pick(self.snapshot, &key);
            let evidence = Evidence::Geometry(Box::new(key));
            let object = row.as_object_mut().ok_or(Error::Failed)?;
            if object
                .insert("selection".to_owned(), serde_json::json!(selection))
                .is_some()
            {
                return Err(Error::Failed);
            }
            picks.push((selection, evidence));
        }
        Ok(value)
    }
}
