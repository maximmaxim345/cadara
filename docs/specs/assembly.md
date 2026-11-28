# Assembly: inserting parts, moving them, joints, grounding

Scope: assembly content inside a unified document (see projects.md): inserting
parts or documents from the same project, placing and moving them with a
manipulator, joints on geometry, grounding, how all of it shows in the Design
timeline and Parts panel, and the first-time experience.

Builds on: drafts (every insert and joint is a draft with Cancel/Accept, one
undo entry), the timeline rail and rows (design-panel.md), selection fields and
`value_field` (sketch.md), camera fit and standard views.

Replaces from the prototype (`g2.png`): the `Place part` pill list, the
per-instance `0 0 0 Apply` offset fields, the `Fix in place`, `x y z distance`,
`Fasten`, `Dist` controls, and the `Assembly` panel that replaces the Design
panel. Mates that only relate instance origins go away.

## Decision: Fusion-style joints, not SolidWorks-style mates

A joint connects one snap point on part A to one snap point on part B and names
the motion left between them (Fusion 360 joints, Onshape mate connectors and
mates work the same way).

Why:
- One joint fully defines a relationship. SolidWorks needs two or three mates
  (concentric + coincident + parallel) for the same hinge, and partially mated
  parts that drift are the top beginner confusion.
- One joint is one timeline row whose name says what it is ("Revolute 1:
  Shaft to Housing"). Mates produce rows that only make sense in groups.
- The motion type is explicit (Rigid, Revolute, Slider), so dragging a part
  behaves as the user declared. With mates, remaining freedom is implicit.
- Over- and under-definition are rarer and easier to explain: each joint
  removes a known set of freedoms.
- Professionals from Fusion and Onshape know it directly. SolidWorks users
  recognize the snap to face center and edge center from mate references.

Minimal professional set:

| Joint | Freedom left | Phase |
|---|---|---|
| Rigid | none (fastened, glued) | 1 |
| Revolute | rotate about the snap's Z axis | 1 |
| Slider | translate along the snap's Z axis | 1 |
| Cylindrical | rotate and translate along Z | 2 |
| Planar | translate in XY, rotate about Z | 2 |
| Ball | rotate about the snap point | 2 |

Grounding is a part state, not a joint. The prototype's `Fixed` becomes
Ground, `Fastened` becomes Rigid, and `Distance on an axis` becomes a Slider
with an offset (existing documents show converted rows).

## 1. Inserting

Two paths, same result: an `Insert` draft at the timeline cursor.

Path A, Insert dialog (toolbar Assemble > `Insert`, shortcut I):
1. A wide dialog opens that looks like the project page (projects.md): the
   breadcrumb of this project, folders as an inline tree, document rows with
   64x40 thumbnails and names, a `Filter documents` field. Users see the
   project exactly as they know it from the Projects tab.
2. The current document is shown greyed with the tooltip "A document can't be
   inserted into itself". Documents that already insert this one are greyed
   with "Crankshaft already uses this document".
3. Single click selects a row and shows a larger preview on the right side of
   the dialog. Double-click, Enter, or `Insert` places it (step 5). A
   document with several parts can be expanded to pick one part, or inserted
   whole.
4. Drag a row out of the dialog into the viewport: goes to Path B step 2.
5. Placing from the dialog: the part appears so its bounding box sits at the
   origin for the first insert, or right next to the existing parts (+X side,
   10 mm gap) for later ones, so parts never start inside each other.

Path B, drag and drop:
1. Source: a document row in the Insert dialog, or a document row in the
   `Parts` panel's `+ Insert` browser (see layout).
2. While dragging over the viewport, a translucent ghost of the part follows
   the cursor. Over a planar face of another part, the ghost's bounding-box
   bottom snaps onto that face at the cursor. Over empty space, it moves on the
   XY plane under the cursor.
3. Release places it. Esc during the drag cancels.

After placing (both paths): the Insert draft dialog opens with the manipulator
on the part, see section 2. `Accept` commits the insert as one undo entry,
`Cancel` removes it and leaves no history.

```
┌ Insert from 6 cylinder inline engine ─────────────────────────────┐
│ 6 cylinder inline engine / Parts            🔍 Filter documents   │
├──────────────────────────────────────────────┬────────────────────┤
│ ⌄ 📁 Parts                                    │                    │
│     ▣ Crankshaft                              │   (large preview)  │
│     ▣ Engine block        (selected)          │                    │
│   ▣ Engine assembly (greyed: this document)   │   Engine block     │
├───────────────────────────┬──────────────────┴────────────────────┤
│         Cancel            │                Insert                 │
└───────────────────────────┴───────────────────────────────────────┘
```

## 2. Placing and moving: the manipulator

Manipulator (viewport widget, Fusion Move/Copy, Onshape triad), at the part's
placement origin, oriented to world axes (a toggle switches to the part's own
axes in phase 2):
- three arrows (X red, Y green, Z blue, 60 px long on screen): drag translates
  along the axis in 1 mm steps, freely with Shift
- three quarter rings: drag rotates about that axis in 15 degree steps, freely
  with Shift
- center square: drag moves in the view plane in 1 mm steps, freely with
  Shift
- a value label rides next to the handle while dragging ("+24.5 mm", "90°")

Insert or Move dialog fields, updated live while dragging and editable:

```
┌ Insert Engine block ──────────────┐
│ Position  X [ 0 mm ] Y [ 0 mm ]   │
│           Z [ 0 mm ]              │
│ Rotation  X [ 0 ° ] Y [ 0 ° ]     │
│           Z [ 0 ° ]               │
├─────────────────┬─────────────────┤
│     Cancel      │     Accept      │
└─────────────────┴─────────────────┘
```

Moving a part later:
- Select a part (viewport click or Parts row), press M or context `Move`: a
  Move draft with the same manipulator and fields. Accept is one undo entry
  and edits the part's placement, it does not add a timeline row (the insert
  row holds the placement). See decision 1.
- Direct drag in the viewport: a plain drag on a part moves it along the
  motion it has left, see section 7.

## 3. Joints

Flow (tool first):
1. Assemble > `Joint` (J). The Joint dialog opens with two selection fields
   `Moving part snap` (active) and `Fixed to snap`, and motion type `Rigid`
   preselected.
2. Hover over any part: snap points appear for the geometry under the cursor
   as small hollow circles (Fusion joint origins): on a planar face its
   center, on a circular edge or cylindrical face the circle center, on a
   straight edge its midpoint and endpoints, on a vertex the vertex. The
   nearest snap point within 16 px is filled and a small triad preview shows
   the joint's Z axis (face normal or circle axis).
3. Click: the snap fills the first field, the second field becomes active.
4. Hover and click on a different part: fills the second field. The first
   part animates (250 ms) so both snaps coincide with Z axes opposed. This is
   the live preview (draft).
5. Pick the motion type (segmented `Rigid | Revolute | Slider`). Adjust
   `Offset` (mm, along Z), `Angle` (°, about Z), `Flip` (reverses Z).
6. The preview wiggles once on motion type change to show the freedom (Fusion
   plays the motion). Accept: one undo entry, a joint row in the timeline.

Flow (geometry first): select two snap-bearing entities (faces or edges) on two
different parts, press J: fields filled, preview shown, go to step 5.

Which part moves:
- The part of the first pick moves, unless it is grounded or already bound to
  ground through rigid joints, then the second part moves instead and a
  one-line note says "Housing is grounded, Shaft moves instead".
- Both parts grounded: Accept disabled, message "Both parts are grounded".

Rules:
- Picks on the same part for both fields: rejected, prompt "Pick a snap on
  another part".
- Clicking a filled field clears it and makes it active. Esc clears the active
  field, a second Esc cancels the draft unless it has changes.
- A joint that conflicts with existing joints (cannot be satisfied): the
  preview shows the parts where they would go in `DANGER` tint, Accept disabled,
  message names the conflicting joint.
- Editing a joint (double-click its row) reopens the dialog with both snaps
  filled, rolled back to that row.
- A snap whose geometry disappears after a source-part edit: the joint row goes
  to the error state with the tooltip "The face this joint used is gone", and
  editing it shows the empty field ready to repick.

```
┌ Joint ────────────────────────────┐
│ Moving part snap [ Shaft: circle ✕]│
│ Fixed to snap    [ Housing: hole ✕]│
│ Motion   [ Rigid | Revolute | Slider ]
│ Offset   [ 0 mm ]   Angle [ 0 ° ] │
│ [ Flip ]                          │
├─────────────────┬─────────────────┤
│     Cancel      │     Accept      │
└─────────────────┴─────────────────┘
```

## 4. Grounding

- The first part inserted into a document with no own parts is grounded
  automatically (SolidWorks and Onshape fix the first part, Fusion asks). A
  one-line toast says "Engine block is grounded, it won't move" with
  `Unground`.
- Own parts (modeled in this document) are always grounded, they have no
  placement to change. Joints can still move inserted parts to them.
- Toggle: context menu `Ground` / `Unground` on a Parts row or on a part in the
  viewport, or Assemble > `Ground` (G) with a part selected. One undo entry. No
  timeline row (Fusion keeps ground out of the timeline).
- Grounded parts show a pin glyph `⚲` in the Parts row before the eye.

## 5. Timeline and Parts panel presentation

Design timeline rows (same rail, states and actions as design-panel.md):
- `⊕ Engine block` insert row, secondary text `from Parts / Engine block` in
  `DISABLED_INK` on hover tooltip. Double-click edits placement (Move draft).
- `⟲ Revolute 1` joint row with glyph per type (Rigid `⊞`, Revolute `⟲`,
  Slider `⇆`). Hover highlights both snaps and both parts. Double-click edits.
- Default joint names: `<Type> N`. Rename as any row.
- Inserts and joints interleave with features. A sketch on a face of an
  inserted part is allowed after its insert row (in-context modeling, phase 3).
- Reorder rule: a joint cannot move above either of its insert rows.

Parts panel rows for inserts (projects.md unified documents): cube with link
badge, name `<Document> N` when inserted more than once ("Bolt 1", "Bolt 2"),
secondary text "from Bolt", pin when grounded, eye. Right side shows `●` in
`DANGER` when the part is involved in a failing joint.

Parts panel actions for inserted parts: `Rename` (this instance), `Move` (M),
`Ground`/`Unground`, `Open source document` (opens its tab), `Replace with...`
(phase 2), `Delete` (deletes the insert row and its joints after a confirm
listing them).

Selection in the viewport while no tool is armed: the first click on an
inserted part selects the whole part (highlight outline, Parts row selected).
A second click on the same part selects the face under the cursor. This is
Fusion's component-then-face behavior and fixes "just clicking parts is bad".

`+ Insert` browser: a small `+ Insert` link at the bottom of the Parts panel
opens a compact list of project documents with thumbnails inside the panel,
rows are drag sources for Path B. Collapses after a drop.

## 6. First-time user

- Empty document viewport shows an `empty_state` in the center: "Start with a
  sketch, or insert a part from this project" with `Sketch` and `Insert` pills.
  It disappears on the first step and never shows again for this document.
- Every dialog shows a prompt line for the current field ("Click a circle, face
  or edge on the part that should move").
- The first time `Joint` is used on this machine, the dialog shows one extra
  line: "A joint snaps two parts together and sets how they can move." with
  a dismiss `✕`.
- Parts that are not jointed and not grounded show a small dashed outline
  glyph in the Parts panel with tooltip "Free: not connected to anything",
  so the user sees what is still loose (SolidWorks `(-)` under-defined marker,
  shown gently).

## 7. Dragging parts

Like Fusion, a part drags along the motion its joints leave it, and the
drag edits the assembly in place. This replaces the Alt-drag of section 2
and decision 3 below, as `joint-alignment.md` section 6 decided.

When: no dialog is open (Insert, Move, Joint, Measure, Section, the
picker), no field picks and no menu or pick list shows. A left press on a
part that can move and a travel past the drag slop (4 px mouse, 10 px
finger) drag it. A press and release in place stays a click (part, then
face selection). A drag on empty space or on a part that can't move pans
as today. Right drag and Shift + left drag orbit, the middle button pans,
also on parts. A drag leaves the selection as it was.

What moves, from `BuiltAssembly::freedom` of the pressed part:

| Part | Drag |
|---|---|
| Revolute | turns about the joint axis |
| Slider | slides along the joint axis |
| Cylindrical | turns about and slides along the joint axis |
| Free (no joint, not grounded), or in a group with no grounded part | the whole group moves in the view plane |
| Grounded, Rigid on a grounded group, in a loop | nothing, the drag pans |

A joint's motion wins over the group: a Revolute part in a loose group
turns, the group's other parts drag the group.

- The grabbed point follows the cursor as closely as the motion allows:
  on its circle about the axis, its line along the axis, its cylinder, or
  the view plane through it. When the grabbed point sits on the axis, the
  cursor's angle about the axis on screen turns it.
- Chains: only the joint that placed the dragged part changes. Parts
  jointed onto it follow, the joints between it and ground stay. A part
  is draggable along its joint when exactly one joint placed it
  (`joint_moves` names it) and that joint leaves motion, whatever joints
  place other parts on it. A part placed by two joints or in a group with
  a loop doesn't move. Dragging a chain through several joints at once is after
  0.1.
- A free part or group moves its root instance's placement
  (`EditInstance { SetPlacement }`), translation only. A jointed part
  changes its joint's stored Angle and Offset (`Joint::dragged`, `SetAngle`
  and `SetOffset`), the same numbers its dialog shows.
- Snapping: the angle snaps to 15, 5 or 1 degree and the offset to the
  round step a draft's value handle takes (at most a fifth of the distance
  dragged and a tenth of the value, never finer than 4 px on screen, 8 px
  for a finger). Shift held during the drag drags
  freely. A free drag never snaps (Move gives exact numbers).
- Joints have no limits in 0.1: a Slider slides without end, a Revolute
  turns past full turns (the angle keeps its value, 400 degrees stays 400).
- While dragging, the session previews the part and what follows it, and
  nothing reaches the log. Release commits one undo step, named like the
  joint or instance edit. A drag that ends on the values it started from
  stores nothing.
- The view shows the joint axis as in the Joint dialog (dashed `ACCENT`
  line, turn arc, slide arrows) and a label beside the cursor with the
  stored value: "Angle 35°", "Offset 12 mm", both for a Cylindrical. A
  free drag shows "Moved 24.5 mm". Hovering a part that can be dragged
  outlines it as today.
- Esc during the drag, or a second finger, puts the part back and stores
  nothing. The second finger then pans and orbits as usual. Undo, or a
  dialog, field, menu or analysis opening during the drag, or a change
  that leaves the part another motion (Ground), cancels it the same way.
- Touch: one finger dragging on a part that can move moves it, on empty
  space or a held part it pans. A long press without travel still opens
  the pick list.
- `dump` logs the part drag (instance, the angle and offset it sets, or
  shift).

After 0.1: dragging through chains and loops with a solver pull (like
sketch point drags), joint limits, Planar and Ball, turning a free part by
drag, snapping a free drag onto faces, a reason shown when a held part
won't move.

## 8. Animating joints

Like Fusion's `Animate Joint` and `Animate Model`, a joint plays through
its motion so the user sees how the assembly moves. It stores nothing:
the play is a session preview, no undo step, and the parts go back to
their stored places when it stops. Phase: after 0.1.

Starting:
- A joint row's menu in the Joints panel has `Animate joint` and `Animate
  model` after Edit. `Animate joint` plays that joint, `Animate model` plays
  every joint that can move at once (Fusion's Animate Model).
- A joint can play when a drag can move along it: it is Revolute, Slider
  or Cylindrical and it is the one joint placing its part, outside a loop
  (`BuiltAssembly::freedom` of the part it moves names it). Otherwise the
  entry is greyed with the reason: "Rigid joints don't move" or "Held by
  other joints". `Animate model` is greyed with "No joint can move" when no
  joint can play. Both are greyed while a dialog is open, like Edit.
- The Joint dialog has an `Animate` toggle beside Flip (Fusion's play
  button in its Joint dialog). It plays the drafted joint with the values
  in the dialog, once both snaps are picked and the motion can play, and
  pressing it again stops. Greyed, its tip says why ("Pick both snaps
  first", or the row menu's reasons).
- Starting from the drawer (Compact, Phone) closes the drawer, so the view
  shows. Starting closes Measure, so clicks in the view don't measure
  while it plays.

What plays, from the stored Angle and Offset (or the dialog's):
- Revolute: turns a full turn every 4 s, the angle growing, without end.
  Joints have no limits yet, so there is never a range between limits.
- Slider: slides out along the joint axis by the moving part's length
  along the axis, back through the start the same distance the other way
  and back to the start, eased like a pendulum (a sine), 4 s per cycle. A
  part thinner than 10 mm along the axis slides 10 mm.
- Cylindrical: both at once.
- Parts jointed onto the moving part follow, as in a drag. With `Animate
  model` chains add up: a part on a turning arm turns with the arm and
  about its own joint.
- Speed and range are fixed (Fusion has no setting for Animate Joint
  either). The play follows the clock, not the frame rate.

While it plays:
- The suggestion bar names it ("Playing Revolute 1", "Playing all
  joints") with a `Stop` tile, also on Phone where the bar sits above the
  floating buttons. Parts don't drag in the view.
- Camera moves keep it playing: drags, orbit, pan, zoom, the view cube and
  the `View` menu. So does opening the drawer on Compact and Phone, which
  only covers the view.
- Everything else stops it: Esc, a click or tap in the view (which then
  does nothing else, like Fusion), `Stop`, any tool, shortcut, row action
  or menu, Undo and Redo, Measure and Section, leaving the tab, and a change
  of the joint from elsewhere (an edit in another tab, a deleted part).
  In the Joint dialog any edit of the draft, Accept and Cancel stop it.

Stored: nothing. The session holds the played joints
(`AssemblySession::animated`) for the build, like a part drag's preview.

Left out: joint limits and playing between them, Fusion's `Animate Joint
Relationships` (motion links), motion studies, a speed setting, recording
the play to a video.

Debug driver: `msg animate:<n>` plays the n-th joint, `msg animatemodel`
every joint, `msg janimate` toggles the Joint dialog's Animate, and `msg
stopanimation` stops. `dump` logs what plays with the angle and offset it
shows.

## icara mapping

Existing: `panel` (Insert, Move, Joint), `segment_button` (motion type),
`pill_button` (Flip, empty state actions), `collapsible_panel` (Parts),
`captioned_group` + `labeled_button` (Assemble group), `shield`, theme colors.

NEW (shared with other specs): `dialog_footer`, `value_field`,
`selection_field`, `prompt_line`, `tree_row`, `file_row`, `thumbnail`,
`context_menu`, `empty_state`, `tooltip`.

NEW (this spec):
- `document_picker`: the project tree plus preview used inside the Insert
  dialog, rows usable as drag sources (built in `cadara` from `file_row` and
  `search_field`, not in icara).
- `toast`: transient one-line message at the bottom center with one optional
  action, auto-hides after 5 s (not built yet).
- Viewport side (render and update nodes, not icara): manipulator arrows,
  rings and center handle, snap point markers and triad preview, insert ghost,
  error tint for conflicting joint previews.

## Phasing

Phase 1 (smallest version that feels right):
- Insert dialog with project tree, thumbnails, preview, self and cycle
  exclusion, smart initial placement.
- Manipulator with translate and rotate, Insert and Move drafts with fields.
- Joints Rigid, Revolute, Slider on face centers, circle centers and edge
  midpoints, with offset, angle, flip, conflict message.
- Ground (auto first, toggle), pin glyph.
- Timeline insert and joint rows, Parts panel link rows, component then face
  selection, first-time empty state.
- Conversion of existing Fixed, Fastened and Distance mates.

Phase 2: dragging parts (section 7), drag and drop from the `+ Insert` browser and the ghost snap onto
faces, Cylindrical, Planar and Ball joints, joint limits, local axes for the manipulator, `Replace with...`, free-part markers.

Phase 3: in-context modeling on inserted geometry, motion studies, contact
sets, exploded views, bill of materials.

Out of scope: inserting from other projects (Notes.md: assemblies only work
inside one project), flexible sub-assemblies, patterns of inserts.

## Acceptance criteria

New debug messages needed: `msg insert:<doc index>` (opens the dialog with
that row selected), `msg joint`, `msg jtype:<rigid|revolute|slider>`,
`msg ground`, `msg move`. Snap picks use `move`/`press`/`release` in the
viewport, `dump` must log snap under cursor, joint fields, and grounded parts.

1. In a project with two documents A and B, open A, `msg insert:0`, `shot`:
   the dialog shows the project's tree with thumbnails, and A itself is grey.
2. Insert B, Accept: the timeline gains one `B` insert row, the Parts panel
   shows `B` with a link badge and a pin, a toast about grounding is visible.
   `msg undo` removes both row and part.
3. Insert B a second time: it is placed next to the first (bounding boxes do
   not overlap, check via `dump`), and the rows read `B 1` and `B 2`.
4. `msg move` on B 2, drag the X arrow 100 px: the X field changes, Cancel
   restores the position.
5. `msg joint`, hover a circular edge of B 2: a filled snap marker at the
   circle center is visible. Click it, then a circular edge of B 1: B 2
   moves so the snaps coincide (`dump` positions).
6. `msg jtype:revolute`, Accept: the timeline shows `Revolute 1`, `dump`
   lists it with both snaps, and hovering the row highlights both parts.
7. A joint between two grounded parts: Accept is greyed and the message is
   visible.
8. Fresh empty document, `shot`: the empty state with `Sketch` and `Insert` is
   centered in the viewport. After adding a sketch it is gone.
9. First click on an inserted part selects the part (Parts row highlighted),
   the second click on it selects a face (`dump` selection kind).
10. No screenshot of an assembly document shows `Fix in place`, `Fasten`,
    `Dist`, or `0 0 0 Apply` controls.

## Decisions

The owner accepted every recommendation below on 2026-09-28.

1. Moving a free part: edit the insert's placement (no new row) or add a
   `Move` row to the timeline (Fusion captures positions as timeline steps)?
   Recommendation: edit the placement, so the timeline shows design intent,
   not every nudge.
2. Auto-ground the first insert? Recommendation: yes, only when the document
   has no own parts, with the toast offering `Unground`.
3. Should joint motion drags (spinning a revolute part) persist? Recommendation:
   no, session-only preview in phase 2, a saved "rest position" comes with
   joint limits later. (Replaced by section 7.)
4. Which part moves in a joint: first pick (Fusion) or second pick?
   Recommendation: first pick, as Fusion, with the grounded exception above.
