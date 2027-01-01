//! Patterns of placed parts and what can happen to their copies alone. A copy is no item of the
//! Assembly: a build places it under an ID that stays the same, which commands name it by.
use super::{
    persistent, problem, target, Assembly, AssemblySession, BuiltAssembly, DraftItem, Edit, Error,
    ItemId, ItemTool, ProjectView, Target, Tx, Uuid,
};
use crate::input;
use assembly_module::{
    number::Number,
    pattern::{InstancePattern, InstancePatternKind, PatternAxis},
    tool::pattern::{emptied_pattern, PatternDialog, PatternRefusal, PatternType},
};
use design_commands::assembly_edit::{Axis, PatternKind, MAX_PATTERN_COUNT};
use modeling_module::{
    expression::{Expression, Units},
    operation::pattern::WorldAxis,
};
use texts::untranslated;

/// What a command writes for a pattern, before the changes that keep in place what it frees.
pub(super) struct PatternEdit {
    pub(super) id: Uuid,
    pub(super) writes: Vec<Tx>,
    /// The pattern as its dialog has it, for the commands that go through one.
    pub(super) draft: AssemblySession,
}

const fn kind(kind: PatternKind) -> PatternType {
    match kind {
        PatternKind::Linear => PatternType::Linear,
        PatternKind::Circular => PatternType::Circular,
        PatternKind::Holes => PatternType::Holes,
    }
}

const fn world(axis: Axis) -> PatternAxis {
    PatternAxis::world(match axis {
        Axis::X => WorldAxis::X,
        Axis::Y => WorldAxis::Y,
        Axis::Z => WorldAxis::Z,
    })
}

fn refused(refusal: PatternRefusal) -> Error {
    problem(refusal.message())
}

/// The numbers and the axis a command states for a pattern.
#[derive(Default)]
struct Layout {
    axis: Option<Axis>,
    count: Option<u32>,
    spacing_mm: Option<f64>,
    angle_deg: Option<f64>,
}

/// Plans the commands on patterns with the tool of the Pattern dialog, `None` for another one.
/// `built` is the build of `assembly`. The same input always gives the same writes.
///
/// # Errors
/// Refuses missing items, copies of another pattern and what the pattern cannot take.
#[allow(clippy::too_many_lines, reason = "one arm per command")]
pub(super) fn pattern_edit(
    view: &ProjectView,
    assembly: &Assembly,
    built: &BuiltAssembly,
    edit: &Edit,
    seed: Uuid,
) -> Result<Option<PatternEdit>, Error> {
    let mut dialog = Patterns {
        assembly,
        built,
        session: AssemblySession::default(),
        dialog: PatternDialog::default(),
    };
    let (id, direct) = match edit {
        Edit::CreateLinearPattern {
            items,
            axis,
            count,
            spacing_mm,
        } => {
            let layout = Layout {
                axis: Some(*axis),
                count: Some(*count),
                spacing_mm: Some(*spacing_mm),
                ..Layout::default()
            };
            dialog.create(seed, items, PatternType::Linear, &layout)?;
            (seed, None)
        }
        Edit::CreateCircularPattern {
            items,
            axis,
            count,
            angle_deg,
        } => {
            let layout = Layout {
                axis: Some(*axis),
                count: Some(*count),
                angle_deg: Some(*angle_deg),
                ..Layout::default()
            };
            dialog.create(seed, items, PatternType::Circular, &layout)?;
            (seed, None)
        }
        Edit::FillHoles { items } => {
            dialog.fill(seed, items)?;
            (seed, None)
        }
        Edit::EditPattern {
            pattern,
            items,
            axis,
            count,
            spacing_mm,
            angle_deg,
        } => {
            let id = dialog.open(pattern)?;
            if let Some(items) = items {
                dialog.copy(items)?;
            }
            dialog.lay_out(&Layout {
                axis: *axis,
                count: *count,
                spacing_mm: *spacing_mm,
                angle_deg: *angle_deg,
            })?;
            (id, None)
        }
        Edit::ChangePatternKind { pattern, kind: to } => {
            let id = dialog.open(pattern)?;
            let changes = (dialog.tool()).with_pattern_type(&dialog.dialog, kind(*to), built);
            dialog.edit(changes);
            (id, None)
        }
        Edit::FlipPattern { pattern } => {
            let id = dialog.open(pattern)?;
            let flipped = dialog.tool().flipped_pattern();
            if flipped.is_empty() {
                return Err(no_axis());
            }
            dialog.edit(flipped);
            (id, None)
        }
        Edit::RestoreCopies { pattern } => {
            let id = dialog.open(pattern)?;
            let tool = dialog.tool();
            let pattern = tool.pattern().ok_or(Error::Failed)?;
            let places = tool.restore_places(pattern, built);
            if places.is_empty() {
                return Err(problem(untranslated(
                    "The pattern leaves out no place that can be filled again.",
                )));
            }
            dialog.edit(places);
            (id, None)
        }
        Edit::RenamePattern { pattern, name } => {
            let id = dialog.found(pattern)?.id;
            (
                id,
                Some(dialog.tool().rename(view, ItemId::Pattern(id), name)),
            )
        }
        Edit::RemovePattern { pattern } => {
            let id = dialog.found(pattern)?.id;
            (
                id,
                Some(dialog.tool().remove(ItemId::Pattern(id), Some(built))),
            )
        }
        Edit::LeaveOutCopies { pattern, copies } => {
            let id = dialog.found(pattern)?.id;
            dialog.check_copies(id, copies)?;
            if emptied_pattern(copies, built).is_some() {
                return Err(problem(untranslated(
                    "These are all copies of the pattern. Remove the pattern instead.",
                )));
            }
            (id, Some(dialog.tool().leave_copies_out(copies, built)))
        }
        Edit::TakeOutCopy { pattern, copy } => {
            let id = dialog.found(pattern)?.id;
            dialog.check_copies(id, &[*copy])?;
            let own = dialog.tool().take_copy_out(*copy, built);
            (*copy, Some(own.writes))
        }
        Edit::BreakUpPattern { pattern } => {
            let id = dialog.found(pattern)?.id;
            if built.copies.iter().all(|copy| copy.pattern != id) {
                return Err(problem(untranslated(
                    "The pattern places no copies. Inspect its error first.",
                )));
            }
            (id, Some(dialog.tool().break_pattern_up(id, built).writes))
        }
        _ => return Ok(None),
    };
    // The keeping changes read a build with the draft, which the caller has.
    let writes = direct.unwrap_or_else(|| dialog.tool().accept(None));
    Ok(Some(PatternEdit {
        id,
        writes: persistent(writes),
        draft: dialog.session,
    }))
}

fn no_axis() -> Error {
    problem(untranslated(
        "A pattern that fills holes has no axis, count or spacing. Change its kind first.",
    ))
}

struct Patterns<'a> {
    assembly: &'a Assembly,
    built: &'a BuiltAssembly,
    session: AssemblySession,
    dialog: PatternDialog,
}

impl Patterns<'_> {
    const fn tool(&self) -> ItemTool<'_> {
        ItemTool::new(self.assembly, &self.session)
    }

    fn edit(&mut self, changes: Vec<Tx>) {
        super::edit(&mut self.session, self.assembly, self.built, changes);
    }

    fn found(&self, wanted: &Target) -> Result<&InstancePattern, Error> {
        let id = target(wanted)?;
        let mut found = self.assembly.patterns().iter().filter(|p| p.id == id);
        let pattern = found.next().ok_or(Error::Stale)?;
        if found.next().is_some() {
            return Err(Error::Invalid);
        }
        Ok(pattern)
    }

    /// The placements and patterns a command names, which are different ones.
    fn items(&self, items: &[Target]) -> Result<Vec<Uuid>, Error> {
        let mut found = Vec::new();
        for item in items {
            let id = target(item)?;
            let placed = self.assembly.instances().iter().filter(|i| i.id == id);
            if placed.count() + usize::from(self.assembly.pattern(id).is_some()) != 1 {
                return Err(super::no_placement(self.assembly, id));
            }
            if found.contains(&id) {
                return Err(input(untranslated(
                    "items names one placement or pattern twice.",
                )));
            }
            found.push(id);
        }
        Ok(found)
    }

    fn check_copies(&self, pattern: Uuid, copies: &[Uuid]) -> Result<(), Error> {
        let of_pattern = |id: &Uuid| {
            let mut placed = self.built.copies.iter();
            placed.any(|copy| copy.id == *id && copy.pattern == pattern)
        };
        if copies.iter().all(of_pattern) {
            return Ok(());
        }
        Err(problem(untranslated(
            "Choose copies this pattern places. Inspect the assembly for their IDs.",
        )))
    }

    fn open(&mut self, wanted: &Target) -> Result<Uuid, Error> {
        let pattern = self.found(wanted)?.clone();
        let id = pattern.id;
        let opened = ItemTool::open(DraftItem::Pattern(pattern), false, false);
        super::apply_session(&mut self.session, opened);
        Ok(id)
    }

    fn open_new(&mut self, pattern: InstancePattern) {
        let opened = ItemTool::open(DraftItem::Pattern(pattern), true, false);
        super::apply_session(&mut self.session, opened);
    }

    fn create(
        &mut self,
        id: Uuid,
        items: &[Target],
        ty: PatternType,
        layout: &Layout,
    ) -> Result<(), Error> {
        let items = self.items(items)?;
        let pattern = self.tool().new_pattern(&items, self.built);
        let mut pattern = pattern.ok_or(Error::Failed)?;
        pattern.id = id;
        self.open_new(pattern);
        let changes = self.tool().with_pattern_type(&self.dialog, ty, self.built);
        self.edit(changes);
        self.lay_out(layout)
    }

    fn fill(&mut self, id: Uuid, items: &[Target]) -> Result<(), Error> {
        let items = self.items(items)?;
        let filling = self.tool().fill_pattern(&items, self.built);
        let mut pattern = filling.ok_or_else(|| {
            problem(untranslated(
                "No joint holds one of these placements in a hole with other free holes like it.",
            ))
        })?;
        pattern.id = id;
        self.open_new(pattern);
        Ok(())
    }

    /// Copies exactly `items` from now on.
    fn copy(&mut self, items: &[Target]) -> Result<(), Error> {
        let items = self.items(items)?;
        let tool = self.tool();
        let now = &tool.pattern().ok_or(Error::Failed)?.parts;
        let gone = now.iter().filter(|part| !items.contains(part));
        let new = items.iter().filter(|part| !now.contains(part));
        let toggled: Vec<Uuid> = gone.chain(new).copied().collect();
        if toggled.is_empty() {
            return Ok(());
        }
        self.check_order(&items)?;
        let changes = tool.toggle_parts(&self.dialog, &toggled, self.built);
        self.edit(changes.map_err(refused)?);
        Ok(())
    }

    /// A pattern copies only patterns before it, and never itself.
    fn check_order(&self, items: &[Uuid]) -> Result<(), Error> {
        let place = |id| self.assembly.patterns().iter().position(|p| p.id == id);
        let own = self.tool().pattern().and_then(|p| place(p.id));
        if items
            .iter()
            .filter_map(|id| place(*id))
            .any(|at| own <= Some(at))
        {
            return Err(refused(PatternRefusal::LaterPattern));
        }
        Ok(())
    }

    fn lay_out(&mut self, layout: &Layout) -> Result<(), Error> {
        let tool = self.tool();
        let drafted = &tool.pattern().ok_or(Error::Failed)?.kind;
        let (fills, linear) = (
            matches!(drafted, InstancePatternKind::Holes { .. }),
            matches!(drafted, InstancePatternKind::Linear { .. }),
        );
        if fills && (layout.axis.is_some() || layout.count.is_some()) {
            return Err(no_axis());
        }
        if layout.spacing_mm.is_some() && !linear || layout.angle_deg.is_some() && (fills || linear)
        {
            return Err(problem(untranslated(
                "Only a linear pattern has a spacing and only a circular one an angle. Change its kind first.",
            )));
        }
        if let Some(axis) = layout.axis {
            let tool = self.tool();
            let changes = tool.with_pattern_axis(&self.dialog, world(axis), self.built);
            self.edit(changes.map_err(refused)?);
        }
        if let Some(count) = layout.count {
            self.check_count(count)?;
            self.number(Number::Count, f64::from(count));
        }
        if let Some(spacing) = layout.spacing_mm {
            self.number(Number::Spacing, spacing);
        }
        if let Some(angle) = layout.angle_deg {
            self.number(Number::Angle, angle);
        }
        Ok(())
    }

    fn check_count(&self, count: u32) -> Result<(), Error> {
        let most = self.tool().most_places(self.built).min(MAX_PATTERN_COUNT);
        if count <= most {
            return Ok(());
        }
        Err(problem(untranslated(
            "The pattern would make too many copies. Enter a smaller count or copy fewer parts.",
        )))
    }

    fn number(&mut self, number: Number, value: f64) {
        let typed = Expression::new(value.to_string(), Units::default());
        let mut dialog = Some(self.dialog.clone());
        let tool = ItemTool::new(self.assembly, &self.session);
        let changes = tool.with_pattern_number(&mut dialog, number, typed);
        self.dialog = dialog.unwrap_or_default();
        self.edit(changes);
    }
}
