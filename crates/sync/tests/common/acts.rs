//! What the user of a device does in the random tests, and what the device shows then.

#![allow(dead_code, reason = "only the random tests act")]

use super::peers::{depth, point, sketch_edit, FILLET};
use super::{Device, Rng};
use modeling_module::expression::Parameter;
use modeling_module::operation::sketch::{DistanceAxis, Point2D, SketchChange, SketchConstraint};
use modeling_module::persistent_data::{Delete, ModelingTransaction};
use modeling_module::ModelingModule;
use project::{Access, BranchId, ChangeBuilder, ModuleRegistry};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Names the seed of a run that fails.
pub struct Seed(pub u64);

impl Drop for Seed {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("failing seed {0}, run it alone with SYNC_SEED={0}", self.0);
        }
    }
}

pub type Counts = BTreeMap<&'static str, usize>;

fn edit(device: &mut Device, reg: &ModuleRegistry, rng: &mut Rng, made: &mut u128) {
    *made += 1;
    let size = f64::from(u8::try_from(5 + rng.below(20)).unwrap());
    let distance = |a: u128, b: u128| {
        sketch_edit(SketchChange::AddConstraint {
            id: Uuid::from_u128(1000 + *made),
            constraint: SketchConstraint::Distance {
                a: point(a),
                b: point(b),
                value: size,
                axis: DistanceAxis::Aligned,
            },
        })
    };
    let args = match rng.below(7) {
        0 => depth(size),
        1 => distance(0, 1),
        2 => distance(1, 2),
        3 => sketch_edit(SketchChange::MovePoint {
            id: point(2),
            pos: Point2D::new(size, 2.0 * size),
        }),
        4 => sketch_edit(SketchChange::DeletePoint { id: point(3) }),
        5 => ModelingTransaction::SetParameter(Parameter::new("w", size.to_string())),
        _ => ModelingTransaction::Delete(Delete {
            id: FILLET,
            name: "Fillet 2".into(),
        }),
    };
    device.part.commit(reg, args);
}

/// One action of the user of `device`.
pub fn act(
    device: &mut Device,
    reg: &ModuleRegistry,
    rng: &mut Rng,
    made: &mut u128,
    counts: &mut Counts,
) {
    let part = device.part.part;
    let project = &mut device.part.project;
    let what = match rng.below(20) {
        0..=8 => {
            edit(device, reg, rng, made);
            "edits"
        }
        9 | 10 => {
            project.undo_in(part);
            "undos"
        }
        11 => {
            project.redo_in(part);
            "redos"
        }
        12 | 13 => {
            let length = [10, 1000, 100_000][rng.below(3)];
            let bytes = rng.bytes(length);
            device.add_file(bytes, reg);
            "files"
        }
        14 => {
            *made += 1;
            let view = project.create_view(reg).unwrap();
            let mut cb = ChangeBuilder::from(&view);
            let path = format!("/Plate {}", rng.below(3));
            let path = path.try_into().unwrap();
            let _ = view.create_document::<ModelingModule>(&mut cb, path);
            project.apply_changes(cb, reg).unwrap();
            "documents"
        }
        // Who has a branch of their own makes no other.
        15 if project.access() == Access::Edit => {
            *made += 1;
            let name = format!("Branch {made}");
            project
                .create_branch(BranchId::new(), &name, reg)
                .expect("its name is new");
            "branches"
        }
        16 | 17 => {
            let branches = project.branches(reg).unwrap();
            let branch = branches[rng.below(branches.len())].id;
            project.switch_branch(branch);
            if project.write_refusal().is_some() {
                // A guest looks at it and goes on where they may write.
                if let Access::OwnBranch(own) = project.access() {
                    project.switch_branch(own);
                }
            }
            // The start of the bracket is on every branch.
            "switches"
        }
        _ => {
            let branches = project.branches(reg).unwrap();
            let from = branches[rng.below(branches.len())].id;
            let taken = project.heads();
            match project.merge_branch_at(from, project.current_branch(), taken) {
                Ok(()) => "merges",
                Err(_) => "refused merges",
            }
        }
    };
    *counts.entry(what).or_default() += 1;
}

/// What a device shows of every branch, with the sketches as solved and the errors of the build.
pub fn shown(device: &Device, reg: &ModuleRegistry) -> Vec<String> {
    let project = device.project();
    let mut out = Vec::new();
    for branch in project.branches(reg).unwrap() {
        let view = project.create_view_at(reg, branch.id, u64::MAX).unwrap();
        let documents = view.documents().map(|d| (d.id, d.path().cloned()));
        let mut documents: Vec<String> = documents.map(|d| format!("{d:?}")).collect();
        documents.sort();
        let part = view.open_data_by_id::<ModelingModule>(device.part.part);
        let built = part.map(|part| {
            let model = part.persistent.build();
            let bits = model.sketches.iter().map(|(id, sketch)| {
                let points = sketch.points.iter();
                let points = points.map(|(_, p)| (p.pos.x.to_bits(), p.pos.y.to_bits()));
                (*id, points.collect::<Vec<_>>())
            });
            let bits: Vec<_> = bits.collect();
            format!("{:?} {bits:?} {:?}", part.persistent, model.errors)
        });
        let items = project.review_items(reg, branch.id).unwrap();
        let lost = project.lost_edits(reg, branch.id).unwrap();
        let reports = view.reports();
        out.push(format!(
            "{branch:?} {documents:?} {built:?} {items:?} {lost:?} {reports:?}"
        ));
    }
    out
}
