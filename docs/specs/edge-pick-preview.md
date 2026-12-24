# Fillet and Chamfer preview while picking edges

Status: built, ships in 0.1.

Input: a newcomer on a tablet picked four edges for a Fillet and saw
the model stay sharp, with no green or red preview and no knob, until the
dialog finished. Fusion shows the rounded result as soon as an edge is picked and keeps
picking on the original edges.

## What the user does and sees

- Fillet (or Chamfer) opened with nothing selected picks into its Edges
  field, as today. Each
  edge click adds the edge and the view shows the result right away: the
  rounded or cut body, with the removed material in red and added material
  (a concave edge) in green, and the knob with its value box on the edge
  under the largest rounded or cut face.
- A click on a picked edge removes it, and the preview follows. Picking and
  removing edges is one undo step each in the dialog's own history, as
  today.
- Edges pick on the body before the step, never on the preview: the
  rounded faces and their edges never hover or pick, and an edge the
  preview rounded away or covered stays where it was for hover and
  clicks.
- Hovered and picked edges draw at their place on the body before the
  step, over the preview, and faded where the preview or the body hides
  them (an edge under a concave fillet, a picked edge at the back), for as
  long as the dialog is open. Today a picked edge at the back stays
  hidden.
- Changing the radius or distance, typing it and dragging the knob
  keep the field picking and update the preview.
- Undo and Redo inside the dialog keep the preview on while the field
  picks. Today they turn it off.
- Editing a Fillet or Chamfer from the Design tree opens with its Edges
  field picking its stored edges, the preview on, like Fusion's edit
  dialog. Today it opens with the field idle so the preview shows.
- With edges selected before pressing Fillet or Chamfer, or after a drag
  on the selection knob, the dialog opens with the Edges field picking
  those edges and the preview on. Today it opens with the field idle.
- On such a dialog and on an edited one, the first Esc stops picking and a
  second Esc closes the unchanged dialog, as the Esc ladder does for every
  picking field. Today one Esc closes it, since the field is idle.

## Several radii in one Fillet

A Fillet opens with one radius and shows no sets. `Add another radius` under
its Radius adds a second set, like the edge sets of Fusion's Fillet.

- Every set has a heading ("Set 1", "Set 2"), its Edges, its Radius and
  `Remove`. A new set starts at the radius of the last one and picks right
  away. It scrolls into view, and a bottom sheet goes back to its short
  height so the part shows.
- While a set has no edges, Accept is greyed ("Pick the edges of set 2, or
  remove the set."), and so is `Add another radius`. `Remove` on set 1 turns
  set 2 into set 1 with its radius as typed. One set left shows no sets.
  Adding or removing a set is one undo step.
- One set picks at a time. Clicking or tabbing into the Radius of a set
  picks into its Edges, and the view shows the knob of that set alone.
- An edge has one radius. A pick moves it out of the set that held it, with
  the tangent edges that round along with it, and a second click drops it.
- Corners where sets meet blend into each other, since all sets build in
  one go.
- Each Radius takes parameters and expressions. The Parameters panel and
  errors call them "Set 2 radius".
- Chamfer has one distance, so its button is greyed while a Fillet has sets.

## A radius that changes along its edge

`Change along the edge` shows under the Radius of a set once it has edges, a
variable radius in Fusion and Onshape.

- It turns the Radius into Start radius and adds End radius, first with the
  same value. Typing goes to the End radius right away.
- The view shows the knob of the radius that takes typing, at the end of the
  edge where it holds. Clicking or tabbing into the other radius moves the
  knob to the other end.
- Between the ends the radius changes smoothly, slow at both ends and
  fastest halfway. It covers the whole chain of tangent edges the picked
  edge lies on, whichever of them is picked.
- The start stays at its end when an earlier step changes, and warns when
  that is not sure (`steps.md`).
- `Swap ends` moves the start to the other end and leaves the two values.
  `Use one radius` goes back to the Start radius. Each is one undo step.
- Picking another edge instead starts at one of its ends. Edges that form no
  single chain, and an edge that runs all the way around, keep one radius,
  and `Change along the edge` says why. An edge added later that breaks the
  chain fails the step with the same words.
- Both radii take parameters and expressions. With several sets they are
  called "Set 2 start radius" and "Set 2 end radius".
- Chamfer is greyed while a radius changes.
- There are no radii at points between the ends.

## What is stored

A Fillet's further sets are in `Fillet::more_sets`, each with an id, a radius
and edges, and the radius at the far end of a changing one in `end`
(`saved-format.md` section 11). The preview stores nothing new. The draft's `preview` flag (session data, also kept in
`draft.recovery`) now stays on while the Edges field picks. The edges are
stored as before, as references to the body before the step.

## How it works

- `PickField::hides_preview` (was `picks_model`) leaves out `Edges`, so
  activating the field, typing, undo and redo keep the preview on. It
  leaves out a Hole's Centers and References fields and a Sweep's Path the
  same way.
- The model cache keeps the body before an open draft
  (`ModelCache::before_draft_tracked`, `PersistentData::build_before_draft`),
  kept while the draft's place, the steps and the hidden parts stay, so a
  pick builds the preview again, but not the second model the picks use.
  For a new step at the end with nothing hidden that model is the part's
  built entry, whose mesh the view already holds, so opening the dialog
  builds nothing extra.
- Otherwise it builds like the shown model: on a build thread, on the web
  in the worker, never in the view. It starts once the preview build of
  the draft landed, so it resumes the walk that build kept and only
  restores the state before the draft. Until it and its mesh land, hover
  and clicks use the model on screen, and a click on a face or edge of the
  draft's step or a later one picks nothing and says the step can only use
  what the steps before it made.
- The build notice never names the step this build walks, and Stop drops
  it without leaving any step out, so it builds again once the preview
  build landed.
- Picks checked against the model (adding or editing a parameter, undo,
  a rollback) are checked against this body while the Edges field picks
  with the preview on, kept until it lands and then checked against it.
- The viewport meshes that body in the background while a Fillet,
  Chamfer, Hole or Sweep draft previews (`BeforeDraftNode`, `BeforeDraftMeshingNode`),
  and hover, clicks, box selection and the pick list of the edge field use
  its mesh once it was made from the current body. The edge highlights
  draw from it too.

## Fusion choices

- Picking stays on after each edge and the preview updates per pick.
- Picks land on the original edges, the preview's own edges never pick.
- Picked edges stay highlighted where they were.
- An edited fillet opens with its edge selection active.

## Our choices

- Hovered and picked edges also draw faded where the preview or the body
  hides them, so a picked edge under added material or at the back still
  shows. This holds for the whole dialog, also while the field is idle.

## Left out

- Shell's, Draft's, Delete face's, Offset face's and Thicken's faces, Hole's centers, Move's body, Combine's Target and Tools,
  Datum, Image, the End face of an extrude and an axis pick still turn the
  preview off while they pick.
  Their picks would land on faces the preview moved or removed, which needs
  the same base picking per tool.
- Hover still names only the edge under the cursor, without a preview of
  the result with that edge added (Fusion has none either).
- On a large part each pick replays the steps, runs the fillet in the
  kernel, works out the red and green volumes and meshes the result before
  the view updates, as a typed radius does today. With the preview off a
  pick only replayed the steps and built the fillet aside, so a pick now
  costs more, which matters most on a tablet and on the web.
