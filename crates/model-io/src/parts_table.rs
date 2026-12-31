//! The parts list of an assembly on a sheet, as lines and texts in millimeters of paper.

use crate::page::{Line, Pen, Text};
use crate::sheet::fitting;
use drawing_module::tool::place::fine;
use drawing_module::{Area, Finite, Sheet, TITLE_BLOCK};
use view_lines::Curve2;

texts::area!(words, "drawing");

/// The height of a row, and that of its text.
const ROW: f64 = 7.0;
const HEIGHT: f64 = 3.5;
/// From the side of a cell to its text.
const INSET: f64 = 1.5;
/// How wide the number, the quantity, the name and the material are, together a title block.
const COLUMNS: [f64; 4] = [15.0, 15.0, 90.0, 60.0];

/// A row of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub number: u32,
    pub quantity: usize,
    pub name: String,
    /// Empty for a part without one.
    pub material: String,
}

/// A parts list as it lies on its sheet.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub lines: Vec<Line>,
    pub texts: Vec<Text>,
    /// The areas of its columns, the first one on the right.
    pub areas: Vec<Area>,
    /// How many rows the border has no room for.
    pub left_over: usize,
}

impl Table {
    /// The list of `rows` on `sheet`, with its lower right corner at `at` or on the title block.
    ///
    /// The heads stand at the bottom and the numbers rise from there, as ISO 7573 has it, so that
    /// a list grows away from the title block. One that would pass the border goes on in a column
    /// to its left, and one at a place without enough room moves by as little as gives it some.
    #[must_use]
    pub fn of(sheet: &Sheet, rows: &[Row], at: Option<[Finite; 2]>) -> Self {
        Self::laid(sheet, rows, None, at)
    }

    /// One that says `why` there are no rows in the place of the first.
    #[must_use]
    pub fn without_rows(sheet: &Sheet, why: &str, at: Option<[Finite; 2]>) -> Self {
        Self::laid(sheet, &[], Some(why), at)
    }

    /// Where a new list of so many `rows` goes: on the title block, `None`, unless it would lie on
    /// one of `views` there and has room elsewhere. That is the place highest up and farthest left
    /// that covers no view, clear of `marks` where it can be.
    #[must_use]
    pub fn free_place(
        sheet: &Sheet,
        rows: usize,
        views: &[Area],
        marks: &[Area],
    ) -> Option<[Finite; 2]> {
        /// Millimeters of paper between the list and a view.
        const GAP: f64 = 5.0;
        let covers = |own: &[Area], taken: &[Area]| {
            (own.iter()).any(|own| taken.iter().any(|other| other.overlaps(own)))
        };
        let usual = Columns::of(sheet, rows, None);
        if !covers(&usual.areas, views) {
            return None;
        }
        let border = sheet.border();
        let own = Area::of(usual.areas.iter().flat_map(|area| [area.low, area.high]))?;
        let [wide, high] = own.size();
        let beside = |axis: usize, size: f64| {
            let views = views.iter().map(|view| view.grown(GAP));
            let ends = views.flat_map(move |view| [view.low[axis] - size, view.high[axis]]);
            let borders = [border.low[axis], border.high[axis] - size];
            let mut ends: Vec<_> = ends.chain(borders).collect();
            ends.retain(|end| border.low[axis] <= *end && *end + size <= border.high[axis] + 1e-6);
            ends.sort_by(f64::total_cmp);
            ends.dedup();
            ends
        };
        let lefts = beside(0, wide);
        let block = sheet.title_block();
        let places = beside(1, high)
            .into_iter()
            .rev()
            .flat_map(|bottom| lefts.iter().map(move |left| [left + wide, bottom]));
        let free = places.filter_map(|at| {
            let at = at.map(fine);
            let laid = Columns::of(sheet, rows, Some(at));
            let is_free = laid.left_over <= usual.left_over
                && !covers(&laid.areas, views)
                && !covers(&laid.areas, &[block]);
            is_free.then(|| (covers(&laid.areas, marks), at))
        });
        // The first of those that cover as little.
        free.min_by_key(|(marked, _)| *marked).map(|(_, at)| at)
    }

    fn laid(sheet: &Sheet, rows: &[Row], why: Option<&str>, at: Option<[Finite; 2]>) -> Self {
        let Columns {
            in_each,
            areas,
            left_over,
        } = Columns::of(sheet, rows.len(), at);
        let scale = sheet.title_block().size()[0] / TITLE_BLOCK[0];
        let mut table = Self {
            left_over,
            ..Self::default()
        };
        let mut rows = rows.chunks(in_each.max(1));
        for area in areas {
            table.column(area.low, scale, rows.next().unwrap_or_default());
        }
        if let (Some(why), Some(area)) = (why, table.areas.last()) {
            let at = area.low;
            table.say(why, at, scale);
        }
        table
    }

    /// Everything it takes, `None` for one without a column.
    #[must_use]
    pub fn area(&self) -> Option<Area> {
        Area::of(self.areas.iter().flat_map(|area| [area.low, area.high]))
    }

    /// Writes `why` over the heads of the column with its lower left corner at a place.
    fn say(&mut self, why: &str, [left, bottom]: [f64; 2], scale: f64) {
        let (wide, high) = (TITLE_BLOCK[0] * scale, ROW * scale);
        let top = 2.0f64.mul_add(high, bottom);
        for ends in [
            [[left, bottom], [left, top]],
            [[left + wide, bottom], [left + wide, top]],
            [[left, top], [left + wide, top]],
        ] {
            let curve = Curve2::Line(ends);
            let pen = Pen::Border;
            self.lines.push(Line { pen, curve });
        }
        let room = 2.0f64.mul_add(-INSET, TITLE_BLOCK[0]) * scale;
        let (words, height) = fitting(why, room, &[HEIGHT * scale, HEIGHT * scale / 1.4]);
        let at = [
            INSET.mul_add(scale, left),
            bottom + high + (high - height) / 2.0,
        ];
        self.texts.push(Text::new(at, height, &words));
        if let Some(area) = self.areas.last_mut() {
            area.high[1] = top;
        }
    }

    /// Its lower right corner, `None` for one without a column.
    #[must_use]
    pub fn corner(&self) -> Option<[f64; 2]> {
        let first = self.areas.first()?;
        Some([first.high[0], first.low[1]])
    }

    fn column(&mut self, [left, bottom]: [f64; 2], scale: f64, rows: &[Row]) {
        let high = ROW * scale;
        let at = |row: usize| {
            #[expect(clippy::cast_precision_loss, reason = "a list is short")]
            let row = row as f64;
            row.mul_add(high, bottom)
        };
        let (wide, top) = (TITLE_BLOCK[0] * scale, at(rows.len() + 1));
        let mut line = |pen, ends| {
            let curve = Curve2::Line(ends);
            self.lines.push(Line { pen, curve });
        };
        for y in [bottom, at(1), top] {
            line(Pen::Border, [[left, y], [left + wide, y]]);
        }
        for row in 2..=rows.len() {
            line(Pen::Block, [[left, at(row)], [left + wide, at(row)]]);
        }
        let mut sides = vec![left];
        for column in COLUMNS {
            sides.push(column.mul_add(scale, sides[sides.len() - 1]));
        }
        for (index, x) in sides.iter().enumerate() {
            let outer = index == 0 || index == COLUMNS.len();
            let pen = if outer { Pen::Border } else { Pen::Block };
            line(pen, [[*x, bottom], [*x, top]]);
        }
        let heads = [
            words::drawing_list_number(),
            words::drawing_list_quantity(),
            words::drawing_list_name(),
            words::drawing_list_material(),
        ];
        let cells = rows.iter().map(|row| {
            [
                row.number.to_string(),
                row.quantity.to_string(),
                row.name.clone(),
                row.material.clone(),
            ]
        });
        let texts = std::iter::once(heads.map(str::to_owned)).chain(cells);
        for (row, texts) in texts.enumerate() {
            for ((words, x), column) in texts.iter().zip(&sides).zip(COLUMNS) {
                let room = 2.0f64.mul_add(-INSET, column) * scale;
                let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
                let (words, height) = fitting(&line, room, &[HEIGHT * scale]);
                if !words.is_empty() {
                    let at = [INSET.mul_add(scale, *x), at(row) + (high - height) / 2.0];
                    self.texts.push(Text::new(at, height, &words));
                }
            }
        }
        self.areas.push(Area {
            low: [left, bottom],
            high: [left + wide, top],
        });
    }
}

/// How a list falls into columns on its sheet.
struct Columns {
    /// How many rows each has but the last one.
    in_each: usize,
    /// What they take with their heads, the first one on the right.
    areas: Vec<Area>,
    left_over: usize,
}

impl Columns {
    fn of(sheet: &Sheet, rows: usize, at: Option<[Finite; 2]>) -> Self {
        let border = sheet.border();
        let block = sheet.title_block();
        // As small as the title block on paper it has to shrink for.
        let scale = block.size()[0] / TITLE_BLOCK[0];
        let (wide, high) = (block.size()[0], ROW * scale);
        let [right, bottom] = at.map_or([block.high[0], block.high[1]], |at| at.map(Finite::get));
        let bottom_least = if at.is_some() {
            border.low[1]
        } else {
            block.high[1]
        };
        let fit = |room: f64| -> usize {
            let count = (room / high + 1e-6).floor().max(0.0);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a sheet has room for a few hundred rows"
            )]
            let count = count as usize;
            count
        };
        #[expect(clippy::cast_precision_loss, reason = "a list is short")]
        let tall = |rows: usize| (rows + 1) as f64 * high;
        let bottom = (bottom.min(border.high[1] - tall(rows.max(1)))).max(bottom_least);
        // Its heads take a row of each column.
        let in_each = fit(border.high[1] - bottom).saturating_sub(1);
        let most = fit(border.size()[0] / wide * high).max(1);
        let count = match (rows, in_each) {
            // One without rows has its heads.
            (0, _) => 1,
            (_, 0) => 0,
            _ => rows.div_ceil(in_each).min(most),
        };
        #[expect(clippy::cast_precision_loss, reason = "a sheet has few columns")]
        let least = wide.mul_add(count as f64, border.low[0]);
        let right = right.max(least).min(border.high[0]);
        let mut left_over = rows;
        let mut areas = Vec::new();
        for index in 0..count {
            let own = left_over.min(in_each);
            left_over -= own;
            #[expect(clippy::cast_precision_loss, reason = "a sheet has few columns")]
            let left = wide.mul_add(-((index + 1) as f64), right);
            areas.push(Area {
                low: [left, bottom],
                high: [left + wide, bottom + tall(own)],
            });
        }
        Self {
            in_each,
            areas,
            left_over,
        }
    }
}
