# Step dialogs: Esc, status block, undo and previews

Scope: what every dialog shares, in a Part and an Assembly: how Esc backs
out, the status block with its errors and warnings, why a fillet, chamfer,
revolve or shell fails, the Revolve extent, undo inside and outside a
draft and how a draft previews.
Typing into a dialog's numbers is in `ux-core.md` section 2.4.1, how
fields pick in `picking.md`, the Extrude dialog in `sketch.md` section 7.

## Esc

- Open menus, confirms, renames and the sketch's own dialogs take Esc
  first.
- Esc backs out one level per press: it closes an open pick list, then
  cancels a box being dragged, then puts back the number being typed into
  (its value box or dialog field), then cancels a handle drag (a drafted
  value returns to where the drag found it, a draft the drag opened
  closes), then cancels a point or curve drag, then ends a running Line
  chain, then ends the active tool, then Box select chosen for the next
  drag, then clears the selection, then stops the active pick field, then
  closes the open dialog.
- A draft with changes (a sketch, a step dialog, the sketch pattern
  dialog, a section or an Assembly draft) never closes on Esc, only Cancel
  discards it, and that Esc shows "Press Cancel to discard the changes" at
  the bottom.
- The Dimension tool armed without a selection stays armed after each
  dimension, like Fusion's: an Esc while one waits for its placement or
  value cancels that one, the next ends the tool.
- Opening Measure or Section ends the Design tree and Parameters
  selection, so Esc reaches them: an Esc drops Measure's picks, the next
  closes it.

## The status block

- Every dialog, the sketch and sketch pattern dialogs included, shows the
  step's errors, warnings and draft notice in one status block, above its
  inputs except in a step dialog and the Insert, Move and Joint dialogs.
- These show it above the footer (`icara::Dialog::hint`), in a sheet too,
  with the hint of a number whose text they don't take ("Depth: Enter a
  length other than 0, like 10 or 5 mm.", the field outlined in `DANGER`)
  and a Joint number a limit holds ("Angle: Held at the maximum, 110°."),
  followed by what the step still needs before Accept ("Pick the face to
  extrude up to.") or, while a Joint snap field picks, its prompt, so a
  line that appears after a press or a key in the dialog moves none of its
  rows. A floating step dialog keeps the place of a line that leaves until
  it closes or shows another step, so Looks right or a pick never moves
  its footer up under the pointer, and a Hole keeps its hint line while it
  has no hint.
- The sketch dialog (in a Phone chip's popover too), the sketch pattern,
  sketch Fillet and Chamfer and Polygon dialogs show the hints of their
  numbers above the footer too, the sketch dialog also its pick and tool
  prompts (a bottom sheet grows by that line), and its freedom line holds
  its place once it has a plane.
- A number reading an expression shows its value ("= 12 mm") left of its
  box where its label and the value fit beside it, else under the box on a
  line the field keeps while empty.
- An Extrude or Hole with All keeps a greyed Depth row reading "Through
  all" (a Hole its Tip rows too), a Hole with To face its End face field in
  the Depth row and its Tip rows greyed, so pressing an Extent button moves
  neither it nor the rows below. Leaving To face picks into the field the
  dialog opens with.
- An error that names a pick input offers Pick again, which activates that
  field, and so does the warning of a Fillet or Chamfer counting the picked
  smooth edges (`Shape::is_smooth_edge`), which stay as they are while the
  sharp ones build.
- Looks right accepts a pick repaired from its neighbors or its position,
  and that warning stays while a pick field turns the preview off. Each
  Looks right keeps the picks of its own warning.
- Hovering an error that names a picked edge ("Edge 2") draws that edge
  hovered, also over the field's picks (`ModelingViewportState::named`),
  until the pointer leaves the line, the line goes, the dialog closes, an
  undo or redo or the tab is left.
- The draft still builds while a pick field turns the preview off, so a
  step that fails says so too.
- A step never builds from a pick that may have changed, or from a failed
  input, without saying so: a wrong shape with no warning is the worst
  outcome, a warning with Pick again or an error is fine.
- A picked region found again by its point or its curves
  (`Profile::covered_by`) warns with Pick again and Looks right, which
  keeps the pick and its names and stores the regions it covers now, so
  the warning returns only when they change. One region with the stored
  outline, only cut at more points or keyed by another curve crossing
  where a piece starts (a line touching it), or bounded by every piece of
  a circle it held whole (a touching line deleted, a chord drawn inside a
  hole), builds without the warning (`docs/specs/naming.md` section 12).
- The sketch dialog folds its lost projections into one error whose Delete
  removes them and their constraints as one draft step, and those of a
  suppressed step into one line naming it, without Delete.
- A step reading a sketch with errors (its profile, path, sections or a
  line it turns about or moves along, `ModelingOperation::read_sketches`)
  warns, naming the sketch ("Sketch 3 has errors, so Extrude 4 may be
  wrong."), and one whose sketch failed names it in its error ("Sketch 3
  failed, so Extrude 4 can't build.").
- A Fillet or Chamfer that lost some of its edges rounds the rest and warns
  how many it lost, with Pick again, and fails only with none left.
- A sketch whose closed profile (curves joined end to end without a branch)
  crosses or touches itself warns "The profile crosses itself, check its
  dimensions." (`profile::chain_crosses_itself`).

## Why a step fails

- A fillet or chamfer on at most four chains of edges that does not build
  names why (`walk/edge_feature.rs`): a corner it can't end at, when
  picking the sharp edges meeting there builds, else a size that built in
  up to three tries below the one asked for, rounded down to two digits.
- It blames the face beside an edge only when the room that face leaves
  lies within 1.5 times of that size and, with several chains, that edge
  alone fails too, and names a face under 0.1 mm wide by its width. When
  that edge builds alone and the room is half the way to another picked
  edge across the face, it names both edges as meeting there. Else the
  text says what to try.
- A chain of tangent edges the kernel refuses from the picked edge builds
  once more from another of its edges.
- A handle drag skips that retry and the diagnosis until its release, and
  the diagnosis starts no trial build 1 s after the failure
  (`DIAGNOSIS_TIME`).
- A revolve whose profile crosses its axis is refused.
- A shell hollows only the solid holding the opened faces and fails when
  the result has no volume, inward is not smaller, or the kernel's checks
  find it invalid. Those checks run last since they can crash on a solid
  without volume.

## Revolve extent

- The Revolve dialog reads Profiles, Axis with its origin axes and Flip,
  Extent, Angle, Second angle and Operation.
- Extent is One side, Symmetric or Two sides, like Fusion's: One side
  turns the profile the whole Angle one way, Symmetric half the Angle each
  way from the sketch plane, Two sides the Angle one way and the Second
  angle the other way. The axis's Flip turns both the other way.
- Second angle takes a value only with Two sides. With One side and
  Symmetric its row stays in place, greyed, reading "One side" or "Half
  each way", so pressing an Extent button moves no row, like Extrude's All.
- Angle takes 360° at most, and a negative Angle turns the other way.
  With Two sides Angle and Second angle turn the same way (both negative
  or both positive, a Second angle of 0 goes with either) and add up to
  360° at most. A value past that is refused with its hint, like an Angle
  past 360° ("Angle: Enter angles adding up to 360 at most, like 90 and 90
  deg.", "Second angle: Enter angles turning the same way, like 90 and 30
  deg."), and a handle drag stops exactly there, knob and value box
  included.
- Expressions are checked as a pair once both have their values, so
  Angle `350 deg - p` with Second angle `p` builds for every `p` from 10°
  to 340°. A pair a parameter pushes past the limits fails the step with
  that hint, naming the later of the two inputs that reads an expression.
- Symmetric keeps the Angle, so the revolve keeps its size. Two sides
  keeps the Angle and sets the Second angle to the Angle, or to what the
  Angle leaves of a full turn when that is less.
- A full turn builds the same ring with every extent.
- The drag handle is a knob at the end of an arc from the profile. With
  Symmetric the arc runs half the Angle each way, and dragging its knob
  turns both ends. With Two sides the Second angle's knob turns the other
  way while that number takes typing (Tab moves typing to it).
- A Revolve saved before the extent existed reads as One side.

## Undo

- Undo inside a draft steps the draft's own history, Accept (Finish for a
  sketch) makes the whole draft one undo step.
- The history group is labeled `Document` in model mode and in an
  Assembly, with Export (in an Assembly only while no dialog is open), and
  `Sketch` with the sketch's own history in sketch mode.
  `History::undo_name` and `redo_name` name what the tips of Undo and Redo
  reach, and the tips read plain while a draft is open.
- Outside a draft the tips of Undo and Redo name the step or change they
  reach ("Undo Extrude 1 (Cmd+Z)", a rename of a step, part, parameter,
  joint or the document "Undo renaming to Bracket", a deleted step "Undo
  deleting Extrude 1", a step moved in the Design tree "Undo moving
  Fillet 1", a suppressed step "Undo suppressing Extrude 1", in an
  Assembly "Undo inserting Leg 2", "Undo moving Leg 2", "Undo grounding
  Leg 2", "Undo turning Revolute 1", "Undo moving Leg to its own
  document" and "Undo deleting Leg 2", the name of a deleted part or joint
  kept from its delete in this run of the app,
  `Project::history_changes_in`).
- An undo in the middle of a line chain moves the chain's end back to the
  last of its points left, else restarts the chain
  (`ToolState::forget_missing`).
- A sketch with nothing of its own to undo greys out Undo, and Ctrl+Z only
  shows a notice.

## Previews

- A previewed draft draws what it adds green and what it removes red, both
  translucent.
- Extrude, Revolve, Sweep, Loft, Pattern and Hole record their tool, every
  other step (Fillet, Chamfer, Shell, Move) records the difference of the
  body before and after it, and when those volumes don't add up its faces
  are tinted instead.
- The removed volume and its edges also draw faded where the model hides
  them, so a pocket's depth shows from outside.
- While a handle drags, the faces are tinted and the difference shows on
  release.
- The walk also records where the drag handle on the step's first number
  sits (`ToolPreview::handle`).
- The Parts panel lists the parts the previewed step makes, also while
  editing a step, unless it adds more than once like a pattern's copies.
- Fillet and Chamfer keep their preview on while their Edges field picks
  (`edge-pick-preview.md`).

## Pattern and Fillet specifics

- Pattern copies features or whole bodies (the dialog's Objects switch).
  Bodies are picked by any of their faces or their row in the Parts panel,
  and a picked body highlights whole. A body row selected before pressing
  Pattern opens it on that body. Copied bodies fuse into the model unless
  New body is on. Switching the pattern type keeps the Features or Bodies
  field picking.
- New fillets and chamfers start with an empty edge list and stay inert
  until edges are picked.
