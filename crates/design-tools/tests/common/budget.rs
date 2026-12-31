//! The budget checks of a Part that reads no files.
#![allow(dead_code, reason = "each test file uses some of these")]
use design_tools::{part_edit, PlanError};
use modeling_module::{expression::Parameter, inputs::NoProject, persistent_data::PersistentData};

pub fn check_budget(before: &PersistentData, after: &PersistentData) -> Result<(), PlanError> {
    part_edit::check_budget(before, after, &NoProject)
}

pub fn check_budget_with_host(
    before: &PersistentData,
    after: &PersistentData,
    host: &[Parameter],
) -> Result<(), PlanError> {
    part_edit::check_budget_with_host(before, after, host, &NoProject)
}
