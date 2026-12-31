//! The transactions that write a part into another project (`docs/specs/copy-to-project.md`).

use crate::expression::{self, Expression, Parameter};
use crate::number::Input;
use crate::operation::sketch_solve::{apply_solution_from, solve_typed};
use crate::operation::{ModelingOperation, Operation};
use crate::persistent_data::{
    ModelingTransaction, PersistentData, RenameBody, SetBodyMaterial, Settled, SettledStep, Step,
};
use crate::ModelingModule;
use module::DataSection;
use project::{AttachmentId, DataId, WritesState};
use sketch_solver::SolveStatus;
use uuid::Uuid;

impl WritesState for ModelingModule {
    /// Stores each sketch that edits made apart met in where the build solves it, since no
    /// transaction marks it to be solved.
    fn settle(data: &mut PersistentData, _own: &[DataId]) -> Result<(), String> {
        for step in &mut data.steps {
            if !std::mem::take(&mut step.merged) || step.solves_in_walk() {
                continue;
            }
            let ModelingOperation::Sketch(sketch) = &mut step.operation else {
                continue;
            };
            let solved = solve_typed(sketch);
            if solved.status != SolveStatus::Converged {
                return Err(step.name.clone());
            }
            let stored = sketch.clone();
            apply_solution_from(sketch, &solved, &stored);
        }
        Ok(())
    }

    fn files(data: &PersistentData) -> Vec<AttachmentId> {
        let of = |step: &Step| match &step.operation {
            ModelingOperation::Import(import) => std::iter::once(import.attachment)
                .chain(import.names)
                .collect(),
            ModelingOperation::ReferenceImage(image) => vec![image.image],
            ModelingOperation::Sketch(sketch) => sketch.font_files().into_iter().collect(),
            _ => Vec::new(),
        };
        data.steps.iter().flat_map(of).collect()
    }

    fn writes(data: &PersistentData) -> Vec<ModelingTransaction> {
        let mut writer = Writer::default();
        if data.units() != writer.made.units() {
            writer.write(ModelingTransaction::SetUnits(data.units()));
        }
        for parameter in data.parameters().iter() {
            writer.write(ModelingTransaction::SetParameter(parameter.clone()));
        }
        for step in &data.steps {
            writer.write_step(step, data);
        }
        for folder in data.folders() {
            writer.write(ModelingTransaction::Group {
                id: folder.id,
                name: folder.name.clone(),
                steps: folder.steps.clone(),
            });
        }
        for (id, name) in data.body_names() {
            writer.write(ModelingTransaction::RenameBody(RenameBody {
                id: id.clone(),
                new_name: name.clone(),
            }));
        }
        for (id, material) in data.body_materials() {
            writer.write(ModelingTransaction::SetBodyMaterial(SetBodyMaterial {
                id: id.clone(),
                material: *material,
            }));
        }
        for (body, pattern) in data.flat_patterns() {
            writer.write(ModelingTransaction::SetFlatPattern {
                body: body.clone(),
                pattern: Some(Box::new(pattern.clone())),
            });
        }
        writer.written
    }
}

/// The transactions written so far and the part they make.
#[derive(Default)]
struct Writer {
    made: PersistentData,
    written: Vec<ModelingTransaction>,
}

impl Writer {
    fn write(&mut self, transaction: ModelingTransaction) {
        self.made.apply(transaction.clone());
        self.written.push(transaction);
    }

    /// The step written last.
    fn last(&self) -> Option<&Step> {
        self.made.steps.last()
    }

    fn write_step(&mut self, step: &Step, data: &PersistentData) {
        for transaction in crate::session_data::create(step, None) {
            let ModelingTransaction::SetExpression {
                step_id,
                input,
                expression: Some(expression),
                ..
            } = transaction
            else {
                self.write(transaction);
                continue;
            };
            let set = |expression| ModelingTransaction::SetExpression {
                step_id,
                input,
                expression: Some(expression),
                // Its values are stored in the step already.
                settled: Some(Settled::default()),
            };
            let mut tried = self.made.clone();
            tried.apply(set(expression.clone()));
            if holds(tried.steps.last(), input, &expression) {
                self.write(set(expression));
            } else {
                self.write_unsolved(step_id, input, &expression, data);
            }
        }
        // An expression sets what is typed with it, such as the mode of an extrude, which can
        // have been changed after it.
        let changes = self.last().map_or_else(Vec::new, |made| {
            if made.operation == step.operation {
                return Vec::new();
            }
            made.operation.changes_to(&step.operation)
        });
        for change in changes {
            self.write(ModelingTransaction::Edit {
                step_id: step.id,
                change,
            });
        }
    }

    /// Writes a number typed into a sketch it doesn't solve, which stays as typed only where
    /// deleting a parameter put it (`SettledStep::unsolved`).
    fn write_unsolved(
        &mut self,
        step_id: Uuid,
        input: Input,
        typed: &Expression,
        data: &PersistentData,
    ) {
        let taken = |name: &String| {
            let named = |p: &Parameter| p.name == *name;
            let read = |text: &str| expression::names(text).contains(name);
            data.parameters()
                .iter()
                .any(|p| named(p) || read(&p.expression.text))
                || (data.steps.iter().flat_map(|step| &step.expressions))
                    .any(|(_, expression)| read(&expression.text))
        };
        let mut name = String::from("typed");
        while taken(&name) {
            name.push('_');
        }
        self.write(ModelingTransaction::SetParameter(Parameter {
            id: Uuid::new_v4(),
            name: name.clone(),
            expression: typed.clone(),
        }));
        self.write(ModelingTransaction::SetExpression {
            step_id,
            input,
            expression: Some(Expression {
                text: name.clone(),
                ..typed.clone()
            }),
            settled: Some(Settled::default()),
        });
        // Every step with such a number is named, or this would store its values.
        let plain = |step: &&Step| step.expressions.iter().any(|(_, typed)| typed.is_plain());
        let unsolved = (self.made.steps.iter())
            .filter(|step| step.id == step_id || plain(step))
            .map(|step| SettledStep::unsolved(step.id))
            .collect();
        self.write(ModelingTransaction::DeleteParameter {
            name,
            value: Some(typed.text.clone()),
            settled: Some(unsolved),
        });
    }
}

fn holds(step: Option<&Step>, input: Input, expression: &Expression) -> bool {
    step.is_some_and(|step| {
        step.expressions
            .iter()
            .any(|(held, typed)| *held == input && typed == expression)
    })
}
