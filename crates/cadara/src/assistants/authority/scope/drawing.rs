//! A projected item is usable only after its complete row has been delivered.
//! The planner reconstructs the projection on the initial and evolving model.
use super::super::super::design::drawing_edit;
use super::{Error, Evidence, Project, Scope, Selection, SelectionKind, Uuid, Value, PAGE_SIZE};
use model_cache::ModelCache;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Pages(HashMap<(Uuid, usize), Box<[Uuid]>>);

impl Scope {
    pub(super) fn publish_drawing(
        &mut self,
        document: Uuid,
        offset: usize,
        result: &Value,
        picks: &[(Selection, Evidence)],
    ) -> Result<(), Error> {
        let page = (document, offset);
        if !result["next_offset"].is_null() {
            let at = offset.checked_add(PAGE_SIZE).ok_or(Error::TooLarge)?;
            if picks.len() != PAGE_SIZE || result["next_offset"].as_u64() != Some(at as u64) {
                return Err(Error::Failed);
            }
        }
        let pages = &mut self.drawings.0;
        if let Some(ids) = pages.get(&page) {
            if ids.len() != picks.len()
                || !ids
                    .iter()
                    .zip(picks)
                    .all(|(id, pair)| self.picks.get(id) == Some(pair))
            {
                return Err(Error::Stale);
            }
            return Ok(());
        }
        // Pages can overlap. A row delivered before has to be the same one.
        if picks
            .iter()
            .any(|pair| self.picks.get(&pair.0.id).is_some_and(|p| p != pair))
        {
            return Err(Error::Stale);
        }
        if pages.len() >= 4096 {
            return Err(Error::TooLarge);
        }
        pages.insert(page, picks.iter().map(|(s, _)| s.id).collect());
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
