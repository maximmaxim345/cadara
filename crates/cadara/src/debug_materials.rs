//! Debug driver messages and the dump of the project's material library, which write it without
//! the Material dialog (`docs/debug-driver.md`, Materials).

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
    #[error("The tab shows no body {0}.")]
    NoBody(usize),
}

/// The command after `material:` in the message `name`, `None` for a material's name, which the
/// Material dialog takes.
pub fn library_command(name: &str) -> Option<&str> {
    let command = name.strip_prefix("material:")?;
    let (verb, _) = command.split_once(':')?;
    matches!(verb, "add" | "edit" | "delete" | "assign").then_some(command)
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

    /// Runs `material:add:<x>`, `material:edit:<x>:<field>:<value>`, `material:delete:<x>` or
    /// `material:assign:<n>:<x or none>`.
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
                        materials::plan_delete(view, library, id, cb)?;
                        let cleared = modeling_module::fields::plan_clear_material(view, id, cb);
                        if !cleared.is_empty() {
                            log::error!(
                                "debug material: the delete clears {} parts",
                                cleared.len()
                            );
                        }
                        Ok::<(), MaterialMessageError>(())
                    })
                    .map_err(|e| e.to_string())
                }),
            "assign" => match (rest.split_once(':'), tab_data) {
                (Some((body, material)), Some(part)) => body.parse::<usize>().map_or_else(
                    |_| Err(format!("{body:?} is not a body number")),
                    |body| self.debug_material_assign(&path, library, part, body, material),
                ),
                (None, _) => Err("write material:assign:<body n>:<id, name or none>".into()),
                (_, None) => Err("no tab is shown".into()),
            },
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

    /// The model the tab of `part` shows, as built last.
    fn debug_shown_model(
        &self,
        path: &std::path::Path,
        part: project::DataId,
    ) -> Option<std::sync::Arc<modeling_module::persistent_data::BuiltModel>> {
        let (_, view) = self.project_of(path)?;
        let shown = self.model_cache_of(path)?.shown_ready(view, part)?;
        Some(std::sync::Arc::clone(shown.model()))
    }

    /// Gives the `body`-th body of the tab's Part the material `name` names, copying a built in
    /// one into the library first, or no material for `none`.
    fn debug_material_assign(
        &mut self,
        path: &std::path::Path,
        library: project::DataId,
        part: project::DataId,
        body: usize,
        name: &str,
    ) -> Result<(), String> {
        let material = match name {
            "none" => None,
            name => Some(self.debug_material_resolve(path, library, name)?),
        };
        let model = self
            .debug_shown_model(path, part)
            .ok_or_else(|| "the tab shows no model".to_string())?;
        let id = model
            .bodies
            .get(body)
            .map(|b| b.id.clone())
            .ok_or_else(|| MaterialMessageError::NoBody(body).to_string())?;
        if let Some(material) = material {
            self.edit_project(path, Some(library), |view, cb| {
                materials::plan_use(view, library, material, cb).map(drop)
            })
            .map_err(|e| e.to_string())?;
        }
        self.edit_project(path, Some(part), |view, cb| {
            let data = view
                .open_data_by_id::<modeling_module::ModelingModule>(part)
                .ok_or(MaterialMessageError::NoBody(body))?;
            let stored = data
                .persistent
                .material_entry(&model, &id)
                .map_or_else(|| id.clone(), |(stored, _)| stored.clone());
            data.apply_persistent(
                modeling_module::persistent_data::ModelingTransaction::SetBodyMaterial(
                    modeling_module::persistent_data::SetBodyMaterial {
                        id: stored,
                        material,
                    },
                ),
                cb,
            );
            Ok::<(), MaterialMessageError>(())
        })
        .map_err(|e| e.to_string())
    }

    /// Logs the material of every body of the tab's Part and where it comes from.
    fn debug_dump_body_materials(&self, path: &std::path::Path, part: project::DataId) {
        let Some(((_, view), model)) = self
            .project_of(path)
            .zip(self.debug_shown_model(path, part))
        else {
            return;
        };
        let Some(data) = view.open_data_by_id::<modeling_module::ModelingModule>(part) else {
            return;
        };
        let persistent = data.persistent;
        let project = self.project_of(path).map(|(p, _)| p);
        let library = project.and_then(|p| materials::library(view, materials::library_id(p)));
        let named = |material: Option<uuid::Uuid>| {
            material.map_or_else(
                || "no material".to_string(),
                |id| {
                    library
                        .and_then(|l| l.shown_name(id))
                        .map_or_else(|| format!("missing {id}"), |name| format!("{name:?} {id}"))
                },
            )
        };
        let body_name = |id: &modeling_module::body::BodyId| {
            model.body(id).map_or_else(
                || "a body gone".to_string(),
                |b| {
                    persistent
                        .body_name_in(&model, &b.id)
                        .map_or_else(|| b.default_name(), str::to_string)
                },
            )
        };
        for (n, body) in model.bodies.iter().enumerate() {
            use modeling_module::persistent_data::BodyMaterial;
            let resolved = persistent.body_material(&model, &body.id);
            let how = match &resolved {
                BodyMaterial::Own(Some(_)) => "own".to_string(),
                BodyMaterial::Own(None) => "own none".to_string(),
                BodyMaterial::Inherited { from, .. } => {
                    format!("inherited from {}", body_name(from))
                }
                BodyMaterial::None => "none".to_string(),
            };
            let color = body.file_color.as_ref().map_or_else(String::new, |from| {
                let [r, g, b] = from.color;
                format!(", #{r:02X}{g:02X}{b:02X} from {}", from.file)
            });
            log::error!(
                "debug dump body material: {n} {:?} {} ({how}{color})",
                body_name(&body.id),
                named(resolved.material()),
            );
        }
    }

    /// Logs the material library of the shown project, one line per material in the order added.
    pub(crate) fn debug_dump_materials(&self) {
        let Some((path, _)) = self.material_project() else {
            return;
        };
        let Some((project, view)) = self.project_of(&path) else {
            return;
        };
        if let Some(part) = self.tab().map(|tab| tab.data).filter(|&data| {
            view.open_data_by_id::<modeling_module::ModelingModule>(data)
                .is_some()
        }) {
            self.debug_dump_body_materials(&path, part);
        }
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
