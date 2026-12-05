# Sketch patterns: mirror, linear and circular copies inside a sketch

Scope: live mirror, linear and circular patterns of sketch curves: the saved
data, how copies take part in solving, copy identities and the references
built on them, the toolbar and dialog, and editing or deleting a pattern.

Builds on: sketch drafts and their undo checkpoints, the constraint glyphs and
selection rules (sketch.md), selection fields, `value_field` with expressions
and parameters, region references (`RegionRef`) and topological names.

Replaces: the "sketch patterns" entry of sketch.md's out of scope list. Feature
patterns (the `Pattern` step) are unchanged.

## Decision: copies are dependent solver points, not constrained free points

A pattern owns its copies. Each copy is a real sketch point, line, circle or
arc stored like drawn geometry, so profiles, picking, snapping, rendering,
constraints and dimensions treat it like any other curve. What differs is how
the solver sees it.

Chosen (SolveSpace's step and repeat works this way): a copy point is not a
solver variable. The solver computes it from its source point on every
residual evaluation: translated along a line, rotated about a point, or
mirrored across a line. A copy circle or arc shares the radius variable of its
source. Constraints on copies read the computed positions, so the numeric
Jacobian differentiates through the transform and a dimension on a copy drives
the source.

Rejected: copies as free points tied to their source by transform constraints
(Fusion and SolidWorks model mirror this way). Users would see the same
behavior, but:
- Every copy point adds two variables and two equations. The numeric Jacobian
  costs O(n²), `analyze` and `determined` decompose it, and the DOF line and
  the curve coloring run them whenever the sketch is drawn. A 5 x 5 grid of
  slots adds hundreds of variables.
- A copy arc's endpoints are already fixed by the transform, so its two
  radius equations repeat each other. `analyze` reports a fully constrained
  system with repeated equations as `Redundant`, which the dialog shows as
  "Over defined". Avoiding that needs per-kind exceptions.
- DOF stays correct only as long as the rank estimate is right. Dependent
  points add no variables and no equations, so DOF is exact by construction.

Rejected: copies computed after the solve. They could not be constrained or
dimensioned against, which the owner requires.

## 1. Data model (`modeling-module`)

`Sketch` gains `patterns: Vec<(Uuid, SketchPattern)>`.

```rust
pub struct SketchPattern {
    /// Drawn lines, circles and arcs to copy.
    pub sources: Vec<Uuid>,
    pub kind: PatternKind,
}

pub enum PatternKind {
    Mirror { axis: Uuid },
    Linear { first: PatternRow, second: Option<PatternRow> },
    Circular { center: Uuid, count: u32, angle: f64, spread: AngleSpread },
}

/// Copies along a line, the source counted as the first of `count`.
pub struct PatternRow { pub direction: Uuid, pub count: u32, pub spacing: f64 }

pub enum AngleSpread {
    /// `count` instances spread evenly over `angle`. At 360 degrees the last
    /// copy stops one step short of the source.
    Total,
    /// `angle` between neighboring instances.
    Step,
}
```

- `axis` and `direction` are any line of the sketch, including `X_AXIS`,
  `Y_AXIS` and projected edges. Copies run from the line's start toward its
  end, a negative `spacing` runs backward. `center` is any point, including
  `ORIGIN` and projected points. Sources may be drawn on projected points.
  Counts include the source, like the `Pattern` step. A negative `angle`
  turns clockwise.
- Copies are stored in `points` and `entities` (and `construction`) like
  drawn geometry, with positions the pattern derives.
- New changes: `SetPattern { id, pattern }` adds or replaces a pattern,
  `DeletePattern { id }` removes it. Undo names: "Mirror", "Linear pattern",
  "Circular pattern", "Del pattern".

One invariant, kept in `Sketch::apply_change` after every change: the stored
copies are exactly the ones the patterns generate from the sources present.
Reconciling, pattern by pattern:
1. Sources that no longer exist are dropped from `sources`. A pattern without
   sources, or whose axis, direction or center is gone, is removed.
2. Copies the pattern no longer generates are removed, with the constraints,
   dimension labels and expressions that reference them (the same cascade as
   `DeleteEntity`).
3. Missing copies are added. Every copy's position and radius is set from its
   source through the transform, and a copy is construction exactly when its
   source is.

Edits aimed at a copy (`DeletePoint`, `DeleteEntity`, `SetPointFixed`,
`SetConstruction`) are ignored, and Trim refuses copies. Deleting a pattern
deletes its copies, never its sources. A pattern makes at most 500 instances,
all directions together.

Copies are placed from their sources, so only structural changes (adding or
deleting curves, construction, patterns) reconcile in full. A `MovePoint` or
`SetCircleRadius` only re-places the copies of the patterns that copy or
measure from that point, solver results that become changes leave copies
out, and the walk writes a solve back at once and places the copies once,
also after it resolves projected edges and points.

Pattern values take expressions: `Input` gains
`SketchPattern { pattern: Uuid, value: PatternValue }` with `PatternValue`
`Count`, `Spacing`, `SecondCount`, `SecondSpacing` and `Angle`, using the
ranges and hints of the `Number` with the same name. Resolving one sets the
value and reconciles, so a parameter changing a count adds or removes copies
in the walk. `Step::solves_in_walk` includes live pattern inputs, and the
values the walk resolved follow into the stored sketch on the next edit, like
dimension values do.

## 2. Solving (`sketch-solver`, `sketch_solve`)

`System` gains dependent points:

```rust
pub fn add_translated_point(&mut self, base: PointHandle, along: (PointHandle, PointHandle), distance: f64) -> PointHandle;
pub fn add_rotated_point(&mut self, base: PointHandle, center: PointHandle, radians: f64) -> PointHandle;
pub fn add_mirrored_point(&mut self, base: PointHandle, axis: (PointHandle, PointHandle)) -> PointHandle;
```

`System::point` computes them from their inputs, which may be dependent
points themselves. They own no variable slots, so `solve`, `analyze` and
`determined` see only real variables. `Determination::point` reports a
dependent point as pinned when no remaining freedom of the variables moves
it.

`translate` in `sketch_solve` maps each copy point to a dependent point:
- Linear: instance `(i, j)` is the source translated `i * spacing` along the
  first direction, then `j * spacing` along the second (a dependent point of
  instance `(i, 0)`).
- Circular: instance `k` is the source rotated `k * step` about the center,
  `step` from `angle` and `spread`.
- Mirror: the source mirrored across the axis. A mirrored arc swaps its start
  and end, since mirroring reverses its counterclockwise direction.

Copy circles and arcs reuse their source's radius scalar and get no
`PointAtRadius` constraints of their own. `solve_sketch` still reports copy
positions and radii for previews, while the changes committed from a solve
leave copies out. The transforms live once in `sketch_solver::transform`,
shared by the solver and by placing copies outside a solve.

A pattern alone never over defines a sketch, since copies add no freedom and
remove none. Constraints on copies follow the existing rules: a contradicting
one is refused (sketch.md rule 16), a repeated one is not added (rule 17).
Editing a pattern so that constraints on its copies contradict shows the
conflict prompt and disables Accept.

## 3. Identities and references

A copy's id is derived, never random:
`copy_id(pattern, source, instance) = mix(pattern, source) XOR index`, where
`mix` is a fixed salted combination of both ids (the same idiom as
`projected_point_ids`) and `index` packs the instance, `i | j << 16` for linear
patterns, `k` for circular ones, `1` for a mirror. Copy points derive from
their source point ids the same way, so copies of curves that share a point
share the copied point, and a copied rectangle stays one closed loop.

Consequences:
- Instances that survive a count change, a value change or a source edit keep
  their ids. Region keys (`CurveFragmentKey { entity, .. }`), extrude names
  (`ExtrudeSide`, `ExtrudeCapEdge`, ...), projections and fillets built on
  them keep resolving.
- `RegionRef` gains `pattern: Option<PatternRegion>`, recorded at pick time
  against the sketch the walk built: the pattern a region is an instance of
  (every fragment of its boundary copies instance `k`, instance 0 being the
  sources), and whether the selection holds that region in every instance.
  A copy region whose curves are gone is reported missing and never repaired
  by probe or boundary overlap, whether the count dropped, the pattern was
  deleted or a curve left its sources. Without this, a removed slot's probe
  would land in the plate around it and the cut would take the whole plate.
  A region that only has copies among its holes (the plate) repairs as
  before.

Features following the count: a reference recorded as picked in every
instance selects that region in every current instance and skips instances
the pattern no longer makes (recognized by solving the XOR for each source),
so a cut through every slot follows when the count changes, also when a
parameter drives it. References to other removed copies stay missing (the
step shows its missing region error), which is the only reference that
breaks.

## 4. UI (`cadara`, `modeling-workspace`)

Toolbar: a `Pattern` group between Modify and Constrain with `Mirror`,
`Linear` and `Circular`.

```
┌ Linear pattern 1 ────────────────┐   ┌ Circular pattern 1 ──────────────┐
│ Pick the curves to copy.         │   │ Type  [Mirror|Linear|Circular]   │
│ Type  [Mirror|Linear|Circular]   │   │ Curves    [ 4 selected       ✕ ] │
│ Curves    [ nothing picked     ] │   │ Center    [ Origin           ✕ ] │
│ Direction [ X axis           ✕ ] │   │ Count     [ 6                  ] │
│ Count     [ 3                  ] │   │ Angle     [ 360 °              ] │
│ Spacing   [ 10 mm       ] [Flip] │   │ Spread    [Total|Step]           │
│ Second direction [ none        ] │   ├────────────────┬─────────────────┤
├────────────────┬─────────────────┤   │    Cancel      │     Accept      │
│    Cancel      │     Accept      │   └────────────────┴─────────────────┘
└────────────────┴─────────────────┘
```

- One dialog with a `Type` segment, like the `Pattern` step dialog. Each
  toolbar button opens it on its type, switching type keeps the curves. It
  takes the Sketch dialog's place while open and gives it back on Accept or
  Cancel. Opening it ends the drawing tool.
- Editing a stored pattern keeps its type, as in Fusion, since its copies
  derive from it: the dialog shows the type as text in place of the segment,
  and the toolbar buttons of the other types are greyed while it is open.
- Fields: `Curves` (sources), then per type `Mirror line`; `Direction`
  (default X axis), `Count` (3), `Spacing` (10 mm) with `Flip`, and an
  optional `Second direction` that adds `Count 2` and `Spacing 2` once picked;
  `Center` (default Origin), `Count` (6), `Angle` (360°) and `Spread`. Number
  fields take expressions and parameters like every other field.
- Picking follows the selection field rules: clicks go to the active field.
  Curves toggle, the line and center fields hold one pick. Invalid picks are
  ignored and the prompt blinks: copies and projected edges as curves (a
  notice saying to draw curves over a projected edge, and a click on a
  copy says so in a notice too), the pattern's own curves or any copy as
  line or center. A curve drawn on a projected edge takes a click on them,
  also in a region click (`Profile::tracing`), the projection a click
  beside it. A center click on a
  point of the pattern's own curves takes another point on the same spot
  instead, so a circle centered on a projected corner turns about the corner
  (`SketchPattern::center_pick`).
- `Curves` takes several curve sets (a slot and a hole, several circles),
  all copied by the same transform.
- A click inside a closed region of the sketch, away from its curves, also
  near the origin or an axis, picks the region while `Curves` is active
  (`SketchPattern::toggle_region`), like picking a profile in Fusion: it
  adds every curve bounding the region (its holes included) that the
  pattern may copy, a curve drawn on a projected edge in its place. Once
  the pattern copies each of them, the click removes
  them, except the curves of every other region the pattern copies whole,
  so in a rectangle split into A and B, picking A, B and A again keeps all
  of B, the shared middle line included. Which regions it copies whole is
  judged on the sketch without the copies of every pattern, so a copy
  crossing B changes nothing, and the click removes the curves of the
  whole region copies cut the clicked one from, also a click inside
  another pattern's copy. A region bounded by
  the same curves as the clicked one (two halves of a projected face split
  by one line) keeps none. Hovering a region highlights the
  curves bounding it, which is what a click adds, while a click that
  removes may keep some of them or take more, as above. A click that adds curves while projected edges
  no drawn curve covers bound the region too says in a notice how many
  projected edges it left out and to draw curves over them. A region bounded only by copies and
  projected edges shows no hover and is an invalid pick, and so is a click
  that changes nothing.
- Preselection: curves selected before pressing a button fill `Curves`, and
  the next field becomes active. For Mirror a selected construction line
  (the last one picked) fills `Mirror line` instead, and `Curves` stays
  active.
- Live preview: every field change replaces the dialog's previous preview
  step with a new one built from the sketch as the dialog found it, so copies
  appear and move as real geometry while typing, and a count passed on the
  way never deletes constraints or curves on the copies it would remove.
  A pick that changes a complete pattern frames the sketch like an opening
  dialog when the copies reach under a panel or out of the view, so a
  Circular pattern about a far Center shows its copies at once. The end
  of an Offset handle drag frames the same way, never the drag itself.
  Accept leaves one undo step. Cancel and Undo revert
  to the checkpoint, Esc stops the active field first and cancels next
  unless the dialog has changes.
  Accept is disabled until curves (and the mirror line) are picked, while a
  number is invalid, or while the pattern contradicts constraints on its
  copies.

In the sketch:
- A pattern is one glyph plate, not a list of generated constraints, since it
  is not in `constraints`. The plate sits beside its first source and shows
  under the glyph visibility rules: hovering a source or copy, or Show all
  constraints. Tooltip: "Linear pattern 1: 3 x 2 of Line 1, Line 2, Arc 1".
- Hovering the plate highlights sources and copies. Clicking selects the
  pattern and shows `Edit` and `✕` beside the plate, like a selected
  constraint shows `✕`. Delete removes it.
- Copies draw, pick, snap and take constraints like drawn curves. Dragging a
  copy moves its source through the solver. Delete and Construction skip
  copies, and the prompt says "Copies belong to Linear pattern 1. Edit or
  delete the pattern." Trim and Extend do nothing on a copy. A selection
  of copies of one pattern offers `Edit pattern` (`Edit offset` for an
  offset) in the suggestion bar, and neither Delete nor Construction. A
  selection of sources no other pattern copies offers it first too, and a
  double-click (Select tool) on a copy or such a source opens the dialog
  (`Sketch::pattern_owning`).
- The DOF line needs no change: copies add no freedom.

## Out of scope

- Suppressing single instances, and dissolving a pattern into plain geometry.
- Patterns of copies (nesting) and copies as sources. The derived ids would
  support it later by reconciling patterns in list order.
- Points alone, projected edges and the axes as sources.
- Pattern values as draggable on-canvas dimensions.
- Hole centers following a count: holes store positions, not references.

## Acceptance criteria

1. Rectangle and a slot (two lines, two arcs) on a plate rectangle. `msg
   spattern:linear`, picks the slot, `msg value:count=4`, `msg
   value:spacing=15`, accept: `dump` shows 3 copies, the DOF line is
   unchanged from before the pattern.
2. Extrude with Subtract, the four slot regions picked: four slots cut. Edit
   the sketch, set count 6: the cut has six slots. Set count 3: three slots,
   no error. Drag a source slot point: every slot moves.
3. Mirror a half profile across the Y axis, add a distance from a copy point
   to the origin: the source moves to match, the sketch can reach Fully
   defined.
4. Circular pattern of a circle about the origin, count 8, extruded as a cut:
   eight holes. A parameter `n` as the count, changed to 6 in the Parameters
   panel: six holes.
5. Delete the pattern: copies and the constraints on them go, sources stay.
   `msg undo` restores everything.
6. Saving and reopening keeps patterns and copy ids (`dump` before and after).
7. Two circles picked into one linear pattern of count 4: `dump` shows 6
   copies. A click inside a rectangle while Curves picks fills it with the
   rectangle's four lines, a second click empties it. A click inside a
   projected face with nothing drawn in it blinks the prompt and says to
   draw curves over its edges.
8. `msg editpat:<n>` on a circular pattern shows "Circular" without the Type
   segment, and `msg spattern:linear` leaves it circular.

## Decisions

Open for review:
1. Dependent points instead of transform constraints (top of this spec).
2. One dialog with a `Type` segment, matching the `Pattern` step, instead of
   three separate dialogs.
3. `AngleSpread::Total` below 360° puts the last copy at the end of the angle
   (Fusion), as the `Pattern` step now does.
4. Following counts through `RegionRef::pattern` (section 3). Dropping it
   keeps references to surviving copies working but needs new copies picked
   by hand, as in Fusion.
5. The second linear direction: it costs the solver nothing, the dialog two
   more fields. It can be cut without changing the format of the rest.
6. A region pick takes the curves of its holes too, since Fusion's profile
   pick selects every curve of the profile. Picking only the outer loop
   would need a second gesture for the holes.
