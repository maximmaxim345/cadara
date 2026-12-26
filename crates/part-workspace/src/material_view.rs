//! How the Material dialog, its row menu and its Delete question look.

use crate::design_panel::MenuTarget;
use crate::material_dialog::{
    Current, Group, Listed, MaterialDialog, MaterialField, MaterialMessage, MATERIAL_LIST,
};
use crate::{Message, PartWorkspace, ViewCx};
use iced::widget::{button, column, container, row, text};
use iced::{Element, Length};
use materials::{Choice, DensityUnit};
use modeling_module::body::PartId;
use uuid::Uuid;
use workspace_kit::materials::{density_label, swatch};

/// Rows the list shows, the half one telling that it scrolls.
const ROWS: f32 = 5.5;
/// Rows the list shows above open fields.
const ROWS_OVER_FIELDS: f32 = 2.5;
/// Height of the line naming a part of the list.
const HEADING: f32 = 24.0;
/// Widest names of bodies the Bodies field shows before it counts them.
const NAMES_WIDTH: f32 = 140.0;
/// Characters of a material's name its Edit button shows.
const BUTTON_NAME: usize = 18;

const fn send(message: MaterialMessage) -> Message {
    Message::Material(message)
}

/// How far a sheet scrolls to show the row of `material` in the list under one row of what is
/// above it.
#[must_use]
pub fn sheet_row_top(dialog: &MaterialDialog, material: Uuid) -> f32 {
    if fields_alone(dialog) {
        return 0.0;
    }
    let row = icara::density::height(icara::tree_row::ROW_HEIGHT);
    match row_top(dialog, material) {
        0.0 => 0.0,
        top => top + row,
    }
}

/// How far the list scrolls to show the row of `material` under one row of what is above it.
#[must_use]
pub fn row_top(dialog: &MaterialDialog, material: Uuid) -> f32 {
    let above: Vec<&Listed> = dialog
        .found()
        .take_while(|m| m.material.id != material)
        .collect();
    let group = (dialog.found())
        .find(|m| m.material.id == material)
        .map(|m| m.group);
    let headings = Group::ALL
        .into_iter()
        .filter(|of| group == Some(*of) || above.iter().any(|m| m.group == *of))
        .count();
    #[allow(clippy::cast_precision_loss, reason = "a list of materials is short")]
    let (rows, headings) = (above.len() as f32, headings as f32);
    let row = icara::density::height(icara::tree_row::ROW_HEIGHT);
    let top = rows.mul_add(row, headings * HEADING);
    if top + row <= shown_rows(dialog) * row {
        0.0
    } else {
        top - row
    }
}

fn heading(label: &str) -> Element<'_, Message> {
    container(
        text(label)
            .size(icara::theme::TEXT_SMALL)
            .color(icara::theme::DIMMED_INK),
    )
    .height(HEADING)
    .align_y(iced::Alignment::End)
    .padding([4, 6])
    .into()
}

fn note(content: &str) -> text::Text<'_> {
    text(content)
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DISABLED_INK)
}

fn material_row<'a>(dialog: &MaterialDialog, listed: &'a Listed) -> Element<'a, Message> {
    let material = &listed.material;
    let id = material.id;
    let density = note_text(density_label(material, dialog.unit));
    let row = icara::tree_row(
        icara::RowIcon::Swatch(Some(swatch(&material.look))),
        icara::NameCell::Noted(listed.name.clone(), String::new()),
    )
    .trailing(Element::from(density))
    .selected(dialog.current() == Current::Material(id))
    .on_press(send(MaterialMessage::Choose(Choice::Material(id))))
    .on_right_press(move |at| Message::OpenMenu(MenuTarget::Material(id), at));
    if materials::built_in(id).is_some_and(|m| m.draws_opaque_for_now) {
        icara::tooltip(row, "Transparent in reality, draws opaque for now")
    } else {
        row.into()
    }
}

/// The color the picked bodies show from their file, with the way to one the user sets.
fn file_color_row(dialog: &MaterialDialog) -> Option<Element<'_, Message>> {
    let from = dialog.shown_file_color()?;
    let glyph = if from.alike {
        let look = materials::Look::of_file(from.color);
        icara::RowIcon::Swatch(Some(swatch(&look)))
    } else {
        icara::RowIcon::Icon(icara::Icon::Part)
    };
    let own = icara::pill_button("Use my own", Some(send(MaterialMessage::UseOwn)));
    let own = icara::tooltip(own, "Add a material in this color and edit it");
    let name = icara::NameCell::Noted(from.label.clone(), String::new());
    Some(icara::tree_row(glyph, name).trailing(own).into())
}

fn note_text<'a>(content: String) -> text::Text<'a> {
    text(content)
        .size(icara::theme::TEXT_SMALL)
        .color(icara::theme::DIMMED_INK)
}

impl PartWorkspace {
    fn bodies_summary(cx: &ViewCx<'_>, dialog: &MaterialDialog) -> Option<String> {
        let bodies = dialog.bodies();
        if bodies.is_empty() {
            return None;
        }
        let names: Vec<String> = bodies
            .iter()
            .take(3)
            .map(|body| Self::part_title(cx, &PartId::Body(body.clone())))
            .collect();
        let names = names.join(", ");
        let fits = icara::text_width(&names, icara::theme::TEXT_BODY) <= NAMES_WIDTH;
        Some(if bodies.len() == 1 || (bodies.len() <= 3 && fits) {
            names
        } else {
            format!("{} bodies", bodies.len())
        })
    }

    pub(crate) fn material_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<icara::Dialog<'a, Message>> {
        let dialog = self.material.as_ref()?;
        let bodies =
            icara::selection_field("Bodies", Self::bodies_summary(cx, dialog), "Pick bodies")
                .active(true)
                .on_clear(send(MaterialMessage::ClearBodies));
        let search = icara::search_field("Search materials\u{2026}", &dialog.search)
            .on_input(|text| send(MaterialMessage::Search(text)));
        let search = match dialog.best() {
            Some(best) => search.on_submit(send(MaterialMessage::Choose(Choice::Material(
                best.material.id,
            )))),
            None if dialog.searches_color() => search.on_submit(send(MaterialMessage::NewColor)),
            None => search,
        };
        let no_material = icara::tree_row(icara::RowIcon::Swatch(None), "No material".to_string())
            .selected(dialog.current() == Current::NoMaterial)
            .on_press(send(MaterialMessage::Choose(Choice::NoMaterial)));
        let no_material = column![no_material].push(file_color_row(dialog));
        // A sheet scrolls, so its list doesn't, and what the list would push away stays pinned.
        let sheet = cx.layout.dialog.is_sheet();
        let (pinned, body) = if sheet {
            let list = (!fields_alone(dialog)).then(|| sheet_list(dialog, no_material.into()));
            (
                column![bodies, search, actions(dialog)],
                column![].push(list).push(fields(dialog)),
            )
        } else {
            let list = material_list(dialog);
            (
                column![bodies, search],
                column![list, no_material, actions(dialog)].push(fields(dialog)),
            )
        };
        let refused: Vec<_> = MaterialField::ALL
            .into_iter()
            .filter(|_| dialog.edited().is_some())
            .filter_map(|field| dialog.fields.error(field))
            .map(icara::StatusLine::error)
            .collect();
        let hint: Element<'a, Message> = if refused.is_empty() {
            let prompt = match dialog.current() {
                _ if dialog.bodies().is_empty() => "Pick bodies in the view or the Parts panel.",
                Current::Open => "These bodies have different materials.",
                _ => " ",
            };
            icara::prompt_line(prompt, false).into()
        } else {
            icara::status_block(refused)
        };
        Some(
            icara::Dialog::new("Material and color", body.spacing(8))
                .pinned(pinned.spacing(8))
                .hint(Some(hint))
                .actions(
                    ("Cancel", Some(send(MaterialMessage::Cancel))),
                    (
                        "Accept",
                        dialog.acceptable().then(|| send(MaterialMessage::Accept)),
                    ),
                ),
        )
    }

    /// Entries of the row menu of `material`.
    pub(crate) fn material_menu_items(&self, material: Uuid) -> Vec<icara::MenuItem<Message>> {
        let listed = self
            .material
            .iter()
            .flat_map(MaterialDialog::found)
            .find(|m| m.material.id == material);
        let Some(listed) = listed else {
            return Vec::new();
        };
        let item = |label, message| icara::menu_item(label, Some(send(message)));
        let mut items = Vec::new();
        if !listed.material.deleted {
            items.push(item("Edit", MaterialMessage::Edit(material)));
        }
        items.push(item("Duplicate", MaterialMessage::Duplicate(material)));
        if !listed.built_in() && !listed.material.deleted {
            items.push(icara::menu_separator());
            items.push(item("Delete", MaterialMessage::Delete(material)));
        }
        items
    }

    /// Asks before a Delete that takes the material from bodies.
    pub(crate) fn delete_material_dialog<'a>(
        &'a self,
        cx: &ViewCx<'a>,
    ) -> Option<Element<'a, Message>> {
        let dialog = self.material.as_ref()?;
        let id = dialog.deleting()?;
        let name = dialog.library().shown_name(id)?;
        let users = Self::material_users(cx.view, id);
        let users = workspace_kit::documents::and_list(&users);
        let question =
            format!("Delete {name}? Bodies in {users} use it and will have no material.");
        let footer = icara::dialog_footer(
            ("Cancel", Some(send(MaterialMessage::CancelDelete))),
            ("Delete", Some(send(MaterialMessage::ConfirmDelete))),
        );
        let body = text(question).size(icara::theme::TEXT_BODY);
        Some(iced::widget::opaque(
            container(
                icara::footed_panel("Delete", body, footer)
                    .style(icara::theme::panel_style)
                    .width(420),
            )
            .center(Length::Fill),
        ))
    }
}

/// Rows the list has room for.
fn shown_rows(dialog: &MaterialDialog) -> f32 {
    if dialog.edited().is_some() {
        ROWS_OVER_FIELDS
    } else {
        ROWS
    }
}

/// A sheet shows the fields in place of the list until a search asks for other materials.
fn fields_alone(dialog: &MaterialDialog) -> bool {
    dialog.edited().is_some() && dialog.search.trim().is_empty()
}

/// The whole list of a sheet, which keeps its height while a search leaves few rows.
fn sheet_list<'a>(
    dialog: &'a MaterialDialog,
    no_material: Element<'a, Message>,
) -> Element<'a, Message> {
    let height = shown_rows(dialog) * icara::density::height(icara::tree_row::ROW_HEIGHT);
    row![
        column![no_material, material_rows(dialog)],
        iced::widget::space().height(height),
    ]
    .into()
}

fn material_list(dialog: &MaterialDialog) -> Element<'_, Message> {
    let height = shown_rows(dialog) * icara::density::height(icara::tree_row::ROW_HEIGHT);
    icara::scrollable(container(material_rows(dialog)).padding(iced::Padding::ZERO.right(10)))
        .id(MATERIAL_LIST)
        .width(Length::Fill)
        .height(height)
        .into()
}

fn material_rows(dialog: &MaterialDialog) -> iced::widget::Column<'_, Message> {
    let mut rows = column![];
    if dialog.searches_color() {
        let new = icara::tree_row(
            icara::RowIcon::Icon(icara::Icon::Material),
            "New material in a color of your own".to_string(),
        )
        .on_press(send(MaterialMessage::NewColor));
        rows = rows.push(new);
    } else if dialog.found().next().is_none() {
        let none = "No material has this name. For a color of your own, press New material.";
        rows = rows.push(container(note(none)).padding([8, 6]));
    }
    let mut group = None;
    for listed in dialog.found() {
        if group.replace(listed.group) != Some(listed.group) {
            rows = rows.push(heading(listed.group.title()));
        }
        rows = rows.push(material_row(dialog, listed));
    }
    rows
}

fn actions(dialog: &MaterialDialog) -> Element<'_, Message> {
    let new = icara::pill_button("New material", Some(send(MaterialMessage::New)));
    let edit = match dialog.editable() {
        Some(_) if dialog.edited().is_some() => {
            icara::pill_button("Hide fields", Some(send(MaterialMessage::ToggleFields)))
        }
        Some(material) => {
            let mut name: String = material.name.chars().take(BUTTON_NAME).collect();
            if name.len() < material.name.len() {
                name.push('\u{2026}');
            }
            icara::pill_button(
                format!("Edit {name}"),
                Some(send(MaterialMessage::ToggleFields)),
            )
        }
        None => icara::pill_button("Edit", None),
    };
    icara::option_help(row![new, edit].spacing(8), &[])
        .greyed("Edit", "Pick a material first")
        .into()
}

/// Says what else an edit of `material` changes, with a way out for the picked bodies.
fn shared_note(dialog: &MaterialDialog, material: Uuid) -> Option<Element<'_, Message>> {
    let users = workspace_kit::documents::few_list(dialog.other_users());
    if users.is_empty() {
        return None;
    }
    let mut content = format!("Also used by {users}.");
    let picked = !dialog.bodies().is_empty();
    if picked {
        content.push_str(" Duplicate it to change only the picked bodies.");
    }
    let duplicate = picked.then(|| {
        let message = MaterialMessage::Duplicate(material);
        icara::pill_button("Duplicate", Some(send(message)))
    });
    let content = text(content).size(icara::theme::TEXT_SMALL);
    Some(column![content].push(duplicate).spacing(6).into())
}

/// The fields of the material being edited.
fn fields(dialog: &MaterialDialog) -> Option<Element<'_, Message>> {
    let material = dialog.edited()?;
    let field = |label, field: MaterialField, unit| {
        icara::value_field(label, dialog.fields.text(field), unit)
            .on_input(move |text| send(MaterialMessage::Type(field, text)))
            .on_submit(Message::Confirm)
            .invalid(dialog.fields.error(field).is_some())
    };
    let units = DensityUnit::ALL.into_iter().map(|unit| {
        icara::segment_button(
            unit.suffix(),
            unit == dialog.unit,
            Some(send(MaterialMessage::SetUnit(unit))),
        )
        .into()
    });
    let color = swatch(&material.look);
    let side = icara::density::height(24.0);
    let pick = button(iced::widget::space())
        .width(side)
        .height(side)
        .style(move |_theme, _status| button::Style {
            background: Some(color.into()),
            border: iced::Border {
                color: icara::theme::OUTLINE,
                width: 1.2,
                radius: icara::theme::RADIUS_SM.into(),
            },
            ..button::Style::default()
        })
        .on_press(send(MaterialMessage::ToggleColorPicker));
    let picker = dialog.picking_color.then(|| {
        icara::color_picker(dialog.fields.color(), |color| {
            send(MaterialMessage::PickColor(color))
        })
    });
    let fields = column![icara::panel::hairline(icara::theme::SEPARATOR)]
        .push(shared_note(dialog, material.id))
        .push(field("Name", MaterialField::Name, "").wide())
        .push(
            row![
                Element::from(field("Color", MaterialField::Color, "")),
                icara::tooltip(pick, "Pick a color"),
            ]
            .spacing(6),
        )
        .push(picker)
        .push(field(
            "Density",
            MaterialField::Density,
            dialog.unit.suffix(),
        ))
        .push(container(iced::widget::Row::with_children(units)).align_right(Length::Fill))
        .push(note(
            "For a solid part. Printed parts with infill weigh less.",
        ))
        .push(field("Metalness", MaterialField::Metalness, "0 to 1"))
        .push(field("Roughness", MaterialField::Roughness, "0 to 1"))
        .spacing(8);
    Some(icara::option_help(fields, crate::option_help::MATERIAL).into())
}
