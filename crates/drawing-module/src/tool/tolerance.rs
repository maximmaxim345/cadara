//! The tolerance and the own text of a dimension.

use super::{DrawingTool, Refusal};
use crate::{Dimension, DimensionText, LengthUnit, Measures, Tolerance};

/// The most a size may be off, in millimeters or degrees.
pub const LARGEST_DEVIATION: f64 = 1000.0;

/// The least it may be off that is written as more than nothing.
const SMALLEST_DEVIATION: f64 = 0.0001;

/// The letters each part of the own text of a dimension takes.
pub const OWN_LETTERS: usize = 100;

/// The letters of the tolerance zones of ISO 286, a hole's in capitals.
const ZONES: [&str; 28] = [
    "a", "b", "c", "cd", "d", "e", "ef", "f", "fg", "g", "h", "j", "js", "k", "m", "n", "p", "r",
    "s", "t", "u", "v", "x", "y", "z", "za", "zb", "zc",
];

/// The code of a fit a person typed, of one part like `H7` or of a hole with its shaft like
/// `H7/g6`.
///
/// # Errors
/// Returns [`Refusal::Fit`] for anything else.
pub fn fit(typed: &str) -> Result<String, Refusal> {
    let code: String = typed.chars().filter(|letter| *letter != ' ').collect();
    let known = match code.split_once('/') {
        Some((hole, shaft)) => is_zone(hole, true) && is_zone(shaft, false),
        None => is_zone(&code, true) || is_zone(&code, false),
    };
    known.then_some(code).ok_or(Refusal::Fit)
}

/// Whether `code` is a zone and a grade of ISO 286, of a hole or of a shaft.
fn is_zone(code: &str, hole: bool) -> bool {
    let end = code.find(|letter: char| !letter.is_ascii_alphabetic());
    let (zone, grade) = code.split_at(end.unwrap_or(code.len()));
    let case = if hole {
        zone.bytes().all(|letter| letter.is_ascii_uppercase())
    } else {
        zone.bytes().all(|letter| letter.is_ascii_lowercase())
    };
    let known = ZONES.contains(&zone.to_ascii_lowercase().as_str());
    let graded = matches!(grade, "01" | "0")
        || (!grade.starts_with('0')
            && grade.bytes().all(|digit| digit.is_ascii_digit())
            && grade
                .parse()
                .is_ok_and(|grade: u8| (1..=18).contains(&grade)));
    case && known && graded
}

/// `tolerance` as a dimension of `measures` has it.
fn tolerance_of(tolerance: Tolerance, measures: &Measures) -> Result<Tolerance, Refusal> {
    match &tolerance {
        Tolerance::Symmetric(off) => (SMALLEST_DEVIATION..=LARGEST_DEVIATION)
            .contains(&off.get())
            .then_some(tolerance)
            .ok_or(Refusal::Deviation),
        Tolerance::Limits { upper, lower } => {
            let [upper, lower] = [upper, lower].map(|limit| limit.get());
            let within = [upper, lower].iter().all(|limit| {
                *limit == 0.0 || (SMALLEST_DEVIATION..=LARGEST_DEVIATION).contains(&limit.abs())
            });
            (within && upper > lower)
                .then_some(tolerance)
                .ok_or(Refusal::Limits)
        }
        Tolerance::Fit(_) if !measures.takes_fit() => Err(Refusal::FitKind),
        Tolerance::Fit(code) => fit(code).map(Tolerance::Fit),
    }
}

/// Whether a drawing in `unit` writes every digit of `tolerance`: 4 of a millimeter or a degree, 6
/// of an inch.
fn is_written_whole(tolerance: &Tolerance, unit: LengthUnit, measures: &Measures) -> bool {
    let whole = |number: f64, digits: i32| {
        let last = number * 10_f64.powi(digits);
        (last - last.round()).abs() < 1e-6
    };
    let is_whole = |limit: f64| {
        let inches = unit == LengthUnit::Inches && !measures.is_angle();
        whole(limit, 4) || (inches && whole(limit / 25.4, 6))
    };
    match tolerance {
        Tolerance::Symmetric(off) => is_whole(off.get()),
        Tolerance::Limits { upper, lower } => is_whole(upper.get()) && is_whole(lower.get()),
        Tolerance::Fit(_) => true,
    }
}

/// Whether nobody sees `letter`. Some of these turn the ones after them around, so that a text
/// reads as another one than was typed.
const fn is_hidden(letter: char) -> bool {
    matches!(
        letter,
        '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
    )
}

/// `text` as it is saved, without the empty ends no one sees, `None` when nothing is left around
/// the number.
///
/// # Errors
/// Refuses a text over [`OWN_LETTERS`] or a line, one with hidden letters and one without words in
/// place of the number.
pub fn own_text(text: DimensionText) -> Result<Option<DimensionText>, Refusal> {
    let line = |text: &str| {
        let fits = text.chars().count() <= OWN_LETTERS && !text.chars().any(char::is_control);
        if text.chars().any(is_hidden) {
            return Err(Refusal::HiddenLetters);
        }
        fits.then(|| text.to_owned()).ok_or(Refusal::LongOwnText)
    };
    Ok(match text {
        DimensionText::Around { before, after } => {
            let (before, after) = (line(before.trim_start())?, line(after.trim_end())?);
            // Spaces alone would only push the number aside.
            let empty = before.trim().is_empty() && after.trim().is_empty();
            (!empty).then_some(DimensionText::Around { before, after })
        }
        DimensionText::Instead(text) if text.trim().is_empty() => return Err(Refusal::NoOwnText),
        DimensionText::Instead(text) => Some(DimensionText::Instead(line(text.trim())?)),
    })
}

/// Brings the tolerance and the text of `dimension` into the form they are saved in. In a preview
/// it loses what a finished one is refused for.
pub(super) fn settle(dimension: &mut Dimension, tool: &DrawingTool<'_>) -> Result<(), Refusal> {
    let text = dimension.text.take().map_or(Ok(None), own_text);
    dimension.text = if tool.unfinished {
        text.unwrap_or_default()
    } else {
        text?
    };
    // One that was there before may come from a drawing in another unit.
    let saved = tool.drawing.dimension(dimension.id);
    let kept = saved.is_some_and(|saved| saved.tolerance == dimension.tolerance);
    let unit = tool.drawing.length();
    let tolerance = (dimension.tolerance.take()).map(|given| {
        if matches!(dimension.text, Some(DimensionText::Instead(_))) {
            return Err(Refusal::ToleranceOfText);
        }
        let off = tolerance_of(given.off, &dimension.measures)?;
        (kept || is_written_whole(&off, unit, &dimension.measures))
            .then_some(off)
            .ok_or(Refusal::DeviationDigits)
    });
    let tolerance = tolerance.transpose();
    dimension.give(if tool.unfinished {
        tolerance.unwrap_or_default()
    } else {
        tolerance?
    });
    Ok(())
}
