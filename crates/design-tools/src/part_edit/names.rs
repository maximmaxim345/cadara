//! The texts of the project that a message of the model can repeat.
use super::{ModelingOperation, PersistentData};
use assembly_module::AssemblyModule;
use design_commands::{quoted, sentence, text};
use modeling_module::{expression::Parameter, operation::sketch::SketchEntity, ModelingModule};
use project::{DataId, ProjectView};
use serde_json::Value;
use uuid::Uuid;

/// Every text of one Part or Assembly that a message of its model can repeat.
///
/// The model writes them into its messages as they are. [`Self::says`] quotes them, so none reads
/// as if the app said it.
pub struct Names(Vec<String>);

impl Names {
    /// Those of `data`: the names it lists, every other text it saves that is no plain word, what
    /// the files it imports name and what the parameters around a part modeled in an assembly say.
    ///
    /// A text saved in `data` is here without being listed. One that comes from anywhere else and
    /// that a message of the model repeats has to be added here.
    #[must_use]
    pub fn of(view: &ProjectView, data: DataId) -> Self {
        if let Some(part) = view.open_data_by_id::<ModelingModule>(data) {
            let outer = model_cache::outer_parameters(view, data);
            let mut names = Self::of_part(part.persistent, &outer);
            names.add_files(view, part.persistent);
            return names;
        }
        let assembly = view.open_data_by_id::<AssemblyModule>(data);
        let mut names = Self(Vec::new());
        if let Some(assembly) = assembly {
            let assembly = assembly.persistent;
            names.add_saved(serde_json::to_value(assembly).unwrap_or_default());
        }
        names
    }

    /// [`Self::of`] without the files, which only the build of a Part reads.
    pub(super) fn of_part(part: &PersistentData, outer: &[Parameter]) -> Self {
        let mut names = Self(Vec::new());
        names.add_saved(serde_json::to_value(outer).unwrap_or_default());
        for step in part.steps() {
            names.add(&step.name);
            let ModelingOperation::Sketch(sketch) = &step.operation else {
                continue;
            };
            for (_, entity) in &sketch.entities {
                if let SketchEntity::Text(text) = entity {
                    if text.font.file().is_some() {
                        names.add(text.font.name());
                    }
                }
            }
        }
        for (_, name) in part.body_names() {
            names.add(name);
        }
        names.add_saved(serde_json::to_value(part).unwrap_or_default());
        names
    }

    fn add(&mut self, name: &str) {
        self.0.push(name.to_owned());
    }

    /// The parts and missing files that the files `part` imports name.
    fn add_files(&mut self, view: &ProjectView, part: &PersistentData) {
        for step in part.steps() {
            let ModelingOperation::Import(file) = &step.operation else {
                continue;
            };
            let Some(bytes) = view.attachment(file.attachment) else {
                continue;
            };
            // The build of the Part read it before, so this waits for nothing.
            let contents = file.format.contents(bytes);
            let Ok(tree) = contents.as_ref() else {
                continue;
            };
            let parts = tree.products.iter().map(|product| &product.name);
            let solids = tree.flat.solids.iter().map(|solid| &solid.name);
            self.0.extend(parts.chain(solids).flatten().cloned());
            self.0.extend(tree.missing_files.iter().cloned());
        }
    }

    /// The texts of `saved` that are no plain word.
    fn add_saved(&mut self, saved: Value) {
        match saved {
            Value::String(text) if !plain(&text) => self.0.push(text),
            Value::Array(items) => items.into_iter().for_each(|item| self.add_saved(item)),
            Value::Object(fields) => {
                for (key, value) in fields {
                    if !plain(&key) {
                        self.0.push(key);
                    }
                    self.add_saved(value);
                }
            }
            _ => {}
        }
    }

    /// `message` of the model with each of these texts that it repeats marked as such.
    #[must_use]
    pub fn says(&self, message: &str) -> String {
        text(&sentence(message, self.0.iter().map(String::as_str)))
    }
}

/// Whether `text` is one word, like the name of a kind of step, or a number with a unit. Those
/// stand in the sentences of the app as well and tell nobody what to do.
fn plain(text: &str) -> bool {
    let word = |text: &str| {
        let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
        text.len() <= 60 && text.chars().all(part)
    };
    let number = |text: &str| text.parse::<f64>().is_ok();
    word(text)
        || number(text)
        || text
            .split_once(' ')
            .is_some_and(|(value, unit)| number(value) && unit.len() <= 3 && word(unit))
}

/// `message`, which [`Names::says`] made, under the name of the step it is about.
#[must_use]
pub fn named(part: &PersistentData, step: Uuid, message: &str) -> String {
    let step = part.steps().iter().find(|s| s.id == step);
    step.map_or_else(
        || text(message),
        |step| text(&format!("{}: {message}", quoted(&step.name))),
    )
}
