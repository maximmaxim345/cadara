//! The review of the items the open branch still has (`docs/specs/branches.md` section 7), which
//! shows the branch as it is and writes each choice at once.

use super::work::{Choice, Listed, Step};
use super::{dialog, review_in, MergeReview};
use crate::project_io::EditProjectError;
use crate::App;
use iced::time::Instant;
use merge_review::About;
use project::{ReviewItem, UserStateAt};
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
        }
    }

    /// What settled `item`, and where Undo takes it back.
    fn settled_text(&self, item: &ReviewItem) -> Option<String> {
        let name = self.field_name(item)?;
        let groups = &self.listed.as_ref()?.review.groups;
        let lists = |group: &&merge_review::Group| {
            let mut items = group.items.iter();
            items.any(|listed| {
                matches!(&listed.about, About::Field(field) if field.item.is_same_as(item))
            })
        };
        let document = dialog::document(groups.iter().find(lists)?);
        Some(format!("{name} is settled. Undo it in {document}."))
    }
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

    /// Settles `item` with `value` in the project, one step of Undo of its document.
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
        let written = self.write_project(&path, |project, _, reg| {
            project.choose(reg, &item, &value).map(drop)
        });
        let Some(review) = review_in(&mut self.tabs, index) else {
            return;
        };
        match written {
            Ok(()) => {
                review.settled = review.settled_text(&item);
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
