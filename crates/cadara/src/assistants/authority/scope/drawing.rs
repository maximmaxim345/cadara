//! A projected item is usable only after its complete row has been delivered.
//! The planner reconstructs the projection on the initial and evolving model.
use super::super::super::design::drawing_edit;
use super::{Error, Evidence, Project, Scope, Selection, SelectionKind, Uuid, Value, PAGE_SIZE};
use model_cache::ModelCache;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Pages(HashMap<(Uuid, usize), Option<Box<[Uuid]>>>);

impl Scope {
    pub(in super::super) fn drawing(
        &mut self,
        requested: Option<Uuid>,
        document: Uuid,
        offset: usize,
    ) -> Result<Uuid, Error> {
        if offset != 0
            && (requested.is_none() || !self.drawings.0.contains_key(&(document, offset)))
        {
            return Err(Error::Stale);
        }
        self.token(requested)
    }

    pub(super) fn publish_drawing(
        &mut self,
        document: Uuid,
        offset: usize,
        result: &Value,
        picks: &[(Selection, Evidence)],
    ) -> Result<(), Error> {
        let page = (document, offset);
        let next = if result["next_offset"].is_null() {
            None
        } else {
            let at = offset.checked_add(PAGE_SIZE).ok_or(Error::TooLarge)?;
            if picks.len() != PAGE_SIZE || result["next_offset"].as_u64() != Some(at as u64) {
                return Err(Error::Failed);
            }
            Some((document, at))
        };
        let pages = &mut self.drawings.0;
        if let Some(Some(ids)) = pages.get(&page) {
            if ids.len() != picks.len()
                || !ids
                    .iter()
                    .zip(picks)
                    .all(|(id, pair)| self.picks.get(id) == Some(pair))
                || next.is_some_and(|p| !pages.contains_key(&p))
            {
                return Err(Error::Stale);
            }
            return Ok(());
        }
        if picks.iter().any(|(s, _)| self.picks.contains_key(&s.id)) {
            return Err(Error::Stale);
        }
        if pages.len() + usize::from(!pages.contains_key(&page)) + usize::from(next.is_some())
            > 4096
        {
            return Err(Error::TooLarge);
        }
        pages.insert(page, Some(picks.iter().map(|(s, _)| s.id).collect()));
        if let Some(next) = next {
            pages.entry(next).or_default();
        }
        Ok(())
    }
}

pub(in super::super) fn drawing_page(
    project: &Project,
    cache: &ModelCache,
    document: Uuid,
    token: Uuid,
    offset: usize,
    picks: &mut Vec<(Selection, Evidence)>,
) -> Result<Value, Error> {
    let view = Arc::new(
        project
            .create_view(&modules::registry())
            .map_err(|_| Error::Failed)?,
    );
    let result = drawing_edit::candidates(&view, cache, document, token, offset)?;
    let rows = result["items"].as_array().ok_or(Error::Failed)?;
    if rows.len() > PAGE_SIZE {
        return Err(Error::TooLarge);
    }
    let mut ids = BTreeSet::new();
    for row in rows {
        let selection: Selection =
            serde_json::from_value(row["selection"].clone()).map_err(|_| Error::Failed)?;
        if selection.document != document
            || selection.snapshot != token
            || selection.kind != SelectionKind::DrawingItem
            || selection.path.len() > 64
            || selection.id.is_nil()
            || !ids.insert(selection.id)
        {
            return Err(Error::Stale);
        }
        let id = |field: &str| {
            row[field]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .filter(|id| !id.is_nil())
                .ok_or(Error::Failed)
        };
        picks.push((
            selection,
            Evidence::Drawing {
                sheet: id("sheet")?,
                view: id("view")?,
            },
        ));
    }
    Ok(result)
}
