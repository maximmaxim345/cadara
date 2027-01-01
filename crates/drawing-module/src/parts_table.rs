//! The parts list of an assembly on a sheet, with the numbers that name its parts.

use crate::number::is_near_paper;
use crate::{Finite, PartsTableChange};
use modeling_module::expression::ParameterOverrides;
use project::DataId;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use uuid::Uuid;

/// The parts list of the assembly a view shows, on the sheet of that view.
///
/// It stores no quantity, name or material, which come from the assembly, only the number each
/// part got, so that the others keep theirs when a part comes or goes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PartsTable {
    pub id: Uuid,
    /// The view of a model it lists the parts of. A view has one list at most.
    pub view: Uuid,
    /// Its lower right corner in millimeters of paper, `None` for one that stands on the title
    /// block.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<[Finite; 2]>,
    /// Those given so far, also to parts the assembly lost since, each number once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<PartNumber>,
    /// Whether the view shows a number in a circle at each part.
    pub balloons: bool,
    /// Where someone put the circle of a number, in millimeters of paper from the middle of the
    /// view. The others find a place themselves.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub placed: BTreeMap<u32, [Finite; 2]>,
}

/// A part as an assembly places it, one with other parameters is another one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Part {
    pub source: DataId,
    /// Those that change it.
    #[serde(default, skip_serializing_if = "ParameterOverrides::is_empty")]
    pub overrides: ParameterOverrides,
}

/// The number a part has in a list.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PartNumber {
    pub part: Part,
    pub number: u32,
}

impl PartsTable {
    /// The list of the view `view`, on the title block and with the numbers on the view.
    #[must_use]
    pub const fn new(id: Uuid, view: Uuid) -> Self {
        Self {
            id,
            view,
            at: None,
            numbers: Vec::new(),
            balloons: true,
            placed: BTreeMap::new(),
        }
    }

    /// It as an entry brings it: each number once, as if given one after the other, `None` for one
    /// that lies far off the paper with its circles or without them.
    pub(crate) fn checked(mut self) -> Option<Self> {
        let places = self.at.iter().chain(self.placed.values());
        if !places.copied().all(is_near_paper) {
            return None;
        }
        let numbers = std::mem::take(&mut self.numbers);
        self.give(numbers);
        Some(self)
    }

    /// The number of each of `parts`, the ones its assembly has now.
    ///
    /// A part keeps the number it has. One whose parameters changed takes that of its old self when
    /// that is gone, and a new one the next after the highest ever given.
    #[must_use]
    pub fn numbers_of(&self, parts: &[Part]) -> Vec<u32> {
        let now: HashSet<&Part> = parts.iter().collect();
        let given = self.numbers.iter();
        let own: HashMap<&Part, u32> = given.map(|given| (&given.part, given.number)).collect();
        let mut old: HashMap<DataId, VecDeque<u32>> = HashMap::new();
        for gone in (self.numbers.iter()).filter(|given| !now.contains(&given.part)) {
            old.entry(gone.part.source)
                .or_default()
                .push_back(gone.number);
        }
        let mut free = FreeNumbers::beside(&self.numbers);
        let number = |part: &Part| {
            let old = || old.get_mut(&part.source)?.pop_front();
            let own = own.get(part).copied().or_else(old);
            own.unwrap_or_else(|| free.next())
        };
        parts.iter().map(number).collect()
    }

    /// Those of `parts` whose number is not saved yet.
    #[must_use]
    pub fn unsaved(&self, parts: &[Part]) -> Vec<PartNumber> {
        let saved: HashSet<&PartNumber> = self.numbers.iter().collect();
        let numbers = self.numbers_of(parts);
        (parts.iter().zip(numbers))
            .map(|(part, number)| PartNumber {
                part: part.clone(),
                number,
            })
            .filter(|new| !saved.contains(new))
            .collect()
    }

    /// Gives parts their numbers. Of two people who gave one number to different parts the later one
    /// gets the next free number, and a part that has one keeps it.
    fn give(&mut self, numbers: Vec<PartNumber>) {
        let given = self.numbers.iter();
        let mut parts: HashSet<Part> = given.map(|given| given.part.clone()).collect();
        let given = self.numbers.iter().enumerate();
        let mut holders: HashMap<u32, usize> =
            given.map(|(at, given)| (given.number, at)).collect();
        let mut free = FreeNumbers::beside(&self.numbers);
        for mut new in numbers {
            if !parts.insert(new.part.clone()) {
                continue;
            }
            if let Some(&holder) = holders.get(&new.number) {
                let old = &mut self.numbers[holder].part;
                if old.source == new.part.source {
                    parts.remove(old);
                    *old = new.part;
                    continue;
                }
                new.number = free.next();
            } else {
                free.take(new.number);
            }
            holders.insert(new.number, self.numbers.len());
            self.numbers.push(new);
        }
    }

    /// The numbers and circles it was added with, as changes of it.
    pub(crate) fn came_with(&self) -> Vec<PartsTableChange> {
        let numbers =
            (!self.numbers.is_empty()).then(|| PartsTableChange::GiveNumbers(self.numbers.clone()));
        let placed = self.placed.iter();
        let placed = placed.map(|(&number, &at)| {
            let at = Some(at);
            PartsTableChange::PlaceBalloon { number, at }
        });
        numbers.into_iter().chain(placed).collect()
    }

    /// Forgets the parts of another assembly.
    pub(crate) fn start_over(&mut self) {
        self.numbers.clear();
        self.placed.clear();
    }

    pub(crate) fn apply(&mut self, change: PartsTableChange) {
        match change {
            PartsTableChange::SetPlace(at) => {
                if at.is_none_or(is_near_paper) {
                    self.at = at;
                }
            }
            PartsTableChange::GiveNumbers(new) => self.give(new),
            PartsTableChange::SetBalloons(balloons) => self.balloons = balloons,
            PartsTableChange::PlaceBalloon { number, at } => {
                match at {
                    Some(at) if is_near_paper(at) => self.placed.insert(number, at),
                    Some(_) => None,
                    None => self.placed.remove(&number),
                };
            }
        }
    }
}

/// The numbers no part of a list has, in the order new ones get them.
struct FreeNumbers {
    taken: HashSet<u32>,
    highest: u32,
    /// Where the search for a lower one goes on.
    low: u32,
}

impl FreeNumbers {
    fn beside(numbers: &[PartNumber]) -> Self {
        let taken: HashSet<_> = numbers.iter().map(|given| given.number).collect();
        Self {
            highest: taken.iter().copied().max().unwrap_or(0),
            taken,
            low: 0,
        }
    }

    fn take(&mut self, number: u32) {
        self.taken.insert(number);
        self.highest = self.highest.max(number);
    }

    /// The next after the highest, the lowest free one once there is none higher.
    fn next(&mut self) -> u32 {
        let number = self.highest.checked_add(1).unwrap_or_else(|| {
            while self.low == 0 || self.taken.contains(&self.low) {
                self.low = self.low.saturating_add(1);
            }
            self.low
        });
        self.take(number);
        number
    }
}
