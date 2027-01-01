//! The review of the items the open branch still has (`docs/specs/branches.md` section 7), which
//! shows the branch as it is and writes each choice at once.

use super::super::inline_part_name;
use super::work::{Choice, Listed, Step};
use super::{review_in, words, MergeReview};
use crate::project_io::EditProjectError;
use crate::App;
use iced::time::Instant;
use merge_review::{About, Group, Item};
use project::{DataId, ProjectView, ReviewItem, UserStateAt};
use serde_json::Value;

impl MergeReview {
    /// The review is of the items left in the open branch, not of a merge.
    pub(super) const fn of_left(&self) -> bool {
        self.from.is_none()
    }

    /// Lists the items left as of now. Those settled since the list was asked for stay filled.
    pub(super) fn take_left(&mut self, listed: Listed) {
        self.listed = Some(listed);
        self.failed = false;
        if !self.changed {
            self.choices.clear();
            // Undone, its item is back.
            let settled = self.settled.take();
            self.settled = settled.filter(|(item, _)| self.group_of(item).is_none());
        }
    }

    /// The document that lists `item`.
    fn group_of(&self, item: &ReviewItem) -> Option<&Group> {
        let is_item = |listed: &Item| matches!(&listed.about, About::Field(field) if field.item.is_same_as(item));
        let mut groups = self.listed.as_ref()?.review.groups.iter();
        groups.find(|group| group.items.iter().any(is_item))
    }

    /// What tells of each choice of the merge that Undo of `data` takes back, though its field is
    /// that of something no document of `result` holds.
    pub(super) fn undone_elsewhere(&self, result: &ProjectView, data: DataId) -> Vec<String> {
        let Some(place) = undone_place(result, data) else {
            return Vec::new();
        };
        let chosen = self.fields().filter(|(item, field)| {
            field.chosen.is_some() && item.data.is_some_and(|of| result.owner_of(of).is_none())
        });
        chosen
            .filter_map(|(_, field)| self.settled_text(&field.item, &place))
            .collect()
    }

    /// What settled `item`, and where Undo takes it back.
    pub(super) fn settled_text(&self, item: &ReviewItem, place: &UndonePlace) -> Option<String> {
        let name = self.field_name(item)?;
        let (document, inline) = place;
        Some(match inline {
            Some(part) => words::merge_settled_inline(name, part, document),
            None => words::merge_settled(name, document),
        })
    }
}

/// The name of a document, and that of the inline part of it whose Undo it is.
pub(super) type UndonePlace = (String, Option<String>);

pub(super) fn undone_place(view: &ProjectView, data: DataId) -> Option<UndonePlace> {
    let document = view.open_document(view.owner_of(data)?)?;
    Some((document.name().into_owned(), inline_part_name(data, view)))
}

impl App {
    /// Lists the items left again once the project changed.
    pub(super) fn list_left(&mut self, index: usize) {
        let Some(review) = review_in(&mut self.tabs, index) else {
            return;
        };
        if review.worker.busy() || !(review.changed || review.renamed) {
            return;
        }
        review.changed = false;
        review.renamed = false;
        let copy = self
            .project
            .read_only_at(&self.reg, None, UserStateAt::Present);
        let Ok(copy) = copy else {
            review.failed = true;
            return;
        };
        review.working_since = Instant::now();
        let step = Step::Left(Box::new(copy));
        review.worker.start(step, &self.reg);
    }

    /// Settles `item` with `value` in the project, one step of Undo of its document, or of the
    /// tab's for a material.
    pub(super) fn settle_left(&mut self, index: usize, item: ReviewItem, value: Value) {
        let Some(review) = review_in(&mut self.tabs, index) else {
            return;
        };
        let pressed = |(settled, _): &Choice| settled.is_same_as(&item);
        if review.failed || review.choices.iter().any(pressed) {
            return;
        }
        review.refused = None;
        review.settled = None;
        let path = self.tabs[index].path.clone();
        let (_, tab) = self.tabs[index].home();
        let mut undone = None;
        let written = self.write_project(&path, |project, view, reg| {
            undone = undone_place(view, merge_review::undone_in(view, item.data, tab));
            merge_review::settle(project, view, reg, &item, &value, tab)
        });
        let Some(review) = review_in(&mut self.tabs, index) else {
            return;
        };
        match written {
            Ok(()) => {
                let text = undone.and_then(|place| review.settled_text(&item, &place));
                review.settled = text.map(|text| (item.clone(), text));
                review.choices.push_back((item, Some(value)));
            }
            Err(EditProjectError::Edit(error)) => {
                review.refused = Some((item, error.to_string()));
            }
            // The file banner says why.
            Err(EditProjectError::NotOpen | EditProjectError::Refused(_)) => {}
        }
    }
}
