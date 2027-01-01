//! The Material dialog: gives bodies a material and changes the materials of the project
//! (`docs/specs/materials.md` section 1). Nothing is written before Accept.

use crate::design_panel::MenuTarget;
use crate::{Cx, Message, PartWorkspace, ViewCx};
use icara::color_picker::Hsv;
use materials::{
    Choice, DensityUnit, DraftError, InvalidValue, Library, LibraryChange, Look, Material,
    MaterialChange, MaterialDraft, MaterialsModule, Preview, Previewed, Resolved, BUILT_IN,
};
use modeling_module::body::{BodyId, PartId};
use modeling_module::persistent_data::{BodyEntry, BuiltModel, ClearBody, ModelingTransaction};
use modeling_module::topo::name::{SubshapeKind, TopoName};
use modeling_module::ModelingModule;
use modeling_workspace::viewport::scene_nodes::MaterialPreview;
use modeling_workspace::viewport::state::{ModelingViewportState, PickMode};
use project::{Change, ChangeBuilder, DataId, ProjectView};
use std::collections::BTreeSet;
use std::sync::{Arc, Weak};
use uuid::Uuid;
use workspace::Read;
use workspace_kit::analysis::MeasuredPart;
use workspace_kit::history::KEEPS_CHANGES;
use workspace_kit::ui::numbers::format_significant;

/// The scrolled list of materials.
pub const MATERIAL_LIST: &str = "material-list";

/// A field of the material being edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaterialField {
    Name,
    Density,
    Color,
    Metalness,
    Roughness,
}

impl MaterialField {
    pub(crate) const ALL: [Self; 5] = [
        Self::Name,
        Self::Density,
        Self::Color,
        Self::Metalness,
        Self::Roughness,
    ];

    /// How the field shows its value of `material`, densities in `unit`.
    fn text(self, material: &Material, unit: DensityUnit) -> String {
        let look = &material.look;
        match self {
            Self::Name => material.name.clone(),
            Self::Density => material
                .valid_density()
                .map_or_else(String::new, |d| format_significant(d / unit.factor(), 6)),
            Self::Color => materials::srgb_hex(look.clamped().base_color),
            Self::Metalness => format_significant(look.base_metalness, 4),
            Self::Roughness => format_significant(look.specular_roughness, 4),
        }
    }

    /// The change typing `text` makes, or why it is none.
    fn change(self, text: &str, unit: DensityUnit) -> Result<MaterialChange, String> {
        let text = text.trim();
        let number = || text.parse::<f64>().ok().filter(|v| v.is_finite());
        let change = match self {
            Self::Name => Some(MaterialChange::SetName(text.into())),
            Self::Density if text.is_empty() => Some(MaterialChange::SetDensity(None)),
            Self::Density => number().map(|v| MaterialChange::SetDensity(Some(v * unit.factor()))),
            Self::Color => materials::linear_from_srgb_hex(text).map(MaterialChange::SetBaseColor),
            Self::Metalness => number().map(MaterialChange::SetBaseMetalness),
            Self::Roughness => number().map(MaterialChange::SetSpecularRoughness),
        };
        change.ok_or_else(|| self.refusal(unit))
    }

    /// What the field takes, for a text it can not read.
    fn refusal(self, unit: DensityUnit) -> String {
        match self {
            Self::Name => InvalidValue::EmptyName.to_string(),
            Self::Density => format!("Density: Enter a number like {}.", unit.example()),
            Self::Color => "A color is a code like #E6E2D8.".into(),
            Self::Metalness => InvalidValue::Metalness.to_string(),
            Self::Roughness => InvalidValue::Roughness.to_string(),
        }
    }
}

/// The texts of the open fields of one material.
#[derive(Debug, Clone, Default)]
pub struct MaterialFields {
    /// The material the texts are of.
    of: Option<Uuid>,
    texts: [String; MaterialField::ALL.len()],
    errors: [Option<String>; MaterialField::ALL.len()],
    color: Hsv,
}

impl MaterialFields {
    pub(crate) fn text(&self, field: MaterialField) -> &str {
        &self.texts[field as usize]
    }

    pub(crate) fn error(&self, field: MaterialField) -> Option<&str> {
        self.errors[field as usize].as_deref()
    }

    pub(crate) const fn color(&self) -> Hsv {
        self.color
    }

    fn valid(&self) -> bool {
        self.errors.iter().all(Option::is_none)
    }

    fn show(&mut self, field: MaterialField, material: &Material, unit: DensityUnit) {
        self.texts[field as usize] = field.text(material, unit);
        self.errors[field as usize] = None;
        if field == MaterialField::Color {
            let codes = materials::srgb8(material.look.base_color);
            if codes != self.color.rgb8() {
                self.color = Hsv::from_rgb8(codes, self.color);
            }
        }
    }
}

/// The material the bodies of the dialog have as Accept leaves them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Current {
    /// No body is picked, or they have different ones.
    #[default]
    Open,
    NoMaterial,
    Material(Uuid),
}

/// The groups of the list, in their order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Project,
    Printing,
    BuiltIn,
}

impl Group {
    pub(crate) const ALL: [Self; 3] = [Self::Project, Self::Printing, Self::BuiltIn];

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Project => "In this project",
            Self::Printing => "For 3D printing",
            Self::BuiltIn => "Built in",
        }
    }
}

/// A material the list offers.
#[derive(Debug, Clone)]
pub struct Listed {
    pub material: Material,
    /// Its name with what tells it from others of that name.
    pub name: String,
    pub group: Group,
}

impl Listed {
    /// The project does not hold it yet.
    pub(crate) fn built_in(&self) -> bool {
        self.group != Group::Project
    }
}

/// The color picked bodies without a material show, which imported files give them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FromFile {
    /// What the row says: "From gearbox.step".
    pub label: String,
    /// The color of the first body.
    pub color: [u8; 3],
    /// Every body shows that color.
    pub alike: bool,
}

impl FromFile {
    /// `None` when a body shows no color of a file.
    fn of(bodies: &[Arc<Resolved>]) -> Option<Self> {
        let colors = bodies.iter().map(|body| body.file_color.as_ref());
        let colors: Vec<_> = colors.collect::<Option<_>>()?;
        let first = colors.first()?;
        let one_file = colors.iter().all(|c| c.file == first.file);
        Some(Self {
            label: if one_file {
                format!("From {}", first.file)
            } else {
                "From their files".into()
            },
            color: first.color,
            alike: colors.iter().all(|c| c.color == first.color),
        })
    }
}

/// What the dialog last worked out from the project and its changes.
#[derive(Debug, Default)]
struct Shown {
    view: Weak<ProjectView>,
    model: Weak<BuiltModel>,
    draft: Option<MaterialDraft>,
    library: Library,
    /// The materials of the project, then the built in ones it lacks.
    listed: Vec<Listed>,
    /// `None` while Accept would write nothing.
    preview: Option<Preview>,
    current: Current,
    /// The color the picked bodies show without a material.
    from_file: Option<FromFile>,
    /// The bodies of the part that are not picked and the other parts using the current material.
    other_users: Vec<String>,
}

/// The open Material dialog.
#[derive(Debug)]
pub struct MaterialDialog {
    draft: MaterialDraft,
    pub(crate) search: String,
    /// The fields of the current material show.
    editing: bool,
    /// The color picker shows under the Color field.
    pub(crate) picking_color: bool,
    pub(crate) fields: MaterialFields,
    pub(crate) unit: DensityUnit,
    /// The material waiting for the confirmation to delete it.
    confirm_delete: Option<Uuid>,
    /// The list scrolls to the current material next.
    follow: bool,
    shown: Shown,
}

impl MaterialDialog {
    pub(crate) fn bodies(&self) -> &[BodyId] {
        &self.draft.bodies
    }

    pub(crate) const fn current(&self) -> Current {
        self.shown.current
    }

    /// The color the picked bodies show from their files, `None` while they have a material.
    pub(crate) fn shown_file_color(&self) -> Option<&FromFile> {
        self.shown
            .from_file
            .as_ref()
            .filter(|_| self.shown.current == Current::NoMaterial)
    }

    /// The library as Accept leaves it.
    pub(crate) const fn library(&self) -> &Library {
        &self.shown.library
    }

    pub(crate) const fn preview(&self) -> Option<&Preview> {
        self.shown.preview.as_ref()
    }

    /// What an edit of the current material changes besides the picked bodies.
    pub(crate) fn other_users(&self) -> &[String] {
        &self.shown.other_users
    }

    pub(crate) const fn deleting(&self) -> Option<Uuid> {
        self.confirm_delete
    }

    /// The listed materials whose name holds the search text, and those for printing when the name
    /// of their group does.
    pub(crate) fn found(&self) -> impl Iterator<Item = &Listed> {
        let text = self.search.trim().to_lowercase();
        // Two letters at least, so that one letter doesn't bring up the whole group.
        let printing = text.chars().count() != 1
            && format!(" {}", Group::Printing.title().to_lowercase()).contains(&format!(" {text}"));
        self.shown.listed.iter().filter(move |m| {
            (printing && m.group == Group::Printing) || m.name.to_lowercase().contains(&text)
        })
    }

    /// Whether the search asks for a color, which a new material has.
    pub(crate) fn searches_color(&self) -> bool {
        let text = self.search.trim().to_lowercase();
        text.chars().count() >= 3
            && ["color", "colour"]
                .iter()
                .any(|word| word.starts_with(&text))
    }

    /// The material Enter chooses for the search text: of those whose name starts with it the one
    /// with the shortest, else the first found. `None` without a search text.
    pub(crate) fn best(&self) -> Option<&Listed> {
        let text = self.search.trim().to_lowercase();
        if text.is_empty() {
            return None;
        }
        let starts = self
            .found()
            .filter(|m| m.name.to_lowercase().starts_with(&text));
        let shortest = starts.min_by_key(|m| m.name.chars().count());
        shortest.or_else(|| self.found().next())
    }

    /// The material Edit opens: the current one, unless it is deleted.
    pub(crate) fn editable(&self) -> Option<&Material> {
        let Current::Material(id) = self.shown.current else {
            return None;
        };
        self.shown.library.get(id).filter(|m| !m.deleted)
    }

    /// The material whose fields show.
    pub(crate) fn edited(&self) -> Option<&Material> {
        self.editable().filter(|_| self.editing)
    }

    /// Whether Accept or Esc would lose or keep anything.
    pub(crate) fn changed(&self) -> bool {
        self.shown.preview.is_some() || !self.valid()
    }

    fn valid(&self) -> bool {
        self.edited().is_none() || self.fields.valid()
    }

    pub(crate) fn acceptable(&self) -> bool {
        self.valid() && (self.changed() || !self.draft.bodies.is_empty())
    }

    /// Shows the values of the edited material in the fields of another one, and with `moved`,
    /// after the project changed, in every field that holds no refused text.
    fn load_fields(&mut self, moved: bool) {
        let Some(material) = self.edited().cloned() else {
            self.fields.of = None;
            return;
        };
        let other = self.fields.of != Some(material.id);
        self.fields.of = Some(material.id);
        for field in MaterialField::ALL {
            if other || (moved && self.fields.error(field).is_none()) {
                self.fields.show(field, &material, self.unit);
            }
        }
    }

    fn type_into(&mut self, stored: Option<&Library>, field: MaterialField, text: String) {
        let Some(id) = self.edited().map(|m| m.id) else {
            return;
        };
        let unit = self.unit;
        let written = field.change(&text, unit).and_then(|change| {
            if let MaterialChange::SetBaseColor(linear) = change {
                let codes = materials::srgb8(linear);
                if codes != self.fields.color.rgb8() {
                    self.fields.color = Hsv::from_rgb8(codes, self.fields.color);
                }
            }
            self.draft.edit(stored, id, change).map_err(|e| match e {
                InvalidValue::Density => unit.range_error().into(),
                e => e.to_string(),
            })
        });
        self.fields.texts[field as usize] = text;
        self.fields.errors[field as usize] = written.err();
    }
}

#[derive(Debug, Clone)]
pub enum MaterialMessage {
    /// Opens the dialog for a part and those picked with it, or for the selection.
    Open(Option<PartId>),
    ClearBodies,
    Search(String),
    Choose(Choice),
    New,
    /// Adds a material with its color picker open.
    NewColor,
    /// Adds a material in the color the bodies show from their file.
    UseOwn,
    /// Shows the fields of a material, choosing it first.
    Edit(Uuid),
    /// Shows or hides the fields of the current material.
    ToggleFields,
    Duplicate(Uuid),
    Delete(Uuid),
    ConfirmDelete,
    CancelDelete,
    Type(MaterialField, String),
    ToggleColorPicker,
    PickColor(Hsv),
    SetUnit(DensityUnit),
    Accept,
    Cancel,
}

/// The material of each body the view shows, worked out anew when what it reads changed.
#[derive(Debug, Default)]
pub struct BodyMaterials {
    view: Weak<ProjectView>,
    model: Weak<BuiltModel>,
    preview: Option<Preview>,
    bodies: std::collections::HashMap<BodyId, Arc<Resolved>>,
}

fn same<T>(held: &Weak<T>, now: &Arc<T>) -> bool {
    std::ptr::eq(held.as_ptr(), Arc::as_ptr(now)) && held.strong_count() > 0
}

/// The material every picked body has.
fn shared(
    view: &ProjectView,
    data: DataId,
    model: &BuiltModel,
    preview: Option<&Preview>,
    draft: &MaterialDraft,
) -> Current {
    let of = |id: Option<Uuid>| id.map_or(Current::NoMaterial, Current::Material);
    match draft.chosen() {
        Choice::NoMaterial => return Current::NoMaterial,
        Choice::Material(id) => return Current::Material(id),
        Choice::Kept => {}
    }
    let source = Previewed {
        source: view,
        preview,
    };
    let mut held = materials::of_bodies(&source, data, model)
        .into_iter()
        .flatten()
        .filter(|body| draft.bodies.contains(&body.body))
        .map(|body| of(body.material.as_ref().map(|m| m.id)));
    let first = held.next().unwrap_or_default();
    if held.all(|other| other == first) {
        first
    } else {
        Current::Open
    }
}

/// The materials the list offers, `used` holding those of the picked bodies as saved: added ones
/// with the newest first, the rest of the project by name, then the built in ones, those for
/// printing in the order of the spec's table and the others by name.
fn listed(
    draft: &MaterialDraft,
    stored: Option<&Library>,
    library: &Library,
    used: &BTreeSet<Uuid>,
) -> Vec<Listed> {
    let in_project = |id: Uuid| {
        let held = stored.is_some_and(|l| l.get(id).is_some());
        held || draft.edits(id) || draft.added().iter().any(|m| m.id == id)
    };
    let row = |material: &Material, group: Group| Listed {
        material: material.clone(),
        name: if group == Group::Project {
            workspace_kit::materials::material_name(Some(library), material)
        } else {
            material.name.clone()
        },
        group,
    };
    let by_name = |rows: &mut Vec<Listed>| rows.sort_by_key(|m| m.name.to_lowercase());
    let added = draft.added().iter().rev();
    let mut rows: Vec<Listed> = added
        .filter_map(|m| Some(row(library.get(m.id)?, Group::Project)))
        .collect();
    let mut project: Vec<Listed> = library
        .materials()
        .iter()
        .filter(|m| in_project(m.id) && !rows.iter().any(|r| r.material.id == m.id))
        .filter(|m| !m.deleted || (used.contains(&m.id) && !draft.deletes(m.id)))
        .map(|m| row(m, Group::Project))
        .collect();
    by_name(&mut project);
    rows.extend(project);
    let built_in = BUILT_IN
        .iter()
        .filter(|m| {
            library
                .get(m.id)
                .is_none_or(|held| !in_project(held.id) || held.deleted)
        })
        .filter(|m| !rows.iter().any(|r| r.material.id == m.id))
        .map(|m| {
            row(
                &library.get(m.id).cloned().unwrap_or_else(|| m.material()),
                if m.for_printing {
                    Group::Printing
                } else {
                    Group::BuiltIn
                },
            )
        });
    let (printing, mut others): (Vec<_>, Vec<_>) =
        built_in.partition(|m| m.group == Group::Printing);
    by_name(&mut others);
    let built_in: Vec<Listed> = printing.into_iter().chain(others).collect();
    rows.extend(built_in);
    rows
}

fn stored<'v>(cx: &ViewCx<'v>) -> Option<&'v Library> {
    materials::library(cx.view, materials::library_id(cx.project))
}

impl PartWorkspace {
    /// Whether Section or the Material dialog shows where a step's dialog does.
    pub(crate) const fn side_dialog_open(&self) -> bool {
        self.analysis.section_shown() || self.material.is_some()
    }

    pub(crate) fn update_material(&mut self, cx: &mut Cx<'_>, message: MaterialMessage) {
        if let MaterialMessage::Open(part) = message {
            self.open_material(cx, part);
            return;
        }
        let read = cx.read();
        let stored = stored(&read);
        let Some(dialog) = &mut self.material else {
            return;
        };
        self.menu = None;
        match message {
            MaterialMessage::Open(_) => {}
            MaterialMessage::ClearBodies => dialog.draft.bodies.clear(),
            MaterialMessage::Search(text) => dialog.search = text,
            MaterialMessage::Choose(choice) => dialog.draft.choose(choice),
            MaterialMessage::New | MaterialMessage::NewColor => {
                dialog.draft.add_new(stored);
                dialog.editing = true;
                dialog.picking_color |= matches!(message, MaterialMessage::NewColor);
                dialog.search.clear();
                dialog.follow = true;
            }
            MaterialMessage::UseOwn => {
                let Some(from) = dialog.shown_file_color().cloned() else {
                    return;
                };
                let color = Look::of_file(from.color).base_color;
                let id = dialog.draft.add_new(stored);
                let colored = MaterialChange::SetBaseColor(color);
                let taken = dialog.draft.edit(stored, id, colored);
                debug_assert!(taken.is_ok(), "a color of sRGB codes is in range");
                dialog.editing = true;
                dialog.search.clear();
                dialog.follow = true;
            }
            MaterialMessage::Edit(id) => {
                if dialog.shown.current != Current::Material(id) {
                    dialog.draft.choose(Choice::Material(id));
                }
                dialog.editing = true;
                dialog.follow = true;
            }
            MaterialMessage::ToggleFields => {
                dialog.editing = !dialog.editing;
                dialog.follow = true;
            }
            MaterialMessage::Duplicate(id) => {
                dialog.draft.duplicate(stored, id);
                dialog.editing = true;
                dialog.search.clear();
                dialog.follow = true;
            }
            MaterialMessage::Delete(id) => {
                if Self::material_users(cx.view, id).is_empty() {
                    dialog.draft.delete(stored, id);
                } else {
                    dialog.confirm_delete = Some(id);
                }
            }
            MaterialMessage::ConfirmDelete => {
                if let Some(id) = dialog.confirm_delete.take() {
                    dialog.draft.delete(stored, id);
                }
            }
            MaterialMessage::CancelDelete => dialog.confirm_delete = None,
            MaterialMessage::Type(field, text) => dialog.type_into(stored, field, text),
            MaterialMessage::ToggleColorPicker => dialog.picking_color = !dialog.picking_color,
            MaterialMessage::PickColor(color) => {
                let [r, g, b] = color.rgb8();
                dialog.fields.color = color;
                let hex = format!("#{r:02X}{g:02X}{b:02X}");
                dialog.type_into(stored, MaterialField::Color, hex);
            }
            MaterialMessage::SetUnit(unit) => {
                dialog.unit = unit;
                if dialog.fields.error(MaterialField::Density).is_some() {
                    let text = dialog.fields.text(MaterialField::Density).to_string();
                    dialog.type_into(stored, MaterialField::Density, text);
                } else if let Some(material) = dialog.edited().cloned() {
                    dialog.fields.show(MaterialField::Density, &material, unit);
                }
            }
            MaterialMessage::Accept => self.accept_material(cx),
            MaterialMessage::Cancel => self.close_material(&cx.read()),
        }
    }

    fn open_material(&mut self, cx: &mut Cx<'_>, part: Option<PartId>) {
        self.menu = None;
        let read = cx.read();
        if Self::draft(&read).is_some() || Self::shown_model(&read).is_none() {
            return;
        }
        self.commit_rename(cx);
        let read = cx.read();
        let mut picked = Self::picked_bodies(&read);
        picked.extend(self.body_selected.clone());
        let mut bodies: Vec<BodyId> = Vec::new();
        for body in picked {
            if !bodies.contains(&body) {
                bodies.push(body);
            }
        }
        if let Some(PartId::Body(body)) = part {
            if !bodies.contains(&body) {
                bodies = vec![body];
            }
        }
        self.analysis.close_section_menu();
        self.analysis.close_view_menu();
        self.analysis.hide_section_panel(cx.viewport);
        self.analysis.close_measure(cx.viewport);
        self.analysis.close_interference(cx.viewport);
        self.selected_step = None;
        self.export = None;
        self.close_flat_pattern(&read);
        self.blur_tree();
        self.release_fields(&read);
        self.body_selected = None;
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.pick_mode = PickMode::Faces;
            });
        self.material = Some(MaterialDialog {
            draft: MaterialDraft::of(bodies),
            search: String::new(),
            editing: false,
            picking_color: false,
            fields: MaterialFields::default(),
            unit: DensityUnit::for_length(Self::units(&read).length),
            confirm_delete: None,
            follow: true,
            shown: Shown::default(),
        });
        cx.request(workspace::Request::ShowView);
    }

    /// Scrolls the list to the current material after it opened or moved.
    pub(crate) fn follow_material(&mut self) -> iced::Task<Message> {
        let Some(dialog) = self.material.as_mut().filter(|dialog| dialog.follow) else {
            return iced::Task::none();
        };
        dialog.follow = false;
        let Current::Material(id) = dialog.current() else {
            return iced::Task::none();
        };
        let scroll = |scrolled: &'static str, y| {
            let offset = iced::widget::scrollable::AbsoluteOffset { x: 0.0, y };
            iced::widget::operation::scroll_to(scrolled, offset)
        };
        // Only the one of them that shows moves.
        iced::Task::batch([
            scroll(MATERIAL_LIST, crate::material_view::row_top(dialog, id)),
            scroll(
                icara::SHEET_INPUTS,
                crate::material_view::sheet_row_top(dialog, id),
            ),
        ])
    }

    /// Closes the dialog, dropping what it changed, and gives the view back to selecting.
    pub(crate) fn close_material(&mut self, cx: &ViewCx<'_>) {
        if self.drop_material(cx) {
            self.release_fields(cx);
        }
    }

    fn drop_material(&mut self, cx: &ViewCx<'_>) -> bool {
        if self.material.take().is_none() {
            return false;
        }
        if matches!(self.menu, Some((MenuTarget::Material(_), _))) {
            self.menu = None;
        }
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.material_preview = None;
                s.inbox.picked_body_faces.clear();
            });
        true
    }

    pub(crate) fn accept_material(&mut self, cx: &mut Cx<'_>) {
        if self.material.as_ref().is_none_or(|d| !d.acceptable()) {
            return;
        }
        match self.write_material(cx) {
            Ok(true) => self.close_material(&cx.read()),
            Ok(false) => {}
            Err(e) => self.notify(e.to_string()),
        }
    }

    /// Writes what is valid and closes the dialog, as leaving it for another tool or with its tab does.
    pub(crate) fn keep_material(&mut self, cx: &mut Cx<'_>) {
        if let Err(e) = self.write_material(cx) {
            self.notify(e.to_string());
        }
        self.drop_material(&cx.read());
    }

    /// Writes the added and first used materials to the library, then the rest as one change of
    /// the part. False when the project takes no change now, which the shell has said.
    fn write_material(&self, cx: &mut Cx<'_>) -> Result<bool, DraftError> {
        let Some((dialog, model)) = self.material.as_ref().zip(Self::shown_model(&cx.read()))
        else {
            return Ok(true);
        };
        let (draft, id, part) = (&dialog.draft, materials::library_id(cx.project), cx.data);
        let mut cb = ChangeBuilder::from(&**cx.view);
        draft.plan_library(cx.project, cx.view, id, part, &model, &mut cb)?;
        if !cb.is_empty() && !cx.commit_in(cb, id) {
            return Ok(false);
        }
        let mut cb = ChangeBuilder::from(&**cx.view);
        draft.plan_part(cx.view, id, part, &model, &mut cb)?;
        Ok(cb.is_empty() || cx.commit(cb))
    }

    /// The Parts and inline parts naming `material`, as the Delete question lists them.
    pub(crate) fn material_users(view: &ProjectView, material: Uuid) -> Vec<String> {
        Self::parts_naming(view, material)
            .into_iter()
            .map(|part| workspace_kit::documents::source_name(view, part))
            .collect()
    }

    fn parts_naming(view: &ProjectView, material: Uuid) -> Vec<DataId> {
        let mut unused = ChangeBuilder::from(view);
        modeling_module::fields::plan_clear_material(view, material, &mut unused)
    }

    /// The bodies of `model` that are not in `picked` and have the material `current` with the
    /// changes of `preview`, then the other parts naming it.
    fn other_users(
        cx: &ViewCx<'_>,
        model: &BuiltModel,
        preview: Option<&Preview>,
        picked: &[BodyId],
        current: Current,
    ) -> Vec<String> {
        let Current::Material(material) = current else {
            return Vec::new();
        };
        let source = Previewed {
            source: &**cx.view,
            preview,
        };
        let held = materials::of_bodies(&source, cx.data, model);
        let bodies = held
            .iter()
            .flatten()
            .filter(|body| body.material.as_ref().is_some_and(|m| m.id == material))
            .filter(|body| !picked.contains(&body.body))
            .map(|body| Self::part_title(cx, &PartId::Body(body.body.clone())));
        let parts = Self::parts_naming(cx.view, material)
            .into_iter()
            .filter(|part| *part != cx.data)
            .map(|part| workspace_kit::documents::source_name(cx.view, part));
        bodies.chain(parts).collect()
    }

    /// What Undo or Redo of `changes` to materials reads as after its verb.
    pub(crate) fn material_change_name(cx: &ViewCx<'_>, changes: &[Change]) -> Option<String> {
        let edits = || {
            let library = changes
                .iter()
                .filter_map(|c| c.transaction::<MaterialsModule>());
            library.map(|(_, change)| change)
        };
        let name = |id: Uuid| Some(stored(cx)?.get(id)?.name.clone());
        let deleted = edits().find_map(|change| match change {
            LibraryChange::Delete(id) => name(*id),
            _ => None,
        });
        if let Some(name) = deleted {
            return Some(workspace_kit::history::deleting(&name));
        }
        let bodies: Vec<String> = changes
            .iter()
            .filter_map(|c| c.transaction::<ModelingModule>())
            .filter(|(data, _)| *data == cx.data)
            .filter_map(|(_, change)| match change {
                ModelingTransaction::SetBodyMaterial(set) => {
                    Some(Self::part_title(cx, &PartId::Body(set.id.clone())))
                }
                ModelingTransaction::ClearBody(ClearBody {
                    id,
                    entry: BodyEntry::Material,
                }) => Some(Self::part_title(cx, &PartId::Body(id.clone()))),
                _ => None,
            })
            .filter(|name| !name.is_empty())
            .collect();
        match bodies.len() {
            0 => edits().find_map(|change| match change {
                LibraryChange::Edit { id, .. } => Some(format!("editing {}", name(*id)?)),
                _ => None,
            }),
            1..=3 => Some(format!(
                "setting the material of {}",
                workspace_kit::documents::and_list(&bodies)
            )),
            n => Some(format!("setting the material of {n} bodies")),
        }
    }

    /// Esc on the dialog, `false` while it is closed. Only Cancel drops changes.
    pub(crate) fn escape_material(&mut self, cx: &ViewCx<'_>) -> bool {
        let Some(dialog) = &mut self.material else {
            return false;
        };
        if dialog.confirm_delete.take().is_some() {
            return true;
        }
        if dialog.changed() {
            self.notify(KEEPS_CHANGES.into());
        } else {
            self.close_material(cx);
        }
        true
    }

    /// Adds or removes a body of the dialog, as a click on it or its row does.
    pub(crate) fn toggle_material_body(&mut self, body: BodyId) {
        if let Some(dialog) = &mut self.material {
            dialog.draft.toggle_body(body);
        }
    }

    /// Takes the clicks on bodies and previews what the dialog changed, or accepts it when
    /// another tool takes over the view.
    pub(crate) fn sync_material(&mut self, cx: &mut Cx<'_>) {
        if self.material.is_none() {
            return;
        }
        let read = cx.read();
        if Self::draft(&read).is_some() || self.analysis.armed() || self.analysis.interfering() {
            self.keep_material(cx);
            return;
        }
        let Some(model) = Self::shown_model(&read) else {
            return;
        };
        self.take_body_clicks(&read, &model);
        let Some(dialog) = &mut self.material else {
            return;
        };
        let held = std::mem::take(&mut dialog.draft.bodies);
        for body in held.iter().filter_map(|id| model.body(id)) {
            if !dialog.draft.bodies.contains(&body.id) {
                dialog.draft.bodies.push(body.id.clone());
            }
        }
        let shown = &dialog.shown;
        if same(&shown.view, cx.view)
            && same(&shown.model, &model)
            && shown.draft.as_ref() == Some(&dialog.draft)
        {
            dialog.load_fields(false);
            return;
        }
        let stored = stored(&read);
        if dialog.fields.error(MaterialField::Name).is_some() {
            // The name may be free since.
            let text = dialog.fields.text(MaterialField::Name).to_string();
            dialog.type_into(stored, MaterialField::Name, text);
        }
        let shown = &dialog.shown;
        let part = Self::persistent(&read);
        let preview = dialog
            .draft
            .changes(stored, part, &model)
            .then(|| dialog.draft.preview(stored, cx.data, part, &model));
        let current = shared(cx.view, cx.data, &model, preview.as_ref(), &dialog.draft);
        let moved = !same(&shown.view, cx.view);
        let library = dialog.draft.library(stored);
        let source = Previewed {
            source: &**cx.view,
            preview: None,
        };
        let resolved: Vec<_> = materials::of_bodies(&source, cx.data, &model)
            .into_iter()
            .flatten()
            .filter(|body| dialog.draft.bodies.contains(&body.body))
            .collect();
        let used: BTreeSet<Uuid> = resolved
            .iter()
            .filter_map(|body| Some(body.material.as_ref()?.id))
            .collect();
        let listed = listed(&dialog.draft, stored, &library, &used);
        if current == shown.current {
            let row = |rows: &[Listed]| {
                let is_current = |m: &Listed| Current::Material(m.material.id) == current;
                rows.iter().position(is_current)
            };
            dialog.follow |= row(&listed) != row(&shown.listed);
        }
        let picked = &dialog.draft.bodies;
        let other_users = Self::other_users(&read, &model, preview.as_ref(), picked, current);
        dialog.shown = Shown {
            other_users,
            listed,
            view: Arc::downgrade(cx.view),
            model: Arc::downgrade(&model),
            draft: Some(dialog.draft.clone()),
            library,
            preview,
            current,
            from_file: FromFile::of(&resolved),
        };
        dialog.load_fields(moved);
        let faces: BTreeSet<TopoName> = dialog
            .draft
            .bodies
            .iter()
            .flat_map(|id| model.body_faces(id))
            .map(|face| face.name)
            .collect();
        let source = Previewed {
            source: &**cx.view,
            preview: dialog.shown.preview.as_ref(),
        };
        cx.viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                s.inbox.picked_body_faces = faces;
                s.inbox.material_preview = s
                    .view
                    .model
                    .as_ref()
                    .filter(|_| source.preview.is_some())
                    .map(|model| MaterialPreview::of(&source, cx.data, model));
            });
    }

    /// Reads the faces picked since the last call: one click toggles its body, a box adds all.
    fn take_body_clicks(&mut self, cx: &ViewCx<'_>, model: &BuiltModel) {
        let state = cx.viewport.state.plugin_state::<ModelingViewportState>();
        if state.is_none_or(|s| s.view.selected.is_empty()) {
            return;
        }
        let picked: Vec<TopoName> = cx
            .viewport
            .state
            .with_plugin_state_mut(|s: &mut ModelingViewportState| {
                let faces = s.view.selected.iter();
                let faces = faces.filter(|pick| pick.kind == SubshapeKind::Face);
                let names = faces.map(|pick| pick.name.clone()).collect();
                s.view.selected = modeling_workspace::viewport::shared::Shared::default();
                names
            })
            .unwrap_or_default();
        let clicked = picked.len() == 1;
        for name in picked {
            let Some(body) = model.body_of_face(&name).map(|b| b.id.clone()) else {
                continue;
            };
            if clicked
                || self
                    .material
                    .as_ref()
                    .is_some_and(|d| !d.bodies().contains(&body))
            {
                self.toggle_material_body(body);
            }
        }
    }

    /// The material of the body `id` as the view draws it.
    pub(crate) fn body_material(&self, cx: &ViewCx<'_>, id: &BodyId) -> Option<Arc<Resolved>> {
        let model = Self::shown_model(cx)?;
        let preview = self.material.as_ref().and_then(MaterialDialog::preview);
        let mut held = self.body_materials.borrow_mut();
        if !same(&held.view, cx.view)
            || !same(&held.model, &model)
            || held.preview.as_ref() != preview
        {
            let source = Previewed {
                source: &**cx.view,
                preview,
            };
            *held = BodyMaterials {
                view: Arc::downgrade(cx.view),
                model: Arc::downgrade(&model),
                preview: preview.cloned(),
                bodies: materials::of_bodies(&source, cx.data, &model)
                    .into_iter()
                    .flatten()
                    .map(|body| (body.body.clone(), body))
                    .collect(),
            };
        }
        held.bodies.get(id).cloned()
    }

    /// Gives Measure the density of the body it measures.
    pub(crate) fn sync_densities(&mut self, cx: &ViewCx<'_>) {
        if !self.analysis.measuring() {
            return;
        }
        let mut analysis = std::mem::take(&mut self.analysis);
        analysis.sync_densities(|part| {
            let body = match part {
                MeasuredPart::Body(id) => self.body_material(cx, id),
                MeasuredPart::Placed(_) => None,
            };
            workspace_kit::materials::measured_densities(stored(cx), &[body], |_| {
                "Set one with Material and color\u{2026} in the Parts panel.".into()
            })
        });
        self.analysis = analysis;
    }

    /// The library of the project, as the open dialog leaves it.
    pub(crate) fn material_library<'c>(&'c self, cx: &ViewCx<'c>) -> Option<&'c Library> {
        self.material
            .as_ref()
            .map_or_else(|| stored(cx), |dialog| Some(dialog.library()))
    }
}

#[cfg(debug_driver)]
impl PartWorkspace {
    /// The Material dialog's message `head` names, `None` for names it does not take.
    pub(crate) fn debug_material_message(&self, head: &str, arg: &str) -> Option<Message> {
        if head == "material" && arg.is_empty() {
            return Some(Message::Material(MaterialMessage::Open(None)));
        }
        let dialog = self.material.as_ref()?;
        let spaced = arg.replace('_', " ");
        let named = || {
            let listed = dialog.shown.listed.iter();
            let found = listed.clone().find(|m| m.name == spaced);
            found
                .or_else(|| {
                    listed
                        .clone()
                        .find(|m| m.name.eq_ignore_ascii_case(&spaced))
                })
                .map(|m| m.material.id)
        };
        Some(Message::Material(match head {
            "material" if arg == "none" => MaterialMessage::Choose(Choice::NoMaterial),
            "material" => MaterialMessage::Choose(Choice::Material(named()?)),
            "materialsearch" => MaterialMessage::Search(spaced),
            "materialmenu" => {
                let target = MenuTarget::Material(named()?);
                return Some(Message::OpenMenu(target, iced::Point::new(600.0, 300.0)));
            }
            "materialedit" => MaterialMessage::ToggleFields,
            "materialname" => MaterialMessage::Type(MaterialField::Name, spaced),
            "materialcolor" => MaterialMessage::Type(MaterialField::Color, arg.into()),
            "materialpicker" => MaterialMessage::ToggleColorPicker,
            "value" => {
                let (field, text) = arg.split_once('=')?;
                let field = match field {
                    "density" => MaterialField::Density,
                    "metalness" => MaterialField::Metalness,
                    "roughness" => MaterialField::Roughness,
                    _ => return None,
                };
                MaterialMessage::Type(field, text.into())
            }
            "densityunit" => MaterialMessage::SetUnit(match arg {
                "g/cm3" => DensityUnit::GramPerCubicCentimeter,
                "kg/m3" => DensityUnit::KilogramPerCubicMeter,
                "lb/in3" => DensityUnit::PoundPerCubicInch,
                _ => return None,
            }),
            "materialnew" => MaterialMessage::New,
            "materialown" => MaterialMessage::UseOwn,
            "materialduplicate" => MaterialMessage::Duplicate(named()?),
            "materialdelete" => MaterialMessage::Delete(named()?),
            "confirmdelete" if dialog.confirm_delete.is_some() => MaterialMessage::ConfirmDelete,
            _ => return None,
        }))
    }

    /// The open dialog's bodies, choice, list and fields, for `dump`.
    pub(crate) fn material_dump(&self, cx: &ViewCx<'_>) -> Vec<String> {
        let Some(dialog) = &self.material else {
            return Vec::new();
        };
        let bodies: Vec<String> = dialog
            .bodies()
            .iter()
            .map(|id| Self::part_title(cx, &PartId::Body(id.clone())))
            .collect();
        let chosen = match dialog.current() {
            Current::Open => "open".to_string(),
            Current::NoMaterial => "none".to_string(),
            Current::Material(id) => dialog.library().shown_name(id).unwrap_or_default(),
        };
        let mut lines = vec![format!(
            "debug dump material dialog: bodies={bodies:?} chosen={chosen:?} changed={} accept={} deleting={}",
            dialog.changed(),
            dialog.acceptable(),
            dialog.confirm_delete.is_some(),
        )];
        if let Some(from) = dialog.shown_file_color() {
            let [r, g, b] = from.color;
            let color = if from.alike {
                format!("#{r:02X}{g:02X}{b:02X}")
            } else {
                "several".into()
            };
            lines.push(format!(
                "debug dump material color: {:?} {color}",
                from.label
            ));
        }
        lines.extend(dialog.found().map(|m| {
            let density = workspace_kit::materials::density_label(&m.material, dialog.unit);
            let from = if m.built_in() { "built in" } else { "project" };
            format!(
                "debug dump listed material: {:?} {density} ({from})",
                m.name
            )
        }));
        if dialog.edited().is_some() {
            let fields = MaterialField::ALL.map(|field| {
                let error = dialog.fields.error(field);
                let error = error.map_or_else(String::new, |e| format!(" ({e})"));
                format!("{field:?}={:?}{error}", dialog.fields.text(field))
            });
            lines.push(format!("debug dump material fields: {}", fields.join(" ")));
            lines.push(format!(
                "debug dump material also used by: {:?}",
                dialog.other_users()
            ));
        }
        lines
    }
}
