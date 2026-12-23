//! What the Interference panel lists, and the size typed under which a gap counts.

use super::Limit;
use crate::ui::numbers::format_significant;
use assembly_module::interference::{Check, Gap, Overlap, PieceId};
use modeling_module::expression::{Expression, ExpressionError, Units};
use modeling_module::number::Unit;

/// The largest size gaps are listed below, in millimeters.
const MOST: f64 = 10.0;

/// One row of the panel.
#[derive(Debug, Clone)]
pub struct Row {
    pub parts: [PieceId; 2],
    pub found: Found,
}

/// What a check found of a listed pair.
#[derive(Debug, Clone, Copy)]
pub enum Found {
    /// The volume shared, in cubic millimeters.
    Overlap(f64),
    /// The kernel can't compare them.
    Failed,
    Gap(Gap),
    Touching([f64; 3]),
}

impl Found {
    /// Its place among the lists of the panel.
    pub const fn order(&self) -> usize {
        match self {
            Self::Overlap(_) => 0,
            Self::Failed => 1,
            Self::Gap(_) => 2,
            Self::Touching(_) => 3,
        }
    }

    /// Places the largest overlap and the smallest gap first.
    const fn rank(&self) -> f64 {
        match self {
            Self::Overlap(volume) => -*volume,
            Self::Gap(gap) => gap.distance,
            Self::Failed | Self::Touching(_) => 0.0,
        }
    }

    pub fn value(&self, units: Units) -> String {
        let suffix = units.length.suffix();
        let per_unit = units.length.millimeters();
        match self {
            Self::Overlap(volume) => format!(
                "{} {suffix}\u{b3}",
                format_significant(volume / per_unit.powi(3), 6)
            ),
            Self::Failed => "Can't be checked".into(),
            Self::Gap(gap) if gap.least < gap.distance => {
                format!("At most {}", length(gap.distance, units))
            }
            Self::Gap(gap) => length(gap.distance, units),
            Self::Touching(_) => "Touching".into(),
        }
    }
}

/// `millimeters` with three significant digits and its unit.
pub fn length(millimeters: f64, units: Units) -> String {
    let value = format_significant(millimeters / units.length.millimeters(), 3);
    format!("{value} {}", units.length.suffix())
}

/// The overlapping pairs `check` found, those the kernel can't compare, the gaps below `limit`
/// millimeters and the touching pairs, in this order.
pub fn of(check: &Check, limit: f64) -> Vec<Row> {
    let mut rows: Vec<Row> = check
        .pairs()
        .into_iter()
        .filter_map(|pair| {
            let found = match pair.overlap? {
                Overlap::Interference { volume, .. } => Found::Overlap(volume),
                Overlap::Failed | Overlap::BrokeDown => Found::Failed,
                // The kernel can find a gap of exactly the size a rounding below it.
                Overlap::Clear(gap) if gap.least < limit - 1e-6 => Found::Gap(gap),
                Overlap::Clear(_) => return None,
                Overlap::Contact(at) => Found::Touching(at),
            };
            Some(Row {
                parts: pair.parts,
                found,
            })
        })
        .collect();
    rows.sort_by(|a, b| {
        let order = a.found.order().cmp(&b.found.order());
        order.then(a.found.rank().total_cmp(&b.found.rank()))
    });
    rows
}

impl Limit {
    /// Keeps `text`, typed in `units`, and the size it reads as, if it does.
    pub(super) fn type_in(&mut self, text: String, units: Units) {
        if let Ok(size) = read(&text, units) {
            self.millimeters = size;
        }
        self.typed = Some((text, units));
    }

    /// What the field shows in `units`.
    pub(super) fn text(&self, units: Units) -> String {
        match &self.typed {
            Some((text, typed)) if *typed == units || self.error().is_some() => text.clone(),
            _ => format_significant(self.millimeters / units.length.millimeters(), 3),
        }
    }

    /// Why the text typed is no size.
    pub(super) fn error(&self) -> Option<String> {
        let (text, units) = self.typed.as_ref()?;
        read(text, *units).err()
    }
}

/// The size `text` stands for in `units`, in millimeters.
fn read(text: &str, units: Units) -> Result<f64, String> {
    match Expression::new(text, units).evaluate(Unit::Millimeter, &[]) {
        // The size the error names passes, though it is rounded.
        Ok(size) if size > MOST * 1.001 => Err(format!("Enter {} or less.", length(MOST, units))),
        Ok(size) if size >= 0.0 => Ok(size),
        Ok(_) => Err("Enter 0 or more.".into()),
        Err(ExpressionError::Invalid) => Err("Enter a length, like 0.2 or 0.2 mm.".into()),
        Err(e) => Err(e.to_string()),
    }
}
