//! The Parameters panel and the parameter completions of number fields, shared by both workspaces.

use crate::look_up::{LookUp, LookUps};
use icara::menu_item;
use iced::keyboard::{key::Named, Key};
use modeling_module::expression::{self, AngleUnit, Expression, Parameter, Units};
use modeling_module::number::Unit;
use modeling_module::persistent_data::{ParameterReads, TypedNote};
use uuid::Uuid;

pub use modeling_module::number_text::value_in;

pub const NAME_FIELD: &str = "parameter-name";
pub const EXPRESSION_FIELD: &str = "parameter-expression";
/// Widest the name column of the Parameters rows grows, past which names end in an ellipsis.
const NAME_COLUMN_MAX: f32 = 90.0;
/// What a note keeps free at its right end, where the panel's scrollbar (10 px) draws over its
/// rows, with the rows' own 4 px.
const SCROLLBAR_ROOM: f32 = 14.0;

/// A parameter row being typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParamEdit {
    /// The parameter's name before the edit, `None` for a new row.
    pub original: Option<String>,
    pub name: String,
    pub expression: String,
    /// The value's text when the row opened, which saves nothing while it stays.
    pub opened: String,
    /// Saving what the fields hold now was refused.
    pub refused: bool,
    /// The parameter as the fields last took it, `None` for a new row.
    taken: Option<Parameter>,
}

impl ParamEdit {
    /// The row of `parameter`, opened for typing with `text` as its value.
    #[must_use]
    pub fn of(parameter: &Parameter, text: String) -> Self {
        Self {
            original: Some(parameter.name.clone()),
            name: parameter.name.clone(),
            expression: text.clone(),
            opened: text,
            refused: false,
            taken: Some(parameter.clone()),
        }
    }

    pub fn set_name(&mut self, text: String) {
        self.name = text;
        self.refused = false;
    }

    pub fn set_expression(&mut self, text: String) {
        self.expression = text;
        self.refused = false;
    }

    /// The row as typed so far, `None` while it says what is saved. A parameter that is deleted
    /// meanwhile keeps its row, so only the document takes it along.
    #[must_use]
    pub fn typed(&self) -> Option<workspace::Typed> {
        let saved = self.original.as_deref().unwrap_or_default();
        if self.name == saved && self.expression == self.opened {
            return None;
        }
        let filled = [&self.name, &self.expression];
        let filled: Vec<_> = filled
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .collect();
        workspace::Typed::of_document(&filled.join(" = "))
    }
}

/// The field of a parameter row an [`EditError`] is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditField {
    Name,
    Value,
}

/// Why a [`ParamEdit`] can't be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditError {
    pub field: EditField,
    pub message: String,
    /// More typing can mend it, so it shows only once saving was refused.
    pub unfinished: bool,
}

/// Gives the row `edit` types into what changed of its parameter in `own` meanwhile, keeping
/// what was typed. `text` is what the value of a parameter opens as.
///
/// Once the parameter was deleted, a row without anything typed closes, any other becomes a new
/// row, with the notice that says so.
pub fn follow(
    edit: &mut Option<ParamEdit>,
    own: &[Parameter],
    text: impl FnOnce(&Parameter) -> String,
) -> Option<String> {
    let open = edit.as_mut()?;
    let taken = open.taken.as_ref()?;
    let typed_name = open.name != taken.name;
    let typed_expression = open.expression != open.opened;
    if let Some(now) = own.iter().find(|p| p.id == taken.id) {
        if now != taken {
            let mut row = ParamEdit::of(now, text(now));
            row.refused = open.refused;
            if typed_name {
                row.name = std::mem::take(&mut open.name);
            }
            if typed_expression {
                row.expression = std::mem::take(&mut open.expression);
            }
            *open = row;
        }
        return None;
    }
    let notice = format!(
        "{} was deleted since. {} adds it again.",
        taken.name,
        icara::pointer::enter_word()
    );
    if !typed_name && !typed_expression {
        *edit = None;
        return None;
    }
    open.original = None;
    open.taken = None;
    Some(notice)
}

/// What stands in for each parameter of `was` that `now` holds under another name or no more:
/// its name and the new name, or the value it had in `scope`, to be put in place in this order.
#[must_use]
pub fn replaced(
    was: &[Parameter],
    now: &[Parameter],
    scope: &[Parameter],
) -> Vec<(String, String)> {
    let mut left: Vec<(String, String)> = was
        .iter()
        .filter_map(|p| {
            let to = match now.iter().find(|n| n.id == p.id) {
                Some(same) if same.name == p.name => return None,
                Some(renamed) => renamed.name.clone(),
                None if now.iter().any(|n| n.name == p.name) => return None,
                None => expression::parameter_literal(&p.name, scope)?,
            };
            Some((p.name.clone(), to))
        })
        .collect();
    // A name another parameter gave up is replaced before it is given again.
    let mut ordered = Vec::new();
    while !left.is_empty() {
        let free = |(_, to): &(String, String)| left.iter().all(|(from, _)| from != to);
        if let Some(next) = left.iter().position(free) {
            ordered.push(left.remove(next));
            continue;
        }
        // Parameters that swapped names: one of them waits under a name nothing has.
        let mut waiting = format!("{}_swapped", left[0].0);
        while [was, now, scope]
            .iter()
            .any(|all| all.iter().any(|p| p.name == waiting))
        {
            waiting.push('_');
        }
        let from = std::mem::replace(&mut left[0].0, waiting.clone());
        ordered.push((from, waiting));
    }
    ordered
}

/// The parameters of `scope` a dialog showing `texts` is kept with, none when it names no parameter.
#[must_use]
pub fn kept_with<'a>(
    mut texts: impl Iterator<Item = &'a str>,
    scope: &[Parameter],
) -> Vec<Parameter> {
    if texts.any(|text| !expression::names(text).is_empty()) {
        scope.to_vec()
    } else {
        Vec::new()
    }
}

impl ParamEdit {
    /// A new row with nothing typed, which closes without a word.
    #[must_use]
    pub fn is_blank(&self) -> bool {
        self.original.is_none() && self.name.trim().is_empty() && self.expression.trim().is_empty()
    }
}

#[derive(Debug, Clone)]
pub enum ParamMessage {
    Add,
    Edit(String),
    /// Opens the row for editing with its value selected.
    EditValue(String),
    Select(String),
    NameInput(String),
    ExpressionInput(String),
    /// Enter in the name field, which moves on to a value still to be typed and else saves.
    NameEntered,
    Commit,
    AskDelete(String),
    ConfirmDelete,
    CancelDelete,
    ShowUses(String),
}

/// A completion offered under a number field while a name is typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suggestion {
    Use(String),
    Create(String),
}

/// The word being typed at the end of `text`, empty when it is not a name.
#[must_use]
pub fn typed_name(text: &str) -> &str {
    let start = text
        .char_indices()
        .rev()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let word = &text[start..];
    if word.starts_with(|c: char| c.is_alphabetic() || c == '_') {
        word
    } else {
        ""
    }
}

/// Completions of `scope` for the name typed at the end of `text`, with Create when `create` allows
/// it and the name is no longer than a parameter's may be.
#[must_use]
pub fn suggestions(scope: &[Parameter], text: &str, create: bool) -> Vec<Suggestion> {
    let word = typed_name(text);
    if word.is_empty() {
        return vec![];
    }
    let lower = word.to_lowercase();
    let mut out: Vec<Suggestion> = scope
        .iter()
        .filter(|p| p.name != word && p.name.to_lowercase().starts_with(&lower))
        .map(|p| Suggestion::Use(p.name.clone()))
        .collect();
    let new = word.len() <= expression::MAX_NAME && scope.iter().all(|p| p.name != word);
    if create && new && expression::valid_name(word) {
        out.push(Suggestion::Create(word.to_string()));
    }
    out
}

/// Tallest the list of names under a number field grows before it scrolls.
const NAMES_HEIGHT: f32 = 200.0;

/// The list of `suggestions` under a number field with the values `reads` gives them, `None` when
/// there are none. Tab takes the first.
pub fn suggestion_list<'a, M: Clone + 'a>(
    suggestions: Vec<Suggestion>,
    reads: &ParameterReads,
    on: impl Fn(Suggestion) -> M,
) -> Option<iced::Element<'a, M>> {
    if suggestions.is_empty() {
        return None;
    }
    let lines = suggestions.into_iter().enumerate().map(|(i, suggestion)| {
        let line = match &suggestion {
            Suggestion::Use(name) if i == 0 => (format!("{name}   Tab"), value_named(reads, name)),
            Suggestion::Use(name) => (name.clone(), value_named(reads, name)),
            Suggestion::Create(name) => (
                format!("Create parameter \u{201c}{name}\u{201d}"),
                String::new(),
            ),
        };
        (line, on(suggestion))
    });
    Some(name_lines(lines))
}

/// The list the `fx` of a number field opens at a caret after `before`.
///
/// It holds the parameters of `reads` with their values, only those begun with the name `before`
/// ends in where there are any. `on` makes the message of a picked name.
pub fn name_list<'a, M: Clone + 'a>(
    reads: &ParameterReads,
    before: &str,
    on: impl Fn(String) -> M,
) -> iced::Element<'a, M> {
    let names = names(reads.scope(), before);
    if names.is_empty() {
        return iced::widget::container(
            iced::widget::text("Add a parameter in the Parameters panel first.")
                .size(icara::theme::TEXT_SMALL),
        )
        .style(icara::theme::panel_style)
        .padding([6, 8])
        .into();
    }
    name_lines(names.into_iter().map(|name| {
        let line = (name.clone(), value_named(reads, &name));
        (line, on(name))
    }))
}

/// The lines of a list of names under a number field: a label with a value, and what it sends.
fn name_lines<'a, M: Clone + 'a>(
    lines: impl Iterator<Item = ((String, String), M)>,
) -> iced::Element<'a, M> {
    let lines = lines.map(|((label, value), message)| {
        icara::valued_link_button(label, value, Some(message)).into()
    });
    let list = icara::scrollable(iced::widget::column(lines));
    iced::widget::container(iced::widget::container(list).max_height(NAMES_HEIGHT))
        .style(icara::theme::panel_style)
        .padding(2)
        .into()
}

/// The names of `scope` the `fx` of a number field lists at a caret after `before`.
#[must_use]
pub fn names(scope: &[Parameter], before: &str) -> Vec<String> {
    let begun = suggestions(scope, before, false);
    if begun.is_empty() {
        return scope.iter().map(|p| p.name.clone()).collect();
    }
    let begun = begun.into_iter().map(|suggestion| match suggestion {
        Suggestion::Use(name) | Suggestion::Create(name) => name,
    });
    begun.collect()
}

/// `text` with `name` in place of its `selection`, in bytes, and of the start of `name` typed
/// before it, and the caret after the name.
#[must_use]
pub fn put_name(text: &str, selection: std::ops::Range<usize>, name: &str) -> (String, usize) {
    let (before, after) = (&text[..selection.start], &text[selection.end..]);
    let word = typed_name(before);
    let begun = name.to_lowercase().starts_with(&word.to_lowercase());
    let stem = &before[..before.len() - if begun { word.len() } else { 0 }];
    (format!("{stem}{name}{after}"), stem.len() + name.len())
}

/// The value of the parameter `name`, empty when it has none.
fn value_named(reads: &ParameterReads, name: &str) -> String {
    let parameter = reads.scope().iter().find(|p| p.name == name);
    parameter
        .and_then(|parameter| read_value(reads, parameter))
        .unwrap_or_default()
}

/// The value of `parameter` in the document whose formulas are `reads`, in its units.
#[must_use]
pub fn read_value(reads: &ParameterReads, parameter: &Parameter) -> Option<String> {
    value_in(
        &reads.with_unit(parameter),
        reads.scope(),
        reads.unit(parameter),
        reads.units(),
    )
}

/// The expression of a new parameter holding `value` of `unit`, written in `units` when that is exact.
#[must_use]
pub fn value_parameter_text(units: Units, unit: Unit, value: f64) -> String {
    let (suffix, stored) = match (unit, units.angle) {
        (Unit::Millimeter, _) => (units.length.suffix(), "mm"),
        (Unit::Degree, AngleUnit::Degree) => ("deg", "deg"),
        (Unit::Degree, AngleUnit::Radian) => ("rad", "deg"),
        (Unit::Count | Unit::Percent | Unit::Turns | Unit::Factor, _) => ("", ""),
    };
    let shown = crate::ui::numbers::value_text(units, unit, value);
    let exact = shown
        .parse::<f64>()
        .is_ok_and(|v| v.mul_add(units.factor(unit), -value).abs() <= 1e-9 * value.abs().max(1.0));
    let text = if exact {
        format!("{shown} {suffix}")
    } else {
        format!("{value} {stored}")
    };
    text.trim_end().to_string()
}

/// The parameters of `own` as they are after saving `edit`.
fn edited(own: &[Parameter], edit: &ParamEdit, units: Units) -> Vec<Parameter> {
    let name = edit.name.trim();
    let mut parameters: Vec<Parameter> = own
        .iter()
        .filter(|p| Some(&p.name) != edit.original.as_ref())
        .cloned()
        .map(|mut p| {
            if let Some(original) = &edit.original {
                p.expression.text = expression::replace_name(&p.expression.text, original, name);
            }
            p
        })
        .collect();
    parameters.push(Parameter {
        id: Uuid::nil(),
        name: name.to_string(),
        expression: Expression::new(edit.expression.trim(), units),
    });
    parameters
}

/// Why `edit` can't be saved into `own`, which also reads `outer`, `None` when it can. The formulas
/// read the parameters as `reads` says.
#[must_use]
pub fn edit_error(
    own: &[Parameter],
    outer: &[Parameter],
    edit: &ParamEdit,
    reads: &ParameterReads,
    units: Units,
) -> Option<EditError> {
    let error = |field, unfinished, message: String| {
        Some(EditError {
            field,
            message,
            unfinished,
        })
    };
    let name = edit.name.trim();
    if name.is_empty() {
        return error(EditField::Name, false, "Enter a name.".into());
    }
    if expression::is_unit(name) {
        let message = format!("\u{201c}{name}\u{201d} is a unit.");
        return error(EditField::Name, true, message);
    }
    if !expression::valid_name(name) {
        let message = "Use letters, digits and _, not starting with a digit.";
        return error(EditField::Name, false, message.into());
    }
    if edit.original.as_deref() != Some(name) && own.iter().any(|p| p.name == name) {
        let message = format!("There already is a parameter \u{201c}{name}\u{201d}.");
        return error(EditField::Name, true, message);
    }
    if edit.expression.trim().is_empty() {
        return error(EditField::Value, true, "Enter a value, like 10 mm.".into());
    }
    let mut candidate = edited(own, edit, units);
    let shown: Vec<Parameter> = outer
        .iter()
        .filter(|p| candidate.iter().all(|c| c.name != p.name))
        .cloned()
        .collect();
    candidate.extend(shown);
    if let Err(e) = expression::parameter_value(name, &candidate) {
        return error(EditField::Value, false, e.to_string());
    }
    let kept = own.iter().any(|p| {
        Some(&p.name) == edit.original.as_ref() && p.expression.text == edit.expression.trim()
    });
    let saved = candidate.iter().find(|p| p.name == name)?;
    (!kept)
        .then(|| {
            let unit = reads.unit_in_place(edit.original.as_deref(), saved, &candidate);
            size_refusal(saved, &candidate, unit)
        })
        .flatten()
        .and_then(|refusal| error(EditField::Value, false, refusal.into()))
}

/// Why `parameter`, which reads as a `unit`, takes no value as long as it has in `scope`, `None`
/// when it does.
#[must_use]
pub fn size_refusal(
    parameter: &Parameter,
    scope: &[Parameter],
    unit: Option<Unit>,
) -> Option<&'static str> {
    let unit = unit?;
    unit.size_refusal(parameter.expression.evaluate(unit, scope).ok()?)
}

/// Why renaming the row of `edit` does nothing, asking `may_replace` whether the expressions reading it may take the new name.
#[must_use]
pub fn rename_too_long(
    edit: &ParamEdit,
    may_replace: impl FnOnce(&str, &str) -> bool,
) -> Option<EditError> {
    let from = edit.original.as_deref()?;
    let to = edit.name.trim();
    (from != to && !may_replace(from, to)).then(|| EditError {
        field: EditField::Name,
        message: format!(
            "Too many values use \u{201c}{from}\u{201d} for a name this long. Enter a shorter one."
        ),
        unfinished: false,
    })
}

/// The notice when parameter `name` stays, since putting its value where it is used makes the expressions too long.
#[must_use]
pub fn kept_notice(name: &str) -> String {
    format!("\u{201c}{name}\u{201d} stays, too many values use it to write its value into each.")
}

/// What saving a valid edit of a row of `own` changes.
pub struct Saved {
    /// The parameter to set under the row's old name, `None` when its expression is unchanged.
    pub set: Option<Parameter>,
    /// The old name when the row was renamed.
    pub renamed: Option<String>,
    pub name: String,
}

pub fn saved(own: &[Parameter], edit: ParamEdit, units: Units) -> Saved {
    let name = edit.name.trim().to_string();
    let text = edit.expression.trim().to_string();
    let old = edit
        .original
        .as_ref()
        .and_then(|original| own.iter().find(|p| &p.name == original));
    // Setting the value under the old name leaves a `name` created meanwhile alone.
    let set = match old {
        Some(_) if edit.opened == text => None,
        _ => Some(Parameter {
            id: old.map_or_else(Uuid::new_v4, |p| p.id),
            name: edit.original.clone().unwrap_or_else(|| name.clone()),
            expression: Expression::new(text, units),
        }),
    };
    let renamed = edit.original.filter(|o| *o != name);
    Saved { set, renamed, name }
}

/// The value of `parameter` in `scope` as a row shows it, unless the expression is a number in `units`.
#[must_use]
pub fn value_text(parameter: &Parameter, scope: &[Parameter], units: Units) -> Option<String> {
    let expression = &parameter.expression;
    if expression::is_literal(&expression.text) && !expression.is_foreign_in(units) {
        return None;
    }
    let value = expression::parameter_value(&parameter.name, scope);
    Some(match value {
        Ok(value) => format!(
            "= {}",
            value.display(units, |shown, unit| match unit {
                Unit::Count => crate::ui::numbers::format_value(shown),
                _ => crate::ui::numbers::shown_text(units, unit, shown),
            })
        ),
        Err(e) => e.to_string(),
    })
}

/// The line under a value being typed that `note` tells about, in a document in `units`.
#[must_use]
pub fn typed_note(note: &TypedNote, units: Units) -> String {
    let angle = |unit: &str| matches!(unit, "deg" | "rad");
    let kind = |unit| if angle(unit) { "an angle" } else { "a length" };
    match note {
        TypedNote::Stored { text, unit, count } => {
            let stored = format!("Stored as {text}, as older steps take {} here.", kind(unit));
            match count {
                Some(count) => format!("{stored} For a count type {count}."),
                None => stored,
            }
        }
        TypedNote::Converted { text, unit } => {
            format!("Stored as {text}, as older steps read this number in {unit}.")
        }
        TypedNote::ReadAs {
            value,
            units: read_in,
            perhaps,
            instead,
        } => {
            let value = crate::ui::numbers::format_value(*value);
            let sizes: Vec<String> = read_in.iter().map(|s| format!("{value} {s}")).collect();
            let is_angle = read_in.iter().all(|unit| angle(unit));
            let when = if *perhaps {
                format!("As {},", if is_angle { "an angle" } else { "a length" })
            } else {
                "Without a unit".to_owned()
            };
            let note = format!("{when} older steps read this as {}.", sizes.join(" or "));
            let Some(text) = instead else {
                return note;
            };
            let unit = if is_angle {
                units.angle.name()
            } else {
                units.length.name()
            };
            if text.parse::<f64>().is_ok() {
                let unit = if is_angle {
                    units.suffix(Unit::Degree)
                } else {
                    units.suffix(Unit::Millimeter)
                };
                return format!("{note} Type {text} for {value} {unit}.");
            }
            format!("{note} Type {text} for {}.", unit.to_lowercase())
        }
        TypedNote::Size { value, unit } => {
            format!("Older steps read this number in {unit}. Type {value} for this size.")
        }
        TypedNote::PlainOnly => "Some formulas take only a number without a unit here.".into(),
    }
}

pub fn menu_items<M>(name: &str, wrap: fn(ParamMessage) -> M) -> Vec<icara::MenuItem<M>> {
    vec![
        menu_item("Rename", Some(wrap(ParamMessage::Edit(name.to_string())))).shortcut("F2"),
        menu_item(
            "Delete",
            Some(wrap(ParamMessage::AskDelete(name.to_string()))),
        ),
        menu_item(
            "Show uses",
            Some(wrap(ParamMessage::ShowUses(name.to_string()))),
        ),
    ]
}

/// The question before deleting parameter `name`, which `users` use.
pub fn delete_dialog<'a, M: Clone + 'a>(
    name: &str,
    users: &[String],
    wrap: fn(ParamMessage) -> M,
) -> iced::Element<'a, M> {
    let users = match users {
        [] => String::new(),
        [one] => format!(" {one} uses it and keeps its current value."),
        [rest @ .., last] => format!(
            " {} and {last} use it and keep its current value.",
            rest.join(", ")
        ),
    };
    let body = iced::widget::text(format!("Delete parameter \u{201c}{name}\u{201d}?{users}"))
        .size(icara::theme::TEXT_BODY);
    let footer = icara::dialog_footer(
        ("Cancel", Some(wrap(ParamMessage::CancelDelete))),
        ("Delete", Some(wrap(ParamMessage::ConfirmDelete))),
    );
    iced::widget::opaque(
        iced::widget::container(icara::dialog::modal(
            icara::footed_panel("Delete", body, footer)
                .style(icara::theme::panel_style)
                .width(420),
        ))
        .center(iced::Length::Fill),
    )
}

/// The Parameters panel folded to its title row with the number of parameters.
fn folded_panel<'a, M: Clone + 'a>(count: usize, open: M) -> iced::Element<'a, M> {
    icara::folded_panel("Parameters", count, open)
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
}

/// One row of a Parameters panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    /// The expression as the row shows it.
    pub expression: String,
    /// The value beside the expression.
    pub value: Option<String>,
    /// Lines under the row, like the values at the placements of a part edited in place.
    pub notes: Vec<String>,
}

impl Row {
    /// The row of `parameter` in a document whose formulas are `reads`, in its units.
    #[must_use]
    pub fn new(parameter: &Parameter, reads: &ParameterReads) -> Self {
        Self {
            name: parameter.name.clone(),
            expression: shown_expression(reads, parameter),
            value: shown_value(reads, parameter),
            notes: Vec::new(),
        }
    }
}

/// The expression `parameter` shows, with the unit it is read in after a value without one.
#[must_use]
pub fn shown_expression(reads: &ParameterReads, parameter: &Parameter) -> String {
    let text = if expression::is_literal(&parameter.expression.text) {
        reads.with_unit(parameter).expression.text
    } else {
        reads.text(parameter)
    };
    expression::spaced_units(&text)
}

/// The value next to a row, unless the expression is a number in the document's units.
fn shown_value(reads: &ParameterReads, parameter: &Parameter) -> Option<String> {
    let units = reads.units();
    let taken = reads.with_unit(parameter);
    if let Some(suffix) = reads.read_as(parameter) {
        let value = parameter
            .expression
            .evaluate(Unit::Count, reads.scope())
            .ok()?;
        let value = crate::ui::numbers::format_value(value);
        return Some(format!("read as {value} {suffix}"));
    }
    if expression::is_literal(&parameter.expression.text) && !taken.expression.is_foreign_in(units)
    {
        return None;
    }
    if taken == *parameter {
        return value_text(parameter, reads.scope(), units);
    }
    value_in(&taken, reads.scope(), reads.unit(parameter), units).map(|value| format!("= {value}"))
}

/// Rows a Parameters panel shows from outside its own table, read only.
pub struct Outer {
    /// What the rows belong to, like "From Table".
    pub heading: String,
    pub rows: Vec<Row>,
}

/// A Parameters panel: its own editable rows, then the read-only rows of `outer`.
pub struct Panel<'a, M> {
    pub rows: Vec<Row>,
    pub outer: Option<Outer>,
    pub edit: Option<&'a ParamEdit>,
    /// Why `edit` can't be saved, `None` when it can.
    pub error: Option<EditError>,
    /// What becomes of the typed value of `edit`, where that is not what it says.
    pub note: Option<String>,
    pub selected: Option<&'a str>,
    pub wrap: fn(ParamMessage) -> M,
    /// Recognizes the editor's commit among the messages of a tap on another row.
    pub is_commit: fn(&M) -> bool,
    pub on_menu: fn(String, iced::Point) -> M,
    pub toggle: M,
    pub escape: M,
    /// Why the tab only reads, which greys `+ Parameter`.
    pub read_only: Option<&'a workspace::ReadOnly>,
}

impl<'a, M: Clone + 'a> Panel<'a, M> {
    /// The name and value fields of the row being typed, with why it cannot be saved.
    fn editor(&self, edit: &'a ParamEdit) -> iced::Element<'a, M> {
        use icara::theme::{DANGER, DISABLED_INK, TEXT_CAPTION};
        use iced::widget::{column, row, text};

        let wrap = self.wrap;
        let field = |id,
                     (hint, max),
                     value: &'a str,
                     on_input: fn(String) -> ParamMessage,
                     on_enter,
                     portion| {
            let input = icara::inline_text_hint(
                hint,
                max,
                id,
                value,
                move |t| wrap(on_input(t)),
                wrap(on_enter),
            );
            icara::focus::field(
                hint,
                value,
                icara::system_keyboard(
                    icara::select_on_focus(
                        input.width(iced::Length::FillPortion(portion)),
                        None,
                        None,
                        None,
                    ),
                    value,
                ),
            )
        };
        let fields = icara::tab_between(
            row![
                field(
                    NAME_FIELD,
                    ("Name", icara::MAX_NAME),
                    &edit.name,
                    ParamMessage::NameInput,
                    ParamMessage::NameEntered,
                    2
                ),
                field(
                    EXPRESSION_FIELD,
                    ("Value", icara::MAX_INPUT),
                    &edit.expression,
                    ParamMessage::ExpressionInput,
                    ParamMessage::Commit,
                    3
                ),
            ]
            .spacing(4),
            [NAME_FIELD.into(), EXPRESSION_FIELD.into()],
        );
        let error = self
            .error
            .clone()
            .filter(|_| !edit.name.trim().is_empty() || !edit.expression.trim().is_empty())
            .filter(|error| edit.refused || !error.unfinished);
        let color = if error.is_some() {
            DANGER
        } else {
            DISABLED_INK
        };
        let line = error
            .map(|error| error.message)
            .or_else(|| self.note.clone());
        icara::commit_outside(
            column![fields]
                .push(line.map(|line| text(line).size(TEXT_CAPTION).color(color)))
                .spacing(2),
            wrap(ParamMessage::Commit),
            self.escape.clone(),
        )
    }

    /// The name cell, `width` wide, and the expression and value of `row`.
    fn line(row: &Row, width: f32, on_value: Option<M>) -> iced::widget::Row<'a, M> {
        use iced::widget::{container, text};

        let name = &row.name;
        let name_cell = container(icara::ellipsized(
            name.clone(),
            icara::theme::TEXT_ROW,
            width,
        ))
        .width(width);
        let name_cell: iced::Element<'a, M> =
            if icara::text_width(name, icara::theme::TEXT_ROW) > width {
                icara::tooltip(name_cell, name.clone())
            } else {
                name_cell.into()
            };
        let expression = text(row.expression.clone())
            .size(icara::theme::TEXT_ROW)
            .width(iced::Length::Fill);
        let expression: iced::Element<'a, M> = match on_value {
            Some(message) => icara::touch_target(
                icara::tap_area(expression)
                    .on_press(message)
                    .interaction(iced::mouse::Interaction::Text),
            ),
            None => expression.into(),
        };
        iced::widget::row![name_cell, expression]
            .push(
                text(row.value.clone().unwrap_or_default())
                    .size(icara::theme::TEXT_BODY)
                    .color(icara::theme::DISABLED_INK)
                    .wrapping(text::Wrapping::None),
            )
            .spacing(12)
            .align_y(iced::Alignment::Center)
    }

    /// A line under a row, lined up with the expression past the name column `width` wide and
    /// wrapped clear of the scrollbar.
    fn note(note: &str, width: f32) -> iced::Element<'a, M> {
        use iced::widget::{container, text};

        container(
            text(note.to_string())
                .size(icara::theme::TEXT_SMALL)
                .color(icara::theme::DISABLED_INK)
                .width(iced::Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph),
        )
        .width(iced::Length::Fill)
        .padding(iced::Padding {
            left: icara::tree_row::NAME_INSET + width + 12.0,
            right: SCROLLBAR_ROOM,
            bottom: 2.0,
            ..iced::Padding::ZERO
        })
        .into()
    }

    /// The panel in the side column: only its title with `+ Parameter` while it has no row, only
    /// its title row where `look_ups` has it folded, which `open` opens. It folds by itself unless
    /// a parameter is being typed.
    pub fn side(self, look_ups: LookUps, open: M) -> workspace::SidePanel<'a, M> {
        let typing = self.edit.is_some();
        let read = self
            .outer
            .as_ref()
            .is_some_and(|outer| !outer.rows.is_empty());
        if self.rows.is_empty() && !typing && !read {
            let title: iced::Element<'a, M> = icara::title_panel("Parameters", self.add())
                .style(icara::theme::panel_translucent_style)
                .width(iced::Length::Fill)
                .into();
            return title.into();
        }
        let count = self.rows.len();
        let folded = || folded_panel(count, open.clone());
        if look_ups.folded(LookUp::Parameters) {
            return folded().into();
        }
        let is_commit = self.is_commit;
        let refuses = self.error.is_some() && self.edit.is_some_and(|edit| !edit.is_blank());
        let panel = self.view();
        let panel = if typing {
            icara::two_finger_tap::commit_before_tap(panel, is_commit, refuses, None)
        } else {
            icara::two_finger_tap(panel, None)
        };
        workspace::SidePanel {
            panel,
            folded: (look_ups.folds(LookUp::Parameters) && !typing).then(folded),
        }
    }

    /// The action in the panel's title.
    fn add(&self) -> (&'a str, Option<M>, &'a str) {
        (
            "+ Parameter",
            self.read_only
                .is_none()
                .then(|| (self.wrap)(ParamMessage::Add)),
            self.read_only.map_or("", |why| &why.text),
        )
    }

    fn view(self) -> iced::Element<'a, M> {
        use iced::widget::{column, container, text};

        let add = self.add();

        let wrap = self.wrap;
        let on_menu = self.on_menu;
        let name_column = self
            .rows
            .iter()
            .chain(self.outer.iter().flat_map(|outer| &outer.rows))
            .map(|row| icara::text_width(&row.name, icara::theme::TEXT_ROW))
            .fold(0.0, f32::max)
            .min(NAME_COLUMN_MAX);
        let mut rows = column![].spacing(2);
        for row in &self.rows {
            if let Some(edit) = self.edit.filter(|e| e.original.as_ref() == Some(&row.name)) {
                rows = rows.push(self.editor(edit));
                continue;
            }
            let name = row.name.clone();
            let edit = || wrap(ParamMessage::EditValue(name.clone()));
            let line = Self::line(row, name_column, self.read_only.is_none().then(edit));
            rows = rows.push(
                icara::tree_row(
                    icara::RowIcon::Icon(icara::Icon::Parameter),
                    icara::NameCell::Editor(line.into()),
                )
                .selected(self.selected == Some(row.name.as_str()))
                .on_press(wrap(ParamMessage::Select(name.clone())))
                .control(name.clone())
                .on_double_click(wrap(ParamMessage::Edit(name.clone())))
                .on_key({
                    let name = name.clone();
                    move |key| match key.as_ref() {
                        Key::Named(Named::F2) => Some(wrap(ParamMessage::Edit(name.clone()))),
                        Key::Named(Named::Delete | Named::Backspace) => {
                            Some(wrap(ParamMessage::AskDelete(name.clone())))
                        }
                        _ => None,
                    }
                })
                .on_right_press(move |at| on_menu(name.clone(), at)),
            );
            for note in &row.notes {
                rows = rows.push(Self::note(note, name_column));
            }
        }
        if let Some(edit) = self.edit.filter(|e| e.original.is_none()) {
            rows = rows.push(self.editor(edit));
        }
        if let Some(outer) = &self.outer {
            rows = rows.push(
                container(
                    text(outer.heading.clone())
                        .size(icara::theme::TEXT_SMALL)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding([4, 6]),
            );
            for row in &outer.rows {
                rows = rows.push(
                    icara::tree_row(
                        icara::RowIcon::Icon(icara::Icon::Parameter),
                        icara::NameCell::Editor(Self::line(row, name_column, None).into()),
                    )
                    .control(row.name.clone()),
                );
            }
        }
        icara::collapsible_panel(
            "Parameters",
            false,
            self.toggle.clone(),
            Some(add),
            icara::scrollable(container(rows).padding(iced::Padding {
                left: icara::timeline::GUTTER,
                ..iced::Padding::ZERO
            }))
            .width(iced::Length::Fill),
        )
        .style(icara::theme::panel_translucent_style)
        .width(iced::Length::Fill)
        .into()
    }
}
