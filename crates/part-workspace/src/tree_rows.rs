//! The rows of the Design tree: the steps, and each folder above its steps.

use icara::Gap;
use modeling_module::persistent_data::{Folder, Step};
use std::ops::Range;
use uuid::Uuid;

/// A row of the tree other than the rollback marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeRow {
    /// The folder at this place among the folders shown.
    Folder(usize),
    /// The step at this place in the timeline.
    Step(usize),
}

/// A folder with steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownFolder {
    pub id: Uuid,
    pub name: String,
    /// The places of its steps.
    pub places: Range<usize>,
    /// Shows its steps.
    pub open: bool,
    /// Shows its steps whatever the user chose.
    pub held: bool,
}

/// A row dragged to another place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowMove {
    /// The step or folder of the row.
    pub row: Uuid,
    /// The gap it drops into, counted in steps.
    pub to: usize,
    /// The folder that gap lies in.
    pub folder: Option<Uuid>,
}

/// The rows the tree shows, from the top.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeRows {
    steps: Vec<Uuid>,
    folders: Vec<ShownFolder>,
    rows: Vec<TreeRow>,
}

impl TreeRows {
    /// The rows of `steps` in `folders`. `collapsed` says which folders the user collapsed,
    /// `held` which ones stay open anyway, given the places of their steps.
    pub fn new(
        steps: &[Step],
        folders: &[Folder],
        collapsed: impl Fn(Uuid) -> bool,
        held: impl Fn(Uuid, &Range<usize>) -> bool,
    ) -> Self {
        let place = |id: &Uuid| steps.iter().position(|s| s.id == *id);
        let mut shown: Vec<ShownFolder> = folders
            .iter()
            .filter_map(|folder| {
                let start = place(folder.steps.first()?)?;
                let places = start..place(folder.steps.last()?)? + 1;
                let held = held(folder.id, &places);
                Some(ShownFolder {
                    id: folder.id,
                    name: folder.name.clone(),
                    open: held || !collapsed(folder.id),
                    held,
                    places,
                })
            })
            .collect();
        shown.sort_by_key(|f| f.places.start);
        let mut rows = Vec::with_capacity(steps.len() + shown.len());
        let mut at = 0;
        for (index, folder) in shown.iter().enumerate() {
            rows.extend((at..folder.places.start).map(TreeRow::Step));
            rows.push(TreeRow::Folder(index));
            if folder.open {
                rows.extend(folder.places.clone().map(TreeRow::Step));
            }
            at = folder.places.end;
        }
        rows.extend((at..steps.len()).map(TreeRow::Step));
        Self {
            steps: steps.iter().map(|s| s.id).collect(),
            folders: shown,
            rows,
        }
    }

    pub fn rows(&self) -> &[TreeRow] {
        &self.rows
    }

    pub fn folders(&self) -> &[ShownFolder] {
        &self.folders
    }

    pub fn folder(&self, id: Uuid) -> Option<&ShownFolder> {
        self.folders.iter().find(|f| f.id == id)
    }

    /// The folder holding the step at `place`.
    pub fn folder_at(&self, place: usize) -> Option<&ShownFolder> {
        self.folders.iter().find(|f| f.places.contains(&place))
    }

    /// The step or folder of a row.
    pub fn id(&self, row: TreeRow) -> Uuid {
        match row {
            TreeRow::Folder(index) => self.folders[index].id,
            TreeRow::Step(place) => self.steps[place],
        }
    }

    /// The places of the steps a row stands for.
    pub fn places(&self, row: TreeRow) -> Range<usize> {
        match row {
            TreeRow::Folder(index) => self.folders[index].places.clone(),
            TreeRow::Step(place) => place..place + 1,
        }
    }

    /// The row that shows the step at `place`: its own, or the one of its collapsed folder.
    pub fn showing(&self, place: usize) -> Option<usize> {
        self.rows.iter().position(|row| match *row {
            TreeRow::Folder(index) => {
                let folder = &self.folders[index];
                !folder.open && folder.places.contains(&place)
            }
            TreeRow::Step(step) => step == place,
        })
    }

    /// How many steps lie above the gap below `rows_above` rows.
    pub fn steps_above(&self, rows_above: usize) -> usize {
        match rows_above.checked_sub(1).and_then(|i| self.rows.get(i)) {
            None => 0,
            Some(TreeRow::Step(place)) => place + 1,
            Some(TreeRow::Folder(index)) => {
                let folder = &self.folders[*index];
                if folder.open {
                    folder.places.start
                } else {
                    folder.places.end
                }
            }
        }
    }

    /// The folder a row dropped into `gap` lands in. At the end of a folder only a `step` still
    /// over its last step does.
    fn folder_of_gap(&self, gap: Gap, step: bool) -> Option<Uuid> {
        let above = self.rows.get(gap.rows_above.checked_sub(1)?)?;
        match *above {
            TreeRow::Folder(index) => Some(&self.folders[index]).filter(|f| f.open),
            TreeRow::Step(place) => self
                .folder_at(place)
                .filter(|f| (step && gap.over_above) || place + 1 < f.places.end),
        }
        .map(|f| f.id)
    }

    /// Where the row `from` goes when it drops into `gap`.
    pub fn moved(&self, from: usize, gap: Gap) -> Option<RowMove> {
        let row = *self.rows.get(from)?;
        Some(RowMove {
            row: self.id(row),
            to: self.steps_above(gap.rows_above),
            folder: self.folder_of_gap(gap, matches!(row, TreeRow::Step(_))),
        })
    }
}
