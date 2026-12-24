//! Upgrading a saved body of an older format or module version before it is deserialized.

use crate::format::FORMAT_VERSION;
use crate::module_data::{
    MigrateFn, ModuleId, ModuleRegistry, ModuleRegistryEntry, ModuleVersions,
};
use serde::Deserialize;
use serde_json::Value;

/// Upgrades of the saved body from each format version to the next, the first from version 1.
const FORMAT_STEPS: [fn(&mut Value); FORMAT_VERSION as usize - 1] = [drop_branch_and_clock];

/// Version 1 to 2: the open branch and the clock leave the body, since the user state holds the
/// one and the log gives the other. Every entry stays as it was.
fn drop_branch_and_clock(body: &mut Value) {
    if let Some(body) = body.as_object_mut() {
        body.remove("branch");
        body.remove("lamport_clock");
    }
}

/// Upgrades `body` saved at format version `from` to [`FORMAT_VERSION`].
pub fn upgrade_format(from: u16, body: &mut Value) {
    for step in &FORMAT_STEPS[usize::from(from) - 1..] {
        step(body);
    }
}

/// Upgrades every stored transaction's args in `body`, saved at `modules`, to the registered versions.
pub fn upgrade_args(body: &mut Value, modules: &ModuleVersions, reg: &ModuleRegistry) {
    let Some(log) = body.get_mut("log").and_then(Value::as_array_mut) else {
        return;
    };
    let payloads = log
        .iter_mut()
        .filter_map(|entry| entry.get_mut("payload")?.as_object_mut());
    for payload in payloads {
        let changes = payload
            .iter_mut()
            .filter(|(kind, _)| matches!(kind.as_str(), "Changes" | "UserState"))
            .filter_map(|(_, changes)| changes.as_array_mut())
            .flatten();
        for change in changes.filter_map(Value::as_object_mut) {
            for (kind, change) in change {
                let step: fn(&ModuleRegistryEntry) -> MigrateFn = match kind.as_str() {
                    "Transaction" | "Resolve" => |entry| entry.migrate_args,
                    "UserTransaction" => |entry| entry.migrate_user_args,
                    _ => continue,
                };
                if kind == "Resolve" {
                    upgrade_target(change, modules, reg);
                }
                if let Some(args) = change.get_mut("args") {
                    upgrade(args, modules, reg, step);
                }
            }
        }
    }
}

/// Upgrades the `target` of a stored choice with the steps of the module of its `args`.
fn upgrade_target(choice: &mut Value, modules: &ModuleVersions, reg: &ModuleRegistry) {
    let Some(module) = choice
        .get("args")
        .and_then(|args| args.get("module"))
        .and_then(|module| ModuleId::deserialize(module).ok())
    else {
        return;
    };
    let (Some(&from), Some(target)) = (modules.get(&module), choice.get_mut("target")) else {
        return;
    };
    reg.migrate(module, from, |entry| entry.migrate_target, target);
}

/// Upgrades the `data` of erased `args` with the steps of its module.
fn upgrade(
    args: &mut Value,
    modules: &ModuleVersions,
    reg: &ModuleRegistry,
    step: fn(&ModuleRegistryEntry) -> MigrateFn,
) {
    let Some(module) = args
        .get("module")
        .and_then(|module| ModuleId::deserialize(module).ok())
    else {
        return;
    };
    let (Some(&from), Some(data)) = (modules.get(&module), args.get_mut("data")) else {
        return;
    };
    reg.migrate(module, from, step, data);
}
