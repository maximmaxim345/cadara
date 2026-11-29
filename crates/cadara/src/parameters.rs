//! The Parameters panel and parameter completions of number fields, shared by both workspaces.

use icara::menu_item;
use modeling_module::expression::{self, Expression, Parameter, Units};
use modeling_module::number::Unit;

pub const NAME_FIELD: &str = "parameter-name";
pub const EXPRESSION_FIELD: &str = "parameter-expression";

/// A parameter row being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamEdit {
    /// The parameter's name before the edit, `None` for a new row.
    pub original: Option<String>,
    pub name: String,
    pub expression: String,
}

#[derive(Debug, Clone)]
pub enum ParamMessage {
    Add,
    Edit(String),
    Select(String),
    NameInput(String),
    ExpressionInput(String),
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

/// Completions of `scope` for the name typed at the end of `text`, with Create when `create` allows it.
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
    if create && expression::valid_name(word) && !scope.iter().any(|p| p.name == word) {
        out.push(Suggestion::Create(word.to_string()));
    }
    out
}

/// The list of `suggestions` under a number field, `None` when there are none.
pub fn suggestion_list<'a, M: Clone + 'a>(
    suggestions: Vec<Suggestion>,
    on: impl Fn(Suggestion) -> M,
) -> Option<iced::Element<'a, M>> {
    if suggestions.is_empty() {
        return None;
    }
    let mut list = iced::widget::column![];
    for (i, suggestion) in suggestions.into_iter().enumerate() {
        let label = match &suggestion {
            Suggestion::Use(name) if i == 0 => format!("{name}   Tab"),
            Suggestion::Use(name) => name.clone(),
            Suggestion::Create(name) => format!("Create parameter \u{201c}{name}\u{201d}"),
        };
        list = list.push(icara::link_button(label, Some(on(suggestion))).width(iced::Length::Fill));
    }
    Some(
        iced::widget::container(list)
            .style(icara::theme::panel_style)
            .padding(2)
            .into(),
    )
}

/// The text of a parameter holding `value` of `unit` as a field shows it in `units`.
pub fn value_parameter_text(units: Units, unit: Unit, value: f64) -> String {
    use modeling_module::expression::AngleUnit;
    let (suffix, stored) = match (unit, units.angle) {
        (Unit::Millimeter, _) => (units.length.suffix(), "mm"),
        (Unit::Degree, AngleUnit::Degree) => ("deg", "deg"),
        (Unit::Degree, AngleUnit::Radian) => ("rad", "deg"),
        (Unit::Count | Unit::Percent, _) => ("", ""),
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
        name: name.to_string(),
        expression: Expression::new(edit.expression.trim(), units),
    });
    parameters
}

/// Why `edit` can't be saved into `own`, which also reads `outer`, `None` when it can.
pub fn edit_error(
    own: &[Parameter],
    outer: &[Parameter],
    edit: &ParamEdit,
    units: Units,
) -> Option<String> {
    let name = edit.name.trim();
    if name.is_empty() {
        return Some("Enter a name.".into());
    }
    if expression::is_unit(name) {
        return Some(format!("\u{201c}{name}\u{201d} is a unit."));
    }
    if !expression::valid_name(name) {
        return Some("Use letters, digits and _, not starting with a digit.".into());
    }
    if edit.original.as_deref() != Some(name) && own.iter().any(|p| p.name == name) {
        return Some(format!(
            "There already is a parameter \u{201c}{name}\u{201d}."
        ));
    }
    if edit.expression.trim().is_empty() {
        return Some("Enter a value, like 10 mm.".into());
    }
    let mut candidate = edited(own, edit, units);
    let hidden = |p: &&Parameter| candidate.iter().any(|c| c.name == p.name);
    let shown: Vec<Parameter> = outer.iter().filter(|p| !hidden(p)).cloned().collect();
    candidate.extend(shown);
    expression::parameter_value(name, &candidate)
        .err()
        .map(|e| e.to_string())
}

/// What saving a valid edit of a row of `own` changes.
pub struct Saved {
    /// The expression to set under the row's old name, `None` when it is unchanged.
    pub set: Option<Parameter>,
    /// The old and new name when the row was renamed.
    pub renamed: Option<(String, String)>,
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
        Some(old) if old.expression.text == text => None,
        _ => Some(Parameter {
            name: edit.original.clone().unwrap_or_else(|| name.clone()),
            expression: Expression::new(text, units),
        }),
    };
    let renamed = edit
        .original
        .filter(|o| *o != name)
        .map(|o| (o, name.clone()));
    Saved { set, renamed, name }
}

/// The value next to a row, reading `scope`, unless the expression is a plain number.
pub fn value_text(parameter: &Parameter, scope: &[Parameter], units: Units) -> Option<String> {
    if expression::is_literal(&parameter.expression.text) {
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
    let body = iced::widget::column![
        iced::widget::text(format!("Delete parameter \u{201c}{name}\u{201d}?{users}"))
            .size(icara::theme::TEXT_BODY),
        icara::dialog_footer(
            ("Cancel", Some(wrap(ParamMessage::CancelDelete))),
            ("Delete", Some(wrap(ParamMessage::ConfirmDelete))),
        ),
    ]
    .spacing(12);
    iced::widget::opaque(
        iced::widget::container(
            icara::panel("Delete", body)
                .style(icara::theme::panel_translucent_style)
                .width(420),
        )
        .center(iced::Length::Fill),
    )
}

/// Rows a Parameters panel shows from outside its own table, read only.
pub struct Outer<'d> {
    /// What the rows belong to, like "From Table".
    pub heading: String,
    pub parameters: &'d [Parameter],
    /// `parameters` as the own rows read them.
    pub values: &'d [Parameter],
}

/// A Parameters panel: its own editable rows, then the read-only rows of `outer`.
pub struct Panel<'a, 'd, M> {
    pub own: &'d [Parameter],
    pub outer: Option<Outer<'d>>,
    /// What row values read: the own rows, then the outer ones they leave visible.
    pub scope: &'d [Parameter],
    pub units: Units,
    pub edit: Option<&'a ParamEdit>,
    /// Why the workspace refuses `edit` where the table alone would take it.
    pub refusal: Option<String>,
    pub selected: Option<&'a str>,
    pub collapsed: bool,
    pub wrap: fn(ParamMessage) -> M,
    pub on_menu: fn(String, iced::Point) -> M,
    pub toggle: M,
    pub escape: M,
}

impl<'a, M: Clone + 'a> Panel<'a, '_, M> {
    fn editor(&self, edit: &'a ParamEdit) -> iced::Element<'a, M> {
        use icara::theme::{DANGER, TEXT_CAPTION};
        use iced::widget::{column, row, text};
        let wrap = self.wrap;
        let field = |id, value: &'a str, on_input: fn(String) -> ParamMessage, portion| {
            let input = icara::inline_text(
                id,
                value,
                move |t| wrap(on_input(t)),
                wrap(ParamMessage::Commit),
            );
            icara::system_keyboard(input.width(iced::Length::FillPortion(portion)), value)
        };
        let fields = row![
            field(NAME_FIELD, &edit.name, ParamMessage::NameInput, 2),
            field(
                EXPRESSION_FIELD,
                &edit.expression,
                ParamMessage::ExpressionInput,
                3
            ),
        ]
        .spacing(4);
        let error = (!edit.name.trim().is_empty() || !edit.expression.trim().is_empty())
            .then(|| {
                let outer = self.outer.as_ref().map_or(&[][..], |o| o.values);
                edit_error(self.own, outer, edit, self.units).or_else(|| self.refusal.clone())
            })
            .flatten();
        icara::commit_outside(
            column![fields]
                .push(error.map(|e| text(e).size(TEXT_CAPTION).color(DANGER)))
                .spacing(2),
            wrap(ParamMessage::Commit),
            self.escape.clone(),
        )
    }

    fn line(parameter: &Parameter, value: Option<String>) -> iced::widget::Row<'a, M> {
        use iced::widget::{row, text};
        row![
            text(parameter.name.clone())
                .size(icara::theme::TEXT_ROW)
                .width(iced::Length::FillPortion(2)),
            text(parameter.expression.text.clone())
                .size(icara::theme::TEXT_ROW)
                .width(iced::Length::FillPortion(3)),
            text(value.unwrap_or_default())
                .size(icara::theme::TEXT_BODY)
                .color(icara::theme::DISABLED_INK)
                .width(iced::Length::FillPortion(2)),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center)
    }

    pub fn view(self) -> iced::Element<'a, M> {
        use iced::widget::{column, container, scrollable, text};
        let wrap = self.wrap;
        let on_menu = self.on_menu;
        let mut rows = column![].spacing(2);
        for parameter in self.own {
            if let Some(edit) = self
                .edit
                .filter(|e| e.original.as_ref() == Some(&parameter.name))
            {
                rows = rows.push(self.editor(edit));
                continue;
            }
            let name = parameter.name.clone();
            let line = Self::line(parameter, value_text(parameter, self.scope, self.units));
            rows = rows.push(
                icara::tree_row(
                    icara::RowIcon::Icon(icara::Icon::Parameter),
                    icara::NameCell::Editor(line.into()),
                )
                .selected(self.selected == Some(parameter.name.as_str()))
                .on_press(wrap(ParamMessage::Select(name.clone())))
                .on_double_click(wrap(ParamMessage::Edit(name.clone())))
                .on_right_press(move |at| on_menu(name.clone(), at)),
            );
        }
        if let Some(edit) = self.edit.filter(|e| e.original.is_none()) {
            rows = rows.push(self.editor(edit));
        }
        if self.own.is_empty() && self.edit.is_none() {
            rows = rows.push(
                container(
                    text("No parameters yet")
                        .size(icara::theme::TEXT_ROW)
                        .color(icara::theme::DISABLED_INK),
                )
                .padding([6, 6]),
            );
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
            for parameter in outer.parameters {
                let hidden = self.own.iter().any(|p| p.name == parameter.name);
                let value = if hidden {
                    Some("hidden by own".to_string())
                } else {
                    value_text(parameter, outer.parameters, self.units)
                };
                rows = rows.push(icara::tree_row(
                    icara::RowIcon::Icon(icara::Icon::Parameter),
                    icara::NameCell::Editor(Self::line(parameter, value).into()),
                ));
            }
        }
        icara::collapsible_panel(
            "Parameters",
            self.collapsed,
            self.toggle.clone(),
            Some(("+ Parameter", wrap(ParamMessage::Add))),
            scrollable(container(rows).padding(iced::Padding {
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
