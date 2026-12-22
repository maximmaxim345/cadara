//! Optional module hooks the history rules read, such as project wide data.

use crate::module_data::{ModuleId, ModuleRegistry};
use module::Module;

/// The hooks a module was registered with.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hooks {
    pub project_wide: bool,
}

impl ModuleRegistry {
    fn hooks_mut<M: Module>(&mut self) -> &mut Hooks
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        if !self.0.contains_key(&ModuleId::from_module::<M>()) {
            self.register::<M>();
        }
        &mut self
            .0
            .get_mut(&ModuleId::from_module::<M>())
            .expect("registered above")
            .hooks
    }

    /// Registers `M` as a module of project wide data, which every branch shows alike. A module
    /// can never stop or start being project wide once files hold its data.
    pub fn register_project_wide<M: Module>(&mut self)
    where
        M::PersistentData: for<'de> serde::Deserialize<'de>,
    {
        self.hooks_mut::<M>().project_wide = true;
    }
}
