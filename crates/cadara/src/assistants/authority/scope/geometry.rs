//! An offset is permission to continue one query. A selection is backed by
//! exact geometry evidence. Neither a row position nor an ID suffices alone.
use super::super::super::design::inspection::{self, Kind};
use super::{
    Error, Evidence, GeometryKey, Project, Scope, Selection, SelectionKind, Tool, Uuid, Value,
    PAGE_SIZE,
};
use desktop_mcp::policy::GeometryQuery;
use model_cache::ModelCache;
use modeling_module::topo::name::SubshapeKind;
use std::collections::HashMap;
use std::sync::Arc;

const MAX_KEY: usize = 64 * 1024;
const MAX_RETAINED: usize = 8 * 1024 * 1024;
const MAX_PAGES: usize = 4096;

// Only enumeration queries can page. Measurement inputs are checked
// separately and never turn into cursors.
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
struct Page {
    document: Uuid,
    path: Box<[Uuid]>,
    query: GeometryQuery,
    sketch: Option<Uuid>,
    step: Option<Uuid>,
    offset: usize,
}

impl Page {
    fn new(tool: &Tool) -> Result<Self, Error> {
        let Tool::Geometry {
            document,
            path,
            query,
            sketch,
            step,
            offset,
            ..
        } = tool
        else {
            return Err(Error::Invalid);
        };
        Ok(Self {
            document: *document,
            path: path.clone().into_boxed_slice(),
            query: *query,
            sketch: *sketch,
            step: *step,
            offset: *offset,
        })
    }

    fn accepts(&self, key: &GeometryKey) -> bool {
        if key.document().uuid() != self.document || !key.path().eq(self.path.iter().copied()) {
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

    fn bytes(&self) -> usize {
        size_of::<Self>() + size_of_val(&*self.path)
    }
}

#[derive(Default)]
pub(super) struct Pages {
    // None marks an allowed continuation whose reply has not been issued.
    issued: HashMap<Page, Option<Box<[Uuid]>>>,
    retained: usize,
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

/// Only the requested inputs and previously issued opaque IDs go to a worker.
pub(in super::super) struct Geometry {
    snapshot: Uuid,
    inputs: Vec<GeometryKey>,
    prior: Option<Box<[Uuid]>>,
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
        let page = Page::new(tool)?;
        let issued = self.geometry.issued.get(&page);
        if page.offset != 0 && (requested.is_none() || issued.is_none()) {
            return Err(Error::Stale);
        }
        let prior = issued.cloned().flatten();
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
        Ok((
            snapshot,
            Geometry {
                snapshot,
                inputs,
                prior,
            },
        ))
    }

    // Called after the live grant, revision, response size and channel have
    // all been checked. Check every key and the whole budget before publishing.
    pub(super) fn publish_geometry(
        &mut self,
        tool: &Tool,
        result: &Value,
        picks: &[(Selection, Evidence)],
    ) -> Result<(), Error> {
        let page = Page::new(tool)?;
        if matches!(
            page.query,
            GeometryQuery::Measure | GeometryQuery::Properties
        ) {
            return if picks.is_empty() && result["next_offset"].is_null() {
                Ok(())
            } else {
                Err(Error::Failed)
            };
        }
        let items = result["items"].as_array().ok_or(Error::Failed)?;
        if items.len() > PAGE_SIZE {
            return Err(Error::TooLarge);
        }
        let next = if result["next_offset"].is_null() {
            None
        } else {
            let offset = page
                .offset
                .checked_add(items.len())
                .ok_or(Error::TooLarge)?;
            if items.is_empty() || result["next_offset"].as_u64() != Some(offset as u64) {
                return Err(Error::Failed);
            }
            Some(Page {
                offset,
                ..page.clone()
            })
        };
        let pages = &mut self.geometry;
        let known = pages.issued.get(&page);
        if let Some(Some(ids)) = known {
            // A second worker may have finished first. Never overwrite its
            // handles or bind a reordered row to the old geometry.
            if ids.len() != picks.len()
                || !ids
                    .iter()
                    .zip(picks)
                    .all(|(id, pair)| self.picks.get(id) == Some(pair))
            {
                return Err(Error::Stale);
            }
            if next.as_ref().is_some_and(|p| !pages.issued.contains_key(p)) {
                return Err(Error::Stale);
            }
            return Ok(());
        }
        let mut bytes = pages.retained;
        let mut count = pages.issued.len();
        for cursor in std::iter::once(&page).chain(&next) {
            if !pages.issued.contains_key(cursor) {
                bytes = bytes.saturating_add(cursor.bytes());
                count += 1;
            }
        }
        for (selection, evidence) in picks {
            let Evidence::Geometry(key) = evidence else {
                return Err(Error::Failed);
            };
            if self.picks.contains_key(&selection.id) {
                return Err(Error::Stale);
            }
            bytes = bytes.saturating_add(key.retained_bytes()).saturating_add(
                size_of_val(&selection.path[..]) + size_of::<Selection>() + size_of::<Uuid>(),
            );
        }
        if count > MAX_PAGES || bytes > MAX_RETAINED {
            return Err(Error::TooLarge);
        }
        pages.retained = bytes;
        pages
            .issued
            .insert(page, Some(picks.iter().map(|(p, _)| p.id).collect()));
        if let Some(next) = next {
            pages.issued.entry(next).or_default();
        }
        Ok(())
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
        if self
            .prior
            .as_ref()
            .is_some_and(|ids| ids.len() != keys.len())
        {
            return Err(Error::Stale);
        }
        for (index, (row, key)) in items.iter_mut().zip(keys).enumerate() {
            if !page.accepts(&key) {
                return Err(Error::Stale);
            }
            if key.retained_bytes() > MAX_KEY {
                return Err(Error::TooLarge);
            }
            let mut selection = pick(self.snapshot, &key);
            let evidence = Evidence::Geometry(Box::new(key));
            if let Some(ids) = &self.prior {
                selection.id = ids[index];
            }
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
