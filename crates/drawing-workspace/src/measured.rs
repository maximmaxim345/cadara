//! What the dimensions of the sheet on screen read, measured again when a view gets new lines.

use crate::lines::{Lines, Subject};
use drawing_module::{Dimension, LengthUnit, Scale};
use model_io::dimension::{Looking, Measured, Trust};
use modeling_module::persistent_data::BuiltModel;
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use uuid::Uuid;
use view_lines::ViewLine;

/// How many dimensions lost what they measured, and how many may measure something else now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Doubts {
    pub lost: usize,
    pub repaired: usize,
}

impl Doubts {
    /// What it says about them, with `lost` and `repaired` telling what follows from it.
    pub fn text(self, [lost, repaired]: [&str; 2]) -> Vec<String> {
        let count = |count: usize, one: &str, several: &str| match count {
            1 => format!("1 dimension {one}"),
            count => format!("{count} dimensions {several}"),
        };
        let mut says = Vec::new();
        if self.lost > 0 {
            let words = count(
                self.lost,
                "lost what it measured",
                "lost what they measured",
            );
            says.push(format!("{words}{lost}"));
        }
        if self.repaired > 0 {
            let words = "may measure something else now";
            let words = count(self.repaired, words, words);
            says.push(format!("{words}{repaired}"));
        }
        says
    }
}

/// Whether two dimensions of one view say the same.
fn reads_as(one: &Dimension, other: &Dimension) -> bool {
    one.decimals == other.decimals
        && one.measures == other.measures
        && one.tolerance == other.tolerance
        && one.text == other.text
}

#[derive(Debug, Default)]
pub struct Dimensions(HashMap<Uuid, Kept>);

#[derive(Debug)]
struct Kept {
    lines: Arc<Vec<ViewLine>>,
    of: (Subject, Scale, LengthUnit, Dimension),
    model: Weak<BuiltModel>,
    looking: Looking,
    measured: Arc<Measured>,
}

impl Dimensions {
    /// What `dimension` of a view of `subject` at `scale` reads. While new lines are worked out it
    /// is what it read before, so numbers change together with the lines. `None` in a view
    /// without lines.
    pub fn read(
        &mut self,
        lines: &Lines,
        (subject, scale): (&Subject, Scale),
        unit: LengthUnit,
        dimension: &Dimension,
    ) -> Option<Arc<Measured>> {
        let kept = self.0.get(&dimension.id);
        let (shown, _) = lines.settled(subject).ok()?;
        // Wherever its number lies, it reads the same.
        let same = |kept: &&Kept| {
            let (known, at, how, what) = &kept.of;
            (shown.as_ref()).is_none_or(|shown| Arc::ptr_eq(shown, &kept.lines))
                && (known, *at, *how) == (subject, scale, unit)
                && reads_as(what, dimension)
        };
        if let Some(kept) = kept.filter(same) {
            return Some(Arc::clone(&kept.measured));
        }
        let new = shown.and_then(|shown| {
            let (model, looking) = lines.looking(subject, scale)?;
            let measured = looking.read(&model, dimension, unit);
            Some((shown, (Arc::downgrade(&model), looking), Arc::new(measured)))
        });
        let Some((shown, (model, looking), measured)) = new else {
            return kept.map(|kept| Arc::clone(&kept.measured));
        };
        let kept = Kept {
            lines: shown,
            of: (subject.clone(), scale, unit, dimension.clone()),
            model,
            looking,
            measured: Arc::clone(&measured),
        };
        self.0.insert(dimension.id, kept);
        Some(measured)
    }

    /// What the dimension `id` read last.
    pub fn last(&self, id: Uuid) -> Option<&Arc<Measured>> {
        Some(&self.0.get(&id)?.measured)
    }

    /// How far `dimensions` can be trusted.
    pub fn doubts<'a>(&self, dimensions: impl Iterator<Item = &'a Dimension>) -> Doubts {
        let mut doubts = Doubts::default();
        for measured in dimensions.filter_map(|dimension| self.last(dimension.id)) {
            match measured.trust {
                Trust::Sure => {}
                Trust::Repaired | Trust::PartTurned => doubts.repaired += 1,
                Trust::Lost(_) => doubts.lost += 1,
            }
        }
        doubts
    }

    /// The number of the dimension `id` as it was written last.
    pub fn words(&self, id: Uuid) -> Option<&str> {
        Some(self.last(id)?.words())
    }

    /// The model the dimension `id` was measured on last, and how its view showed it.
    pub fn model(&self, id: Uuid) -> Option<(Arc<BuiltModel>, &Looking)> {
        let kept = self.0.get(&id)?;
        Some((kept.model.upgrade()?, &kept.looking))
    }

    /// Forgets every dimension but those `shown`.
    pub fn keep(&mut self, shown: impl Fn(Uuid) -> bool) {
        self.0.retain(|id, _| shown(*id));
    }
}
