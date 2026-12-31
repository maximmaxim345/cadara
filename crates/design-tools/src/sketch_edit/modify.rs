//! Deleting, resizing, moving and copying geometry of a sketch, decided by the tools the desktop
//! uses.
use super::{
    id, problem, reserved, Change, Constraint, Editor, Error, Expression, Input, Sketch,
    SolvedSketch, Target,
};
use crate::input;
use modeling_module::{
    inputs::NoProject,
    operation::{
        sketch_pattern::copy_id,
        sketch_polygon::{polygon_part, PolygonPart},
        sketch_text::SketchFont,
        sketch_transform::{TransformCenter, TransformError, TransformValues},
    },
    session_data::TransformDialog,
    tool::{
        sketch_curves,
        sketch_delete::{self, Several},
        sketch_names::{constraint_name, SketchPick},
        sketch_transform::{self, Refusal},
    },
};
use serde_json::{json, Value};
use texts::untranslated;
use uuid::Uuid;

/// How many names or ids of one kind a report lists.
pub(super) const LISTED: usize = 64;
/// How far a set radius may solve from what was asked, in mm.
const REACHED: f64 = 1e-6;

/// What a move or copy is asked to do.
pub(super) struct Move<'a> {
    pub geometry: &'a [Target],
    pub values: TransformValues,
    pub about: Option<&'a Target>,
    pub copy: bool,
}

/// What a step writes with its changes: the target, formulas and a report of its own.
pub(super) struct Written {
    pub target: Uuid,
    pub changes: Vec<Change>,
    pub expressions: Vec<(Input, Option<Expression>)>,
    pub report: Value,
}

fn copies_stay(sketch: &Sketch, picks: &[SketchPick]) -> Result<(), Error> {
    sketch_delete::copies_refusal(sketch, picks)
        .map_or(Ok(()), |refusal| Err(Error::Design(refusal)))
}

impl Editor<'_> {
    /// The point, curve or polygon `target` names, the last by its circle, which stands for all of it.
    fn pick(&self, target: &Target) -> Result<SketchPick, Error> {
        let id = id(target)?;
        if reserved(id) {
            return Err(input(untranslated(
                "The origin and the axes of a sketch stay as they are.",
            )));
        }
        if self.stored.polygons.iter().any(|(i, _)| *i == id) {
            return Ok(SketchPick::Entity(polygon_part(id, PolygonPart::Circle)));
        }
        if self.shown.polygon_of(id).is_some() {
            return Err(problem(untranslated(
                "Name the polygon itself, not one of its parts.",
            )));
        }
        let pick = if self.shown.points.iter().any(|(i, _)| *i == id) {
            SketchPick::Point(id)
        } else if self.shown.entities.iter().any(|(i, _)| *i == id) {
            SketchPick::Entity(id)
        } else {
            return Err(Error::Stale);
        };
        copies_stay(self.shown, &[pick])?;
        Ok(pick)
    }

    pub(super) fn delete(&self, geometry: &[Target]) -> Result<Written, Error> {
        let target = id(geometry.first().ok_or(Error::Invalid)?)?;
        let whole = |id: Uuid| {
            self.stored.patterns.iter().any(|(i, _)| *i == id)
                || self.stored.fillets.iter().any(|(i, _)| *i == id)
        };
        let (glyph, picks) = if let ([_], true) = (geometry, whole(target)) {
            (Some(target), vec![])
        } else {
            for item in geometry {
                if whole(id(item)?) {
                    return Err(problem(untranslated(
                        "Delete a pattern, fillet or chamfer in an edit of its own.",
                    )));
                }
            }
            let picks = geometry.iter().map(|item| self.pick(item));
            (None, picks.collect::<Result<Vec<_>, _>>()?)
        };
        // The report lists what goes along, so the sentence for the user stays out of it.
        let name = |id| constraint_name(self.shown, id);
        let deletion = sketch_delete::delete(self.shown, picks, glyph, Several::Selection, name);
        // The ends of a projected edge come with it, so the step holds none of them to delete.
        let held = |point: &Uuid| self.stored.points.iter().any(|(id, _)| id == point);
        let mut changes = deletion.changes;
        changes.retain(|change| !matches!(change, Change::DeletePoint { id } if !held(id)));
        Ok(Written {
            target,
            changes,
            expressions: vec![],
            report: json!({}),
        })
    }

    pub(super) fn resize(
        &self,
        target: &Target,
        radius: f64,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let id = self.entity(target)?;
        copies_stay(self.shown, &[SketchPick::Entity(id)])?;
        let change = sketch_curves::resize(self.stored, id, radius)
            .map_err(|error| Error::Design(error.to_string()))?;
        Ok((id, vec![change]))
    }

    /// Refuses a middle that depends on letters of a font file, which only the project has.
    fn letters_known(&self, picks: &[Uuid]) -> Result<(), Error> {
        let mut texts = picks.iter().filter_map(|id| self.shown.text(*id));
        if texts.any(|text| matches!(text.font, SketchFont::File { .. })) {
            return Err(problem(untranslated(
                "The font of a text here is a file of the project, so the middle of the geometry is not known. Name the point to turn and scale about.",
            )));
        }
        Ok(())
    }

    pub(super) fn transform(&self, edit: &Move<'_>) -> Result<Written, Error> {
        let first = id(edit.geometry.first().ok_or(Error::Invalid)?)?;
        let picks = edit.geometry.iter().map(|item| self.pick(item));
        let picks = picks.collect::<Result<Vec<_>, _>>()?;
        let (mut dialog, refused) = sketch_transform::opened(self.shown, picks);
        if let Some((_, error)) = refused {
            return Err(Error::Design(error.to_string()));
        }
        dialog = TransformDialog {
            center: match edit.about {
                Some(about) => TransformCenter::Point(self.point_or_origin(about)?),
                None => TransformCenter::Middle,
            },
            values: edit.values,
            copy: edit.copy,
            ..dialog
        };
        if edit.about.is_none() && dialog.values.turns() {
            self.letters_known(&dialog.picks)?;
        }
        let expressed = sketch_transform::expressed(self.step);
        // A move gives points that let go of a fixed one an id from the same seed.
        let built = sketch_transform::build(self.shown, self.seed, &dialog, &NoProject, &expressed)
            .map_err(|refusal| stays(&refusal))?;
        // What a move removes is in the report of every edit.
        let mut report = if edit.copy {
            json!({"without": listed(&built.removed), "notice": copied_fixes(&built.changes)})
        } else {
            json!({"left_points": listed(&built.let_go)})
        };
        let mut target = first;
        let expressions = if edit.copy {
            let copies: Vec<Value> = edit
                .geometry
                .iter()
                .filter_map(Target::id)
                .map(|source| json!({"source": source, "copy": copy_id(self.seed, source, 1)}))
                .collect();
            report["copies"] = json!(copies);
            target = copy_id(self.seed, first, 1);
            sketch_transform::copied_formulas(self.step, &built.copied)
        } else {
            Vec::new()
        };
        Ok(Written {
            target,
            changes: built.changes,
            expressions,
            report,
        })
    }
}

/// Says which Fix constraints a copy brought along. They alone can make it look constrained.
fn copied_fixes(changes: &[Change]) -> Option<String> {
    let fixes = changes.iter().filter_map(|change| match change {
        Change::AddConstraint {
            id,
            constraint: Constraint::Fix { .. },
        } => Some(id.to_string()),
        _ => None,
    });
    let fixes: Vec<String> = fixes.collect();
    if fixes.is_empty() {
        return None;
    }
    let brought = untranslated(
        "The copy brought Fix constraints along, which hold it in place without dimensions. The solver counts them. They are",
    );
    let listed = fixes[..fixes.len().min(LISTED)].join(", ");
    let left = fixes.len().saturating_sub(LISTED);
    Some(if left == 0 {
        format!("{brought} {listed}.")
    } else {
        format!(
            "{brought} {listed} {} {left}.",
            untranslated("and more, in number")
        )
    })
}

/// The first ids of a list and how many it has.
fn listed(ids: &[Uuid]) -> Value {
    json!({"count": ids.len(), "ids": ids[..ids.len().min(LISTED)]})
}

/// Why a move or copy does nothing, with the item that is in its way.
fn stays(refusal: &Refusal) -> Error {
    use TransformError as E;
    let held = match refusal {
        Refusal::Held(E::Fixed(id) | E::ArcStays(id) | E::HeldByCopy(id) | E::Expression(id)) => {
            Some(id)
        }
        _ => None,
    };
    Error::Design(held.map_or_else(|| refusal.to_string(), |id| format!("{refusal} {id}")))
}

/// Refuses a radius the constraints of the solved sketch did not take.
pub(super) fn check_radius(solution: &SolvedSketch, id: Uuid, radius: f64) -> Result<(), Error> {
    let mut solved = solution.radii.iter().filter(|(i, _)| *i == id);
    if solved.any(|(_, solved)| (solved - radius).abs() <= REACHED) {
        return Ok(());
    }
    Err(problem(untranslated(
        "Constraints hold this radius. Change the dimension or constraint that sets it.",
    )))
}

fn gone<T>(before: &[(Uuid, T)], after: &[(Uuid, T)]) -> Vec<Uuid> {
    let left: std::collections::HashSet<Uuid> = after.iter().map(|(id, _)| *id).collect();
    let ids = before.iter().map(|(id, _)| *id);
    ids.filter(|id| !left.contains(id)).collect()
}

/// Every stored item an edit took out of the sketch, with how many of a kind when it lists fewer.
pub(super) fn removed(before: &Sketch, after: &Sketch) -> Value {
    let kinds = [
        ("points", gone(&before.points, &after.points)),
        ("curves", gone(&before.entities, &after.entities)),
        ("constraints", gone(&before.constraints, &after.constraints)),
        ("patterns", gone(&before.patterns, &after.patterns)),
        ("fillets", gone(&before.fillets, &after.fillets)),
        ("polygons", gone(&before.polygons, &after.polygons)),
    ];
    let kinds = kinds.into_iter().filter(|(_, ids)| !ids.is_empty());
    let rows = kinds.map(|(kind, ids)| (kind.to_owned(), listed(&ids)));
    Value::Object(rows.collect())
}
