//! Mirror, linear and circular patterns and offsets, decided by the tool the dialog of the
//! desktop uses.
use super::{
    id, modify::LISTED, problem, unique, wire, Change, Editor, Error, Input, Sketch, Target,
};
use crate::input;
use modeling_module::{
    operation::sketch_pattern::{AngleSpread, PatternKind, PatternRow, SketchPattern},
    tool::{
        sketch_names::SketchPick,
        sketch_pattern::{self as tool, PatternField},
    },
};
use serde_json::{json, Value};
use texts::untranslated;
use uuid::Uuid;
use wire::Layout;

/// The tool gives no reason for a pick of the wrong kind.
fn refused(reason: Option<String>) -> Error {
    reason.map_or_else(|| input(untranslated("A pattern copies curves, along or across a straight line or an axis, or about a point. One of the picks is of another kind.")), Error::Design)
}

/// The numbers of `layout`, its lines and center not picked yet.
pub fn numbers(layout: &Layout) -> PatternKind {
    let row = |count, spacing| PatternRow {
        direction: Uuid::nil(),
        count,
        spacing,
    };
    match layout {
        Layout::Offset { distance_mm } => PatternKind::Offset {
            distance: *distance_mm,
            right: Vec::new(),
        },
        Layout::Mirror { .. } => PatternKind::Mirror { axis: Uuid::nil() },
        Layout::Linear {
            count,
            spacing_mm,
            second,
            ..
        } => PatternKind::Linear {
            first: row(*count, *spacing_mm),
            second: second.as_ref().map(|s| row(s.count, s.spacing_mm)),
        },
        Layout::Circular {
            count,
            angle_deg,
            per_copy,
            ..
        } => PatternKind::Circular {
            center: Uuid::nil(),
            count: *count,
            angle: angle_deg.to_radians(),
            spread: if *per_copy {
                AngleSpread::Step
            } else {
                AngleSpread::Total
            },
        },
    }
}

impl Editor<'_> {
    pub(super) fn add_pattern(
        &self,
        curves: &[Target],
        layout: &Layout,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let mut pattern = SketchPattern::new(Vec::new(), numbers(layout));
        let empty = pattern.kind.clone();
        self.copy_curves(self.seed, &mut pattern, curves)?;
        self.place(self.seed, &mut pattern, &empty, layout)?;
        self.store(self.seed, pattern)
    }

    pub(super) fn edit_pattern(
        &self,
        target: &Target,
        curves: Option<&[Target]>,
        layout: Option<&Layout>,
    ) -> Result<(Uuid, Vec<Change>), Error> {
        let id = id(target)?;
        unique(&self.stored.patterns, id)?;
        let mut pattern = self.shown.pattern(id).ok_or(Error::Stale)?.clone();
        let before = pattern.kind.clone();
        if let Some(layout) = layout {
            let mut kind = numbers(layout);
            if !tool::type_of(&before).becomes(tool::type_of(&kind), true) {
                return Err(problem(untranslated(
                    "A pattern keeps its kind. Delete it and create one of the other kind.",
                )));
            }
            if self.step.expressions.iter().any(
                |(input, _)| matches!(input, Input::SketchPattern { pattern, .. } if *pattern == id),
            ) {
                return Err(problem(untranslated(
                    "A number of this pattern has a formula. Change it in the window of the app.",
                )));
            }
            if let (PatternKind::Offset { right, .. }, PatternKind::Offset { right: held, .. }) =
                (&mut kind, &before)
            {
                right.clone_from(held);
            }
            pattern.kind = kind;
        }
        if let Some(curves) = curves {
            pattern.sources.clear();
            self.copy_curves(id, &mut pattern, curves)?;
        }
        if let Some(layout) = layout {
            self.place(id, &mut pattern, &before, layout)?;
        }
        self.store(id, pattern)
    }

    /// Copies exactly `curves`, a polygon whole when they name one of its sides.
    fn copy_curves(
        &self,
        id: Uuid,
        pattern: &mut SketchPattern,
        curves: &[Target],
    ) -> Result<(), Error> {
        let mut picks = Vec::with_capacity(curves.len());
        for curve in curves {
            let curve = self.entity(curve)?;
            tool::refuse_curve(self.shown, id, pattern, curve).map_err(refused)?;
            picks.push(curve);
        }
        tool::add_curves(self.shown, pattern, picks.iter().copied());
        if picks.iter().any(|curve| !pattern.sources.contains(curve)) {
            return Err(problem(untranslated(
                "The pattern cannot take all these curves. An offset takes no three curves meeting in one point, and no edge covered by another curve.",
            )));
        }
        Ok(())
    }

    /// Picks the lines or the center of `layout` for `pattern`, which was laid out like `before`.
    fn place(
        &self,
        id: Uuid,
        pattern: &mut SketchPattern,
        before: &PatternKind,
        layout: &Layout,
    ) -> Result<(), Error> {
        let line = |target| Ok::<_, Error>(SketchPick::Entity(self.line_or_axis(target)?));
        let picks = match layout {
            Layout::Offset { .. } => vec![],
            Layout::Mirror { line: axis } => vec![(PatternField::MirrorLine, line(axis)?)],
            Layout::Linear {
                line: first,
                second,
                ..
            } => {
                let mut picks = vec![(PatternField::Direction, line(first)?)];
                if let Some(row) = second {
                    picks.push((PatternField::SecondDirection, line(&row.line)?));
                }
                picks
            }
            Layout::Circular { center, .. } => vec![(
                PatternField::Center,
                SketchPick::Point(self.point_or_origin(center)?),
            )],
        };
        tool::lay_out(self.shown, id, pattern, before, picks).map_err(refused)
    }

    fn store(&self, id: Uuid, mut pattern: SketchPattern) -> Result<(Uuid, Vec<Change>), Error> {
        if let Some(missing) = tool::missing(&pattern) {
            return Err(Error::Design(missing.into()));
        }
        let change = tool::change(self.shown, id, &mut pattern).ok_or_else(|| {
            Error::Unchanged(untranslated(
                "Nothing changed, the pattern already is as asked.",
            ))
        })?;
        Ok((id, vec![change]))
    }
}

/// Refuses pattern `id` as its dialog does, and reports what it copies.
pub(super) fn check(after: &Sketch, id: Uuid) -> Result<Value, Error> {
    if let Some(refusal) = tool::judge(after, id).refusal() {
        return Err(Error::Design(refusal.into()));
    }
    let pattern = after.pattern(id).ok_or(Error::Stale)?;
    let sources = &pattern.sources;
    Ok(json!({
        "sources": sources[..sources.len().min(LISTED)],
        "source_count": sources.len(),
        "copies": pattern.kind.instances().len(),
    }))
}
