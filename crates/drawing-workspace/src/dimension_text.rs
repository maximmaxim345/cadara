//! The rows of the Dimension dialog behind one line: the tolerance and the own text.

use crate::boundary::DialogMessage;
use crate::dialog::{segments, Dialog};
use crate::dimension_dialog::{DimensionDialog, DimensionMessage};
use crate::{says, DrawingWorkspace, Message, ViewCx};
use drawing_module::tool::{DimensionEdit, Refusal, OWN_LETTERS};
use drawing_module::{Dimension, DimensionText, Finite, LengthUnit, Quantity, Tolerance};
use iced::widget::{column, text};
use iced::Element;
use model_io::dimension::Writing;

/// How a tolerance is given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Off {
    #[default]
    None,
    Symmetric,
    Limits,
    Fit,
}

/// A field a person types into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Symmetric,
    Upper,
    Lower,
    Fit,
    Before,
    After,
    Instead,
}

/// The tolerance and the text as chosen and typed, its limits in the unit of the number.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Written {
    off: Off,
    /// What the dimension measured when the tolerance was given.
    of: Option<Quantity>,
    /// The saved tolerance until someone changes it. The fields may show it rounded.
    kept: Option<Tolerance>,
    /// Stays with the digits in the dialog and its undo steps.
    pub unit: LengthUnit,
    symmetric: String,
    upper: String,
    lower: String,
    fit: String,
    /// The text stands in place of the number.
    own: bool,
    before: String,
    after: String,
    instead: String,
}

/// Messages of the rows.
#[derive(Debug, Clone)]
pub enum WrittenMessage {
    /// Folds the rows in or out.
    Fold,
    Off(Off),
    /// Whether a text takes the place of the number.
    Own(bool),
    Type(Part, String),
}

/// A limit a person typed, in millimeters or degrees.
fn read_limit(typed: &str, factor: f64) -> Option<Finite> {
    let limit = typed.trim().replace(',', ".").parse::<f64>().ok()?;
    Finite::try_from(limit * factor).ok()
}

/// What a limit in `unit` times is in millimeters, for an angle one degree.
const fn factor(unit: LengthUnit, angle: bool) -> f64 {
    match unit {
        LengthUnit::Inches if !angle => 25.4,
        _ => 1.0,
    }
}

impl Written {
    pub fn of(dimension: &Dimension, unit: LengthUnit) -> Self {
        let given = dimension.tolerance.as_ref();
        let angle = given.is_some_and(|given| given.on == Quantity::Angle);
        // Only as many digits as it needs, without the sign of degrees.
        let writing = Writing {
            unit,
            decimals: Some(0),
        };
        let typed = |limit: Finite| {
            let written = writing.deviation(limit.get(), angle);
            written.trim_end_matches('°').to_owned()
        };
        let mut written = Self {
            unit,
            of: given.map(|given| given.on),
            kept: given.map(|given| given.off.clone()),
            ..Self::default()
        };
        match given.map(|given| &given.off) {
            None => {}
            Some(Tolerance::Symmetric(off)) => {
                written.off = Off::Symmetric;
                written.symmetric = typed(*off);
            }
            Some(Tolerance::Limits { upper, lower }) => {
                written.off = Off::Limits;
                [written.upper, written.lower] = writing
                    .limits(upper.get(), lower.get(), angle)
                    .map(|text| text.trim_end_matches('°').to_owned());
            }
            Some(Tolerance::Fit(code)) => {
                written.off = Off::Fit;
                written.fit.clone_from(code);
            }
        }
        match &dimension.text {
            None => {}
            Some(DimensionText::Around { before, after }) => {
                written.before.clone_from(before);
                written.after.clone_from(after);
            }
            Some(DimensionText::Instead(text)) => {
                written.own = true;
                written.instead.clone_from(text);
            }
        }
        written
    }

    const fn part(&mut self, part: Part) -> &mut String {
        match part {
            Part::Symmetric => &mut self.symmetric,
            Part::Upper => &mut self.upper,
            Part::Lower => &mut self.lower,
            Part::Fit => &mut self.fit,
            Part::Before => &mut self.before,
            Part::After => &mut self.after,
            Part::Instead => &mut self.instead,
        }
    }

    /// Something is set, so its rows stay in sight.
    fn is_set(&self) -> bool {
        self.off != Off::None || self.own || !self.before.is_empty() || !self.after.is_empty()
    }

    /// Chooses how the tolerance is given, starting from a usual one for sizes in `unit`.
    fn choose(&mut self, off: Off, unit: LengthUnit, of: Quantity) {
        (self.off, self.of, self.kept) = (off, Some(of), None);
        if self.symmetric.is_empty() && self.upper.is_empty() && self.lower.is_empty() {
            self.unit = unit;
        }
        let usual = match self.unit {
            _ if of == Quantity::Angle => "0.5",
            LengthUnit::Millimeters => "0.1",
            LengthUnit::Inches => "0.005",
        };
        let start = |typed: &mut String, usual: String| {
            if typed.is_empty() {
                *typed = usual;
            }
        };
        match off {
            Off::None => {}
            Off::Symmetric => start(&mut self.symmetric, usual.into()),
            Off::Limits => {
                start(&mut self.upper, usual.into());
                start(&mut self.lower, format!("-{usual}"));
            }
            Off::Fit => start(&mut self.fit, "H7".into()),
        }
    }

    fn type_in(&mut self, part: Part, typed: &str, of: Quantity) {
        if !matches!(part, Part::Before | Part::After | Part::Instead) {
            (self.of, self.kept) = (Some(of), None);
        }
        *self.part(part) = typed.chars().take(OWN_LETTERS).collect();
    }

    fn tolerance(&self, angle: bool) -> Result<Option<Tolerance>, Refusal> {
        let read =
            |typed: &str, refusal| read_limit(typed, factor(self.unit, angle)).ok_or(refusal);
        // No number is left it could belong to.
        if self.own {
            return Ok(None);
        }
        if self.kept.is_some() && self.off != Off::None {
            return Ok(self.kept.clone());
        }
        Ok(match self.off {
            Off::None => None,
            Off::Symmetric => Some(Tolerance::Symmetric(read(
                &self.symmetric,
                Refusal::Deviation,
            )?)),
            Off::Limits => Some(Tolerance::Limits {
                upper: read(&self.upper, Refusal::Limits)?,
                lower: read(&self.lower, Refusal::Limits)?,
            }),
            Off::Fit => Some(Tolerance::Fit(self.fit.clone())),
        })
    }

    fn text(&self) -> Option<DimensionText> {
        if self.own {
            return Some(DimensionText::Instead(self.instead.clone()));
        }
        let (before, after) = (self.before.clone(), self.after.clone());
        (!before.is_empty() || !after.is_empty()).then_some(DimensionText::Around { before, after })
    }

    /// A preview leaves out what can't be read yet.
    fn read(&self, of: Quantity, preview: bool) -> Result<Option<Tolerance>, Refusal> {
        let value = self.tolerance(of == Quantity::Angle);
        if preview {
            Ok(value.unwrap_or_default())
        } else {
            value
        }
    }

    /// Puts its tolerance and text onto a new dimension.
    pub fn put_on(&self, dimension: &mut Dimension, preview: bool) -> Result<(), Refusal> {
        dimension.give(self.read(dimension.measures.quantity(), preview)?);
        dimension.text = self.text();
        Ok(())
    }

    /// Text and tolerance are separate edits. Leave an untouched field to the current drawing.
    pub fn edit_since(
        &self,
        opened: &Self,
        saved: &Dimension,
        edit: &mut DimensionEdit,
        preview: bool,
    ) -> Result<(), Refusal> {
        let text = self.text();
        if text != opened.text() && text != saved.text {
            edit.text = Some(text);
        }
        let of = edit.measures.as_ref().unwrap_or(&saved.measures).quantity();
        // The tool removes an incompatible tolerance with the measure or replacement text.
        if self.own || self.drops(of) {
            return Ok(());
        }
        let tolerance = self.read(of, preview)?;
        let original = opened.kept.as_ref().filter(|_| opened.of == Some(of));
        let current = saved
            .tolerance
            .as_ref()
            .filter(|given| given.on == of)
            .map(|given| &given.off);
        if tolerance.as_ref() != original && tolerance.as_ref() != current {
            edit.tolerance = Some(tolerance);
        }
        Ok(())
    }

    /// The letters of its texts.
    pub fn letters(&self) -> String {
        if self.own {
            return self.instead.clone();
        }
        [self.before.as_str(), self.after.as_str()].concat()
    }

    /// Those of its texts that are others than `before`, one on each line.
    pub fn typed_since(&self, before: &Self) -> String {
        let texts = if self.own {
            vec![(&self.instead, &before.instead)]
        } else {
            vec![(&self.before, &before.before), (&self.after, &before.after)]
        };
        let changed = texts.into_iter().filter(|(now, before)| now != before);
        let changed: Vec<_> = changed.map(|(now, _)| now.as_str()).collect();
        changed.join("\n").trim().to_owned()
    }

    /// Whether its tolerance was given for another quantity than `now`.
    fn drops(&self, now: Quantity) -> bool {
        self.off != Off::None && !self.own && self.of != Some(now)
    }

    /// It beside a number of `now`, without a tolerance of something else.
    pub fn beside(mut self, now: Quantity) -> Self {
        if self.drops(now) {
            (self.off, self.kept) = (Off::None, None);
        }
        self
    }
}

/// `number` as a dimension shows it with the unit of a length behind it.
pub fn with_unit(number: &str, unit: LengthUnit) -> String {
    if number.ends_with('°') {
        return number.to_owned();
    }
    let unit = match unit {
        LengthUnit::Millimeters => "mm",
        LengthUnit::Inches => "in",
    };
    format!("{number} {unit}")
}

impl DrawingWorkspace {
    pub(crate) fn update_written(&mut self, cx: &ViewCx<'_>, message: WrittenMessage) {
        let Some(Dialog::Dimension(dialog)) = &self.dialog else {
            return;
        };
        let unit = Self::drawing(cx.view, self.data).length();
        let (of, now) = self.written_now(cx, dialog);
        let Some(Dialog::Dimension(dialog)) = &mut self.dialog else {
            return;
        };
        let mut choice = dialog.choices.now.clone();
        choice.written = now;
        match message {
            WrittenMessage::Fold => {
                dialog.unfolded = !dialog.unfolded;
                return;
            }
            WrittenMessage::Off(off) => choice.written.choose(off, unit, of),
            WrittenMessage::Own(own) => choice.written.own = own,
            WrittenMessage::Type(part, typed) => {
                // Another field is another step.
                if dialog.typed.replace(part).is_some_and(|last| last != part) {
                    dialog.choices.end_typing();
                }
                choice.written.type_in(part, &typed, of);
                dialog.choices.type_in(Some(choice));
                return;
            }
        }
        // The rows stay when nothing is set in them again.
        dialog.unfolded = true;
        dialog.choices.set(choice);
    }

    /// What `dialog` measures now, a length before the first pick, and its tolerance and text.
    fn written_now(&self, cx: &ViewCx<'_>, dialog: &DimensionDialog) -> (Quantity, Written) {
        let written = dialog.choices.now.written.clone();
        match self.measured_now(cx, dialog) {
            Some(now) => {
                let of = now.measures.quantity();
                (of, written.beside(of))
            }
            None => (Quantity::Size, written),
        }
    }

    /// What the numbers of `dialog` say that a person may not expect: a tolerance that went, too
    /// few decimals for the one it has, and a text in place of the number.
    pub(crate) fn written_warnings(
        &self,
        cx: &ViewCx<'_>,
        unit: LengthUnit,
        dialog: &DimensionDialog,
    ) -> Vec<String> {
        let now = self.measured_now(cx, dialog);
        let written = &dialog.choices.now.written;
        let dropped = now.is_some_and(|now| written.drops(now.measures.quantity()));
        let dropped = dropped.then(|| says::drawing_tolerance_dropped().to_owned());
        let read = self.dimensions.last(dialog.id);
        let finer = (read.and_then(|read| read.finer())).filter(|_| !written.own);
        let coarse = finer.map(|finer| says::drawing_number_coarse(with_unit(finer, unit)));
        let own = self.own_text_warning(unit, dialog);
        (dropped.into_iter()).chain(coarse).chain(own).collect()
    }

    /// Why the tolerance or the text of the open dialog can't be written.
    pub(crate) fn written_refused(&self, cx: &ViewCx<'_>) -> Option<Refusal> {
        let Some(Dialog::Dimension(dialog)) = &self.dialog else {
            return None;
        };
        if !dialog.new {
            return self.dimension_changes(cx, self.tool(cx), dialog).err();
        }
        let mut now = self.measured_now(cx, dialog)?;
        let (_, written) = self.written_now(cx, dialog);
        let tool = self.tool(cx).reading_tolerance_in(written.unit);
        let put = written.put_on(&mut now, false);
        put.and_then(|()| tool.settled(now)).err()
    }

    /// The rows behind their line.
    pub(crate) fn written_rows<'a>(
        &self,
        cx: &ViewCx<'a>,
        dialog: &'a DimensionDialog,
    ) -> Element<'a, Message> {
        let send = |message| Message::Dialog(DialogMessage::Dimension(message));
        let chosen = |message| Some(DialogMessage::Dimension(DimensionMessage::Written(message)));
        let (of, now) = self.written_now(cx, dialog);
        let set = now.is_set();
        let open = set || dialog.unfolded;
        let fold = send(DimensionMessage::Written(WrittenMessage::Fold));
        let line = says::drawing_more_dimension();
        // Rows with something in them stay in sight, so nothing is left to fold.
        let line: Element<'a, Message> = if set {
            text(line).size(icara::theme::TEXT_SMALL).into()
        } else {
            icara::fold_line(line, open, Some(fold)).into()
        };
        if !open {
            return line;
        }
        let type_in = move |part| {
            move |typed| send(DimensionMessage::Written(WrittenMessage::Type(part, typed)))
        };
        let unit = match now.unit {
            _ if of == Quantity::Angle => "°",
            LengthUnit::Millimeters => "mm",
            LengthUnit::Inches => "in",
        };
        let limit = |label, typed: &String, part| {
            icara::value_field(label, typed.clone(), unit)
                .on_input(type_in(part))
                .on_submit(Message::Confirm)
        };
        let typed = &dialog.choices.now.written;
        let line_of = |label, typed: &'a str, part| {
            icara::text_field(label, typed, "", type_in(part)).on_submit(Message::Confirm)
        };
        let mut rows = column![].spacing(8);
        if !now.own {
            let ways = [
                (says::drawing_tolerance_none(), Off::None),
                (says::drawing_tolerance_off(), Off::Symmetric),
                (says::drawing_tolerance_limits(), Off::Limits),
                (says::drawing_tolerance_fit(), Off::Fit),
            ];
            rows = rows.push(segments(says::drawing_tolerance(), now.off, ways, |off| {
                chosen(WrittenMessage::Off(off))
            }));
            rows = match now.off {
                Off::None => rows,
                Off::Symmetric => rows.push(limit(
                    says::drawing_tolerance_off(),
                    &now.symmetric,
                    Part::Symmetric,
                )),
                Off::Limits => rows
                    .push(limit(
                        says::drawing_tolerance_upper(),
                        &now.upper,
                        Part::Upper,
                    ))
                    .push(limit(
                        says::drawing_tolerance_lower(),
                        &now.lower,
                        Part::Lower,
                    )),
                Off::Fit => rows.push(line_of(
                    says::drawing_tolerance_fit(),
                    &typed.fit,
                    Part::Fit,
                )),
            };
        }
        let numbers = [
            (says::drawing_number_measured(), false),
            (says::drawing_number_own(), true),
        ];
        rows = rows.push(segments(says::drawing_number(), now.own, numbers, |own| {
            chosen(WrittenMessage::Own(own))
        }));
        rows = if now.own {
            rows.push(line_of(
                says::drawing_text_instead(),
                &typed.instead,
                Part::Instead,
            ))
        } else {
            rows.push(line_of(
                says::drawing_text_before(),
                &typed.before,
                Part::Before,
            ))
            .push(line_of(
                says::drawing_text_after(),
                &typed.after,
                Part::After,
            ))
        };
        column![line, rows].spacing(4).into()
    }

    /// What says that the text of `dialog` is no measured number.
    fn own_text_warning(&self, unit: LengthUnit, dialog: &DimensionDialog) -> Option<String> {
        dialog.choices.now.written.own.then(|| {
            let number = (self.dimensions.last(dialog.id)).filter(|read| read.value().is_some());
            number.map_or_else(
                || says::drawing_own_text_unmeasured().to_owned(),
                |read| says::drawing_own_text_warning(with_unit(read.number(), unit)),
            )
        })
    }
}
