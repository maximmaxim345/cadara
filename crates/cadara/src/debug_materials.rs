//! Debug driver messages and the dump of the project's material library, which has no UI yet
//! (`docs/debug-driver.md`, Materials).

use crate::App;
use materials::{Material, MaterialChange};
use uuid::Uuid;

/// A library write a debug message asked for, refused.
#[derive(thiserror::Error, Debug)]
enum MaterialMessageError {
    #[error(transparent)]
    Use(#[from] materials::UseError),
    #[error(transparent)]
    Add(#[from] materials::AddError),
    #[error(transparent)]
    Edit(#[from] materials::EditError),
    #[error(transparent)]
    Delete(#[from] materials::DeleteError),
}

impl App {
    /// The project the tab on screen shows, else the one the Projects page shows, with the data
    /// of the tab when there is one.
    fn material_project(&self) -> Option<(std::path::PathBuf, Option<project::DataId>)> {
        if let Some(tab) = self.tab() {
            return Some((tab.path.clone(), Some(tab.data)));
        }
        Some((self.home_view.project_path()?.to_path_buf(), None))
    }

    /// Runs `material:add:<x>`, `material:edit:<x>:<field>:<value>` or `material:delete:<x>`.
    pub(crate) fn debug_material(&mut self, command: &str) {
        let Some((path, tab_data)) = self.material_project() else {
            log::error!("debug material: no project is shown");
            return;
        };
        let Some(library) = self
            .project_of(&path)
            .map(|(p, _)| materials::library_id(p))
        else {
            log::error!("debug material: the project is not open");
            return;
        };
        let (verb, rest) = command.split_once(':').unwrap_or((command, ""));
        let edit_scope = tab_data.unwrap_or(library);
        let result = match verb {
            "add" => self.debug_material_add(&path, library, rest),
            "edit" => {
                let mut words = rest.splitn(3, ':');
                match (words.next(), words.next(), words.next()) {
                    (Some(name), Some(field), Some(value)) => match material_change(field, value) {
                        Ok(change) => {
                            self.debug_material_edit(&path, library, edit_scope, name, change)
                        }
                        Err(e) => Err(e),
                    },
                    _ => Err("write material:edit:<id or name>:<field>:<value>".into()),
                }
            }
            "delete" => self
                .debug_material_resolve(&path, library, rest)
                .and_then(|id| {
                    self.edit_project(&path, Some(edit_scope), |view, cb| {
                        materials::plan_delete(view, library, id, cb)
                            .map_err(MaterialMessageError::from)
                    })
                    .map_err(|e| e.to_string())
                }),
            _ => Err(format!("unknown material command {verb:?}")),
        };
        match result {
            Ok(()) => log::error!("debug material: {command} done"),
            Err(e) => log::error!("debug material: {command} refused: {e}"),
        }
    }

    /// The id `name` gives: a UUID, else a material of the library by its name, else a built in
    /// one by its name, `_` typing a space.
    fn debug_material_resolve(
        &self,
        path: &std::path::Path,
        library: project::DataId,
        name: &str,
    ) -> Result<Uuid, String> {
        if let Ok(id) = name.parse::<Uuid>() {
            return Ok(id);
        }
        let name = name.replace('_', " ");
        let held = self.project_of(path).and_then(|(_, view)| {
            let library = materials::library(view, library)?;
            let found = library.listed().find(|m| m.name == name);
            found
                .or_else(|| library.materials().iter().find(|m| m.name == name))
                .map(|m| m.id)
        });
        held.or_else(|| materials::built_in_named(&name).map(|m| m.id))
            .ok_or_else(|| format!("no material is named {name:?}"))
    }

    /// Uses a material of the library or the built in list, or adds a new one named `name`.
    fn debug_material_add(
        &mut self,
        path: &std::path::Path,
        library: project::DataId,
        name: &str,
    ) -> Result<(), String> {
        let used = self.debug_material_resolve(path, library, name).ok();
        let fresh = Material::new(Uuid::new_v4(), name.replace('_', " "));
        self.edit_project(path, Some(library), |view, cb| {
            match used {
                Some(id) => drop(materials::plan_use(view, library, id, cb)?),
                None => materials::plan_add(view, library, fresh, cb)?,
            }
            Ok::<(), MaterialMessageError>(())
        })
        .map_err(|e| e.to_string())
    }

    /// Edits a field of the material `name` names, copying a built in one into the library first.
    fn debug_material_edit(
        &mut self,
        path: &std::path::Path,
        library: project::DataId,
        scope: project::DataId,
        name: &str,
        change: MaterialChange,
    ) -> Result<(), String> {
        let id = self.debug_material_resolve(path, library, name)?;
        if let Some((_, view)) = self.project_of(path) {
            materials::check_edit(view, library, id, &change).map_err(|e| e.to_string())?;
        }
        self.edit_project(path, Some(library), |view, cb| {
            let held = materials::library(view, library).is_some_and(|l| l.get(id).is_some());
            if !held {
                materials::plan_use(view, library, id, cb)?;
            }
            Ok::<(), MaterialMessageError>(())
        })
        .map_err(|e| e.to_string())?;
        self.edit_project(path, Some(scope), |view, cb| {
            materials::plan_edit(view, library, id, change, cb).map_err(MaterialMessageError::from)
        })
        .map_err(|e| e.to_string())
    }

    /// Logs the material library of the shown project, one line per material in the order added.
    pub(crate) fn debug_dump_materials(&self) {
        let Some((path, _)) = self.material_project() else {
            return;
        };
        let Some((project, view)) = self.project_of(&path) else {
            return;
        };
        let id = materials::library_id(project);
        let Some(library) = materials::library(view, id) else {
            log::error!(
                "debug dump materials: none, library {} not created",
                id.uuid()
            );
            return;
        };
        log::error!(
            "debug dump materials: {} in library {}, {} listed",
            library.materials().len(),
            id.uuid(),
            library.listed().count()
        );
        for m in library.materials() {
            let look = m.look;
            let [r, g, b] = look.base_color;
            log::error!(
                "debug dump material: {} name={:?} shown={:?} density={} color=({r}, {g}, {b}) srgb={} metalness={} roughness={} built_in={} deleted={}",
                m.id,
                m.name,
                library.shown_name(m.id).unwrap_or_default(),
                m.density.map_or_else(|| "none".into(), |d| d.to_string()),
                materials::srgb_hex(look.base_color),
                look.base_metalness,
                look.specular_roughness,
                materials::built_in(m.id).is_some(),
                m.deleted,
            );
        }
    }
}

/// The change `material:edit` asks for: `name`, `density` in kg/m³ or `none`, `color` as
/// `#RRGGBB` in sRGB or `r,g,b` linear, `metalness` and `roughness`.
fn material_change(field: &str, value: &str) -> Result<MaterialChange, String> {
    let number = |word: &str| {
        word.parse::<f64>()
            .map_err(|_| format!("{word:?} is not a number"))
    };
    Ok(match field {
        "name" => MaterialChange::SetName(value.replace('_', " ")),
        "density" if value == "none" => MaterialChange::SetDensity(None),
        "density" => MaterialChange::SetDensity(Some(number(value)?)),
        "color" => {
            let linear = materials::linear_from_srgb_hex(value).map_or_else(
                || {
                    let parts: Vec<f64> = value.split(',').map(number).collect::<Result<_, _>>()?;
                    <[f64; 3]>::try_from(parts)
                        .map_err(|_| format!("{value:?} is neither #RRGGBB nor r,g,b"))
                },
                Ok,
            )?;
            MaterialChange::SetBaseColor(linear)
        }
        "metalness" => MaterialChange::SetBaseMetalness(number(value)?),
        "roughness" => MaterialChange::SetSpecularRoughness(number(value)?),
        _ => return Err(format!("unknown material field {field:?}")),
    })
}
