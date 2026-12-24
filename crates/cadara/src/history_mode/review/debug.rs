//! What the debug driver does with a review and says about it (`docs/debug-driver.md`).

use super::{dialog, MergeReview, ReviewMessage, State};
use merge_review::About;

impl MergeReview {
    /// The items with the places of their groups, as the dump numbers them.
    fn numbered(&self) -> impl Iterator<Item = (&merge_review::Group, &merge_review::Item)> {
        let groups = self.listed.iter().flat_map(|listed| &listed.review.groups);
        groups.flat_map(|group| group.items.iter().map(move |item| (group, item)))
    }

    /// The field of the item of that number, `None` for an item without inputs.
    pub(crate) fn field_of(&self, item: usize) -> Option<&merge_review::Field> {
        match &self.numbered().nth(item.checked_sub(1)?)?.1.about {
            About::Field(field) => Some(field),
            _ => None,
        }
    }

    /// The message of the debug driver's `msg HEAD:ARG` for the open review.
    pub(in super::super) fn debug_message(&self, head: &str, arg: &str) -> Option<ReviewMessage> {
        let nth = |place: &str| {
            let place = place.parse::<usize>().ok()?.checked_sub(1)?;
            self.numbered().nth(place)
        };
        Some(match head {
            "reviewstate" | "mergeaccept" if self.of_left() => return None,
            "reviewstate" => ReviewMessage::Show(match arg {
                "dest" => State::Before,
                "source" => State::Source,
                "result" => State::Result,
                _ => return None,
            }),
            "reviewitem" => {
                let (group, item) = nth(arg)?;
                ReviewMessage::Select(dialog::place(group, item)?)
            }
            "reviewchoose" => {
                let (item, value) = arg.split_once('=')?;
                let About::Field(field) = &nth(item)?.1.about else {
                    return None;
                };
                let named = value.replace('_', " ");
                let number = value.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                let offers = self.offers(field);
                let offer = offers.iter().find(|offer| offer.text == named);
                let offer = offer.or_else(|| offers.get(number?))?;
                ReviewMessage::Choose(Box::new((field.item.clone(), offer.value.clone())))
            }
            "mergeaccept" => ReviewMessage::Merge,
            "mergecancel" => ReviewMessage::Cancel,
            _ => return None,
        })
    }

    /// The `dump` lines of the open review, whose view shows `tag` or says why it is empty.
    pub(in super::super) fn debug_dump(&self, tag: &str, absent: Option<String>) -> Vec<String> {
        let [into, from] = &self.names;
        let mut lines = vec![if self.of_left() {
            format!("debug dump review: items left on {into}, tag \"{tag}\"")
        } else {
            format!(
                "debug dump review: merge {from} into {into}, action \"{}\"{}, tag \"{tag}\"",
                self.action,
                if self.can_merge() { "" } else { " grey" },
            )
        }];
        let brings = self.listed.iter().map(|listed| listed.brings.clone());
        let brings = brings.filter(|brings| !brings.is_empty());
        let failed = self.failed.then(|| "working it out failed".to_owned());
        let checking = self
            .progress
            .map(|progress| format!("checked {} of {} models", progress.checked, progress.total));
        let unbuilt = self
            .unbuilt
            .iter()
            .map(|name| format!("{name} did not build"));
        let refused = self
            .refused
            .iter()
            .map(|(_, why)| format!("refused: {why}"));
        let more = brings
            .chain(failed)
            .chain(checking)
            .chain(self.settled.iter().map(|(_, line)| line.clone()))
            .chain(self.notes.iter().cloned())
            .chain(unbuilt)
            .chain(refused)
            .chain(absent);
        lines.extend(more.map(|line| format!("debug dump review: {line}")));
        for (index, (group, item)) in self.numbered().enumerate() {
            let selected = self.selected.is_some() && dialog::place(group, item) == self.selected;
            let mut line = format!(
                "debug dump review item {}: {} · {} {:?}{}",
                index + 1,
                dialog::heading(group),
                item.name.as_deref().unwrap_or("-"),
                item.text,
                if selected { " selected" } else { "" },
            );
            if let About::Field(field) = &item.about {
                let offers = self.offers(field).into_iter();
                let inputs = offers.map(|offer| {
                    let chosen = self.chosen(field) == Some(offer.value);
                    let mark = if chosen { "*" } else { "" };
                    format!("{mark}{}", offer.text)
                });
                let inputs: Vec<_> = inputs.collect();
                line = format!("{line} {} [{}]", field.label, inputs.join(" | "));
            }
            lines.push(line);
        }
        lines
    }
}
