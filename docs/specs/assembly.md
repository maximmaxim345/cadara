# Assembly: inserting parts, moving them, joints, grounding

Scope: the content of an Assembly document (`document-kinds.md`): inserting
parts and documents of the same project, placing and moving them with a
manipulator, joints on geometry, grounding, exploded views (section 12),
patterns of placed parts (section 13), the parts inside a placed Assembly
(section 16), how all of it shows in the Parts and Joints panels, and the
first-time experience.

Builds on: drafts (every insert and joint is a draft with Cancel/Accept, one
undo entry), panel rows (design-panel.md), selection fields and
`value_field` (sketch.md), camera fit and standard views.

## Decision: Fusion-style joints, not SolidWorks-style mates

A joint connects one snap point on part A to one snap point on part B and names
the motion left between them (Fusion 360 joints, Onshape mate connectors and
mates work the same way).

Why:
- One joint fully defines a relationship. SolidWorks needs two or three mates
  (concentric + coincident + parallel) for the same hinge, and partially mated
  parts that drift are the top beginner confusion.
- One joint is one row whose name says what it is ("Revolute 1").
  Mates produce rows that only make sense in groups.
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
| Planar | translate across the joint axis, rotate about it | 2 |
| Ball | rotate every way about the snap point | 2 |

Grounding is a part state, not a joint. The prototype's `Fixed` becomes
Ground, `Fastened` becomes Rigid, and `Distance on an axis` becomes a Slider
with an offset.

## 1. Inserting

Two paths, same result: an `Insert` draft.

Path A, Insert dialog (toolbar Assemble > `Insert`, shortcut I, `+ Insert`
under the Parts panel's rows):
1. A wide dialog opens with a `Filter documents` field over a tree like the
   Projects page's (projects.md): the project's folders, and its Part and
   Assembly documents with 64x40 thumbnails and names, in its order. The
   assembly's own parts come first, under "In this assembly", with the
   project's name heading the documents. The caret starts in the filter, so
   typing after I narrows the list and starts no tool. On a touch screen it
   waits for a tap, so no keyboard covers the list.
2. The open assembly is greyed with the tooltip "An assembly can't be placed
   in itself". Assemblies that already place it are greyed
   with "Crankshaft already uses this assembly". Both come last in their
   folder.
3. Single click selects a row and shows a larger preview on the right side of
   the dialog, except on Compact and Phone, where the dialog takes the
   window's width and the list all of it. In a short window the list gives
   up height so `Insert` stays on screen, and on a phone held sideways the
   title and `From file…` share the line of the filter, so that a row still
   shows above the keyboard. When the filter leaves one document
   that can be placed, that one is selected. Double-click, Enter, or `Insert`
   places it (step 4). With the keyboard Tab leads into the list, Up and Down
   select, Right and Left open and close a folder and Enter places the row. A
   document is placed whole, with all its bodies.
4. Placing from the dialog: the part appears so its bounding box sits at the
   origin for the first insert, or right next to the existing parts (+X side,
   10 mm gap) for later ones, so parts never start inside each other. A part
   whose model still builds takes that place once it is built, also after
   `Accept` and still as one undo step. It stays where it is once the user
   moved it, typed a position, joined it or changed anything else.
5. `From file…` under the list, or beside the filter, imports a STEP or STL file and places it in one step
   (`attachments-and-step-import.md`, Part 3).

Path B, drag and drop: a row of the Projects page dropped on the Assembly's
tab or view, section 8.

After placing (both paths): the Insert draft dialog opens with the manipulator
on the part, see section 2. `Accept` commits the insert as one undo entry,
`Cancel` removes it and leaves no history. Undo right after it opens the
draft again (`steps.md`, Undo).

Before adding a placement, `Accept` checks again that the source can be
placed. If another tab has placed this assembly in the source or the source
was deleted, the dialog stays open and says why. The same check applies
when an edit would add a deleted placement back.

```
┌ Insert ───────────────────────────────────────────────────────────┐
│ 6 cylinder inline engine                    🔍 Filter documents   │
│ ⌄ 📁 Parts                                                         │
│     ▣ Crankshaft                                 (large preview)  │
│     ▣ Engine block        (selected)                              │
│   ▣ Engine assembly (greyed: this document)        Engine block   │
│ ( From file… )                                                    │
├───────────────────────────┬───────────────────────────────────────┤
│         Cancel            │                Insert                 │
└───────────────────────────┴───────────────────────────────────────┘
```

## 2. Placing and moving: the manipulator

Manipulator (viewport widget, Fusion Move/Copy, Onshape triad), at the middle
of the part's box, oriented to world axes (a toggle switches to the part's own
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
┌ Move Engine block ────────────────┐
│ From Engine block                 │
│ X                        [ 0 mm ] │
│ Y                        [ 0 mm ] │
│ Z                        [ 0 mm ] │
│ Rotate X                 [ 0 °  ] │
│ Rotate Y                 [ 0 °  ] │
│ Rotate Z                 [ 0 °  ] │
│ [ Grounded ]                      │
├─────────────────┬─────────────────┤
│     Cancel      │     Accept      │
└─────────────────┴─────────────────┘
```

The Insert dialog keeps the six numbers behind a `Position` line, closed at
first, since a new part is mostly pulled into place or joined. A click on the
line opens them. While they are closed a typed number goes to the first of the
part's sizes below, or nowhere without one. Move shows them at once.

Moving a part later:
- Select a part (viewport click or Parts row), press M or `Move` in its row's menu: a
  Move draft with the same manipulator and fields. Accept is one undo entry
  and edits the part's placement. See decision 1.
- Direct drag in the viewport: a plain drag on a part moves it along the
  motion it has left, see section 7.

Handles on a selected part:
- A selected part shows its handles without a dialog, while no dialog, field, menu, Measure or Section is open.
- A free part shows the manipulator of the Move draft, at the same place, the middle of the part's box. Its rings and typed Rotate values turn the part about that point, also in the Move and Insert drafts. The first travel of a handle opens the Move draft with the drag's value as its opening state, and the dialog stays open after the release.
- Manipulator drags snap their travel (1 mm, 0.05 in where the Assembly shows inches, and 15 degrees), so a drag released back at the stored placement drops the draft and keeps the selection, like the Part's selection handles. Esc or a second finger during the drag closes the draft it opened and selects the part again, else puts the part back where the drag found it.
- A part placed by a joint, or fixed by Rigid joints to such a part, shows only what the joint leaves free (`viewport/joint_handle.rs`): an `ACCENT` turn arc with a knob about the joint axis for a Revolute and a Planar, the same about the part's own axis for a Ball, an arrow along it for a Slider, both for a Cylindrical. A drag on one stores only its Angle or Offset as in section 7, as one undo step, and nothing under a hovered or dragged handle hovers.
- A grounded part and a part held by its joints show no handles and a lock mark, whose tip names what holds the part (`AssemblyWorkspace::move_blocker`), and a part whose group a drag moves shows none.
- While a drag that started on such a part pans the view, that part shows its lock mark, selected or not and without its tip, and stops drawing hovered (`Tools::held_press`). The mark goes with the release.
- At touch density these handles, the lock mark and the manipulator (`Manipulator::touch_sized`) draw one and a half times as large and take fingers within 22 px of their lines.
- `Move` is a tool in the Assemble group and the tool gallery, after `Motion link`, offered only while the part is free (`BuiltAssembly::freedom`). Otherwise it is greyed and its tip names what holds the part (the joint, the grounding, or a part that has no body or doesn't build), which M on such a part shows as a notice. While the assembly builds, a part the last model lacks, or one nothing holds any more, says "The model is building" and shows no lock mark.
- A Parts row reads `free` for a part no joint or grounding holds.

## 3. Joints

Flow (tool first):
1. Assemble > `Joint` (J). The Joint dialog opens with two selection fields
   `Snap 1` (active) and `Snap 2`, and motion type `Rigid`
   preselected.
2. Hover over any part: the face under the cursor is tinted and its snap
   points appear as small hollow circles (Fusion joint origins): on a planar
   face its center, its straight edges' midpoints and endpoints and its
   circular edges' centers, on a cylindrical or conical face its rims'
   centers and the middle of its axis, on another curved face (a sphere, a
   torus, a fillet) its edges' snaps. Off the model, an edge within 12 px
   gives the hover to the face the view shows just across it, else, untinted,
   to the face along it that faces the camera most, so a face seen at a
   grazing angle still offers its snaps. On a planar face the nearest snap
   point within 16 px is filled, else its center. On a cylinder or cone the
   center of the rim whose edge lies nearest the cursor is filled while the
   cursor is within 16 px of that edge or in the third of the face next to
   it, else the axis middle, like Fusion. On another curved face the nearest
   snap point is filled. A small triad preview shows the joint's Z axis (face
   normal or circle axis).
3. Click: the snap fills the first field, the second field becomes active.
   The parts hold still while a snap field picks.
4. Hover and click on a different part: fills the second field. While it
   picks, the part of the first snap neither hovers nor takes the click when
   the assembly shows another part. The first
   part moves so both snaps coincide with Z axes opposed. This is
   the live preview (draft).
5. Pick the motion type (`Rigid | Revolute | Slider` and, below it,
   `Cylindrical | Planar | Ball`) and, where Snap 2's own axis isn't the one
   meant, the `Axis` (`X`, `Y` or `Z`). Adjust
   `Offset` (mm, along the axis), `Angle` (°, about it), `Limits` (section 9),
   `Flip` (reverses it).
   Planar adds an offset along each of the two other axes, Ball `Tilt` and
   `Direction`.
6. Accept: one undo entry, a joint row in the Joints panel.

Flow (geometry first): select two snap-bearing entities (faces or edges) on two
different parts, press J: fields filled, preview shown, go to step 5.

Which part moves:
- The part of the first pick moves, unless it is grounded or already bound to
  ground through rigid joints, then the second part moves instead. The chip of
  the part that moves says "moves".
- Both parts grounded: Accept disabled, message "Both parts are grounded, so
  the joint can't move either." with `Unground`, which ungrounds the first part
  as an undo step of its own.

Rules:
- Picks on the same part for both fields: the click is refused with the
  notice "Both snaps would be on Leaf. Pick this one on another part.", also
  when the assembly shows only that part. Two instances of one document are
  different parts.
- An edge or vertex snap names the face it sits on, and `Use the other
  face` puts it on the other face along its edge. An edge picked from the
  front face of the usual view takes the front face.
- Clicking a filled field makes it active and keeps its snap until a new
  pick replaces it, its ✕ clears it. Esc ends the active field's picking
  and keeps its snap, a second Esc cancels the draft unless it has
  changes.
- A joint that conflicts with existing joints (cannot be satisfied): the parts
  stay where the other joints hold them and the part the joint moves shows
  where the joint alone would put it, a translucent ghost in `DANGER` tint,
  Accept disabled, message names the joints it conflicts with ("This joint
  conflicts with Rigid 1 and Rigid 3. Edit or delete one of them."), more
  than three as "Rigid 1, Rigid 2 and 3 more". It can't hold with those
  together, and would without any one of them
  (`crates/assembly-module/src/together.rs`). In a loop of more than 30
  joints it names only the last one that holds its part. While a field
  picks, the ghost leaves with the preview, and the message, in place of the
  field's prompt, and the disabled Accept stay until a pick changes the
  joint, also while editing a stored joint that fails.
- A joint that turns or slides and would close its loop with its snaps
  elsewhere says that instead, since no other joint is wrong: "The snaps of
  this joint stay 5 mm apart along its axis. Set its offset to -5 mm, or
  pick another snap.", or "This joint holds only the other way round. Flip it,
  or pick another snap." Bars joined from above do that when the last snap is a
  bar's thickness too high.
- In an assembly saved before its joints were solved together, a joint
  closing a loop of some 400 loose parts or more fails with "This
  joint closes a loop of too many parts to solve. Build some of them as an
  assembly of their own." instead of being solved, and so does one whose
  parts have not met after about a minute of work, counted in
  multiplications so every device stops at the same place
  (`joint_solver::MAX_WORK`).
- The joint that comes last in the list and can't hold with those before it
  is the one that fails. While a joint is open in its dialog it counts as
  the last, so an edit fails the joint being edited, not the one it breaks.
  A cap fastened to a copy stays on it when a new joint would pull it
  away without moving the pattern. The new joint fails and blocks Accept.
- Accept of a joint or a move and the drop of a dragged part also store, in
  the same undo step, where the parts go that they take along
  (`crates/assembly-module/src/kept.rs`), so a joint that fails later leaves
  its part there. A placement with an expression stays as it is, and Accept
  stores nothing while the view still shows an older build.
- Editing a joint (double-click its row) reopens the dialog with both snaps
  filled. A snap whose edge, face or corner is gone from its part is empty,
  the next click picks it, and the dialog says what was lost until then. Its
  Angle and Offset are those at which
  the joint stands, which a loop may have changed since they were stored, so
  opening the dialog moves nothing. Accept stores them.
- A joint between parts other joints already hold closes a loop: the motion
  it leaves free follows those joints, so `Angle` of a turning joint and
  `Offset` of a sliding one, or the two offsets across the axis of a Planar
  one, or the `Tilt` and `Direction` of a Ball, are greyed, their tooltip
  saying the other joints set them (`AssemblyWorkspace::idle_reason`), and
  typing and Tab skip them. They show the values the other joints give.
- Closing a loop moves its joints as little as it needs to, and they stay
  within their limits. The joint being edited keeps its Angle and Offset,
  and so does a number with an expression, unless the loop closes only when
  they move too. The numbers of a Planar joint or a Ball hold one by one:
  an expression on one leaves the others to the loop. Only the Direction of
  a Ball holds its whole turn. Accept stores the numbers the loop gave each
  of its joints, so the next build has nothing to solve.
- A loop never folds over to its mirrored way of closing. The parts go to an
  edited number in small steps, like in a drag (section 7), and only bars
  that stood in one line may fold to either side. An Angle with limits goes
  the way that stays within them. One without goes the shorter way round, or
  the longer one where that is stopped, unless another joint would end beyond
  its limit.
- A number the other joints can't follow all the way moves the
  parts as near to it as they go, and the dialog says "Angle: Held at 151.8°
  by the other joints." Accept then stores the value they reached. A number
  with an expression keeps the expression, and the joint's row in the Joints
  panel shows the warning badge with "Angle is 84.2°, held at 94.4° by the
  other joints." as its tooltip. The same badge says "Angle is 84.2°, held at
  the maximum, 60°." where a limit of the joint itself stops it (section 9).
- Where the joints agree, the order they were made in doesn't change where
  the parts go.
- A loop that closes for the first time has no side to keep yet. Its parts go
  from where they lie the nearest way to each other, in small steps that never
  pass a place where its bars stand in one line, and a full turn is added or
  taken off where only that meets the limits of an Angle. A bar that points
  straight away from where it goes may turn either way round.
- A loop that closes only beyond a limit fails with the joints whose limits
  stop it: "This joint can't hold within the limits of Revolute 2. Change
  them or delete this joint.", or "within its own limits".
- An assembly with a joint made before the app solved joints together closes
  its loops as it did then, so its parts stay where they were: limits don't
  count, a conflict names one joint, and Accept and a drag store only the
  joints and parts they set. A new joint does the same when such a joint is
  there as it is accepted. The menu of each joint row has `Solve joints
  together` while that is so, greyed until the build has landed. It moves
  all joints over in one undo step and stores where the parts stand, so a
  part moves only where a limit counts now that didn't before.
- The rows under the snaps keep their place while the dialog shows the
  joint: a snap cleared or picked again with a shorter chip text, or an
  edge snap's "On" line that leaves, leaves its space empty until the
  dialog closes or shows another joint. A snap chip keeps to one line, a
  text too long for it cuts the part's name and keeps its number and the
  snap.
- A new joint is named after its type ("Revolute 1"), and a joint the user
  never renamed takes the new type's name when its type changes, also
  while editing it.
- A new second snap sets the axis to Y for edge and vertex snaps, Z
  otherwise, unless the axis was chosen. Switching the axis carries the
  offset over to the new axis. Undo after Cancel keeps the chosen axis
  and Flip even when the user picks a snap again.
- A Planar joint slides a part in a plane, like Fusion's and Onshape's. The
  joint axis is the plane's normal. `Offset` is the gap along it, which
  every drag keeps, and two more fields hold the offsets along the other two
  axes of Snap 2, named after them: `X offset` and `Y offset` for the axis
  Z. `Angle` turns the part about the normal. Switching the axis carries
  all three offsets over, the two in the plane in their order. Another
  motion shows no fields for those two, so switching to one sets them to 0
  in the same step.
- A Ball joint holds a part at a point, where it turns every way. Three
  fields place it: `Tilt`, how far the part's axis leaves the joint axis,
  from 0° to 180°, `Direction`, which way about the joint axis it leans, and
  `Angle`, the part's turn about its own axis. Direction 0° leans toward the
  next axis of Snap 2 in the order X, Y, Z, X, and 90° toward the one after it
  (`JointAxis::ball_frame`), which the field's tooltip says for the axis:

  | Axis | Direction 0° | Direction 90° |
  | --- | --- | --- |
  | X | +Y | +Z |
  | Y | +Z | +X |
  | Z | +X | +Y |

  `Offset` moves the point along the joint axis, where its arrow
  stays however the part tilts, and no drag of the part changes it. One angle off the axis is how Onshape limits a Ball, where
  Fusion takes pitch, yaw and roll. A Tilt outside 0° to 180° is refused
  ("Enter an angle from 0° to 180°."), as the Direction says the way.
  Another motion shows no fields for Tilt and Direction, so switching to
  one sets them to 0 in the same step.
- The numbers of a Ball place the part the same in every build: the turn by
  the Angle about the joint axis first, then the tilt (`BallTurn::rotation`). Upright is no
  special place, the Angle goes on through it. Upside down the Angle and the
  Direction may jump, the part doesn't.
- The axis line goes through Snap 2 moved by the joint's offset, in the
  dialog and on a Joints row hover. A tap on the row shows it too, until the
  joint is no longer selected or a dialog opens. The chip of the part the
  build moves says "moves", and that part is outlined in `ACCENT`.
- A value box beside the Offset arrow's tip (`crates/assembly-workspace/src/offset_box.rs`,
  `AssemblyWorkspace::offset_handle`) reads the Offset with its sign, live
  while the arrow drags, as the dialog's Offset field does, and takes
  typing like a step's value box: a click opens it, a digit typed while
  Offset takes typing types into it, Enter or a press outside keeps the
  value, Esc puts it back. A drag of the arrow replaces what the Offset
  field holds typed, also text it refuses. It keeps clear of the
  panels framing counts and the floating buttons (`view_frame::box_covers`),
  on the arrow's other side or the nearest clear spot, and takes the
  arrow's side clear of the moved part when one is.
- The Insert, Move and Joint dialogs' first number takes typing as they
  open, like a step dialog's. Tab in a number keeps the value and moves
  typing to the next number (outlined in `ACCENT`), and a digit or a letter
  types into that number, like in a step's dialog (`ux-core.md` 2.4.1). Enter keeps a typed
  value with the dialog open, Enter with nothing typed accepts it.
- Typing stays with the number the user last typed into, clicked or set
  with its handle: after Enter in it, a digit typed outside fields replaces
  its value, until Tab, a click into another number or a drag of another
  handle moves typing. The fields of a part's parameters in the Insert and
  Parameters dialogs take typing the same way, and Tab in one moves to the
  next, after the last to the dialog's first number.
- A typed Rotate value also moves the part's position, since the part turns
  about its middle. X, Y and Z show the new position in place of what was
  typed into them, and one Undo takes back the turn and the move together.
- Text a number of the Insert, Move or Joint dialog refuses, typed into
  its field or the Offset box, moves the part back to the value the number
  held before the typing, and Esc in the field puts that value back. The
  Parameters fields of a placed part keep the last value they took.
- Fields show their value rounded, so the shown text stands for the value
  itself: 10 mm shows as 0.3937 in, and a field or the Offset box opened and
  left, Esc, refused text and the shown text typed again all keep 10 mm.
  Motion links and the joint positions of a flexible part do the same.
- Once both snaps are picked and no field picks, an arrow on the joint axis
  at the moving part points the way a positive `Offset` moves that part, for
  every kind. It starts past the snap triads and the turn arc, a plus sits
  past its tip, and the axis line then ends where the arrow starts, without
  the slide arrowheads. Dragging it moves the part along the axis and sets `Offset`,
  snapped like a part drag, as one step of the dialog's history.
- A snap whose geometry disappears after a source-part edit: the joint row goes
  to the error state with the reason as its tooltip, and editing it shows the
  empty field ready to repick.
- Deleting a joint keeps the parts it held where they show, in the same undo
  step: a part it leaves free stores where it shows as its placement, and a
  joint whose two parts would now turn or slide against each other, anywhere
  in a chain, stores the turn and slide they show as its `Angle` and
  `Offset`, a Planar joint also its offsets across the axis and a Ball its
  `Tilt` and `Direction`. Joints the others still hold keep what they store, unless a part
  hanging on them would move. A value the delete moves replaces its
  expression, as a drag does, and one it doesn't keeps it. A value past its
  joint's limit stores the limit, so that part moves to the limit. A joint
  that failed beside the deleted one holds its parts by what it stores. One
  Undo brings back the joint with the values from before.
- Deleting a part (section 5) keeps the parts its joints held by the same
  rule.
- Known limit: two people who at the same time each delete one of the two
  joints holding a part, or the parts those joints lead to, move it back to
  its Insert placement, since each still sees the part held by the other
  joint and stores no place for it.
- A failed joint holds nothing: its parts stay where the last Accept or
  drag put them, in an assembly not solved together where they were
  inserted or last moved, and their Parts rows show the error badge with "Revolute 1 failed: " and the
  reason as their tooltip. A joint on a part that is not placed names it
  ("Base doesn't build, so this joint can't hold it. Open it to fix it.").
  The row of a part without a body that a joint uses says "This part has no
  body. Open it to model one or to bring back a suppressed step."

```
┌ Joint ────────────────────────────┐
│ Snap 1 [ Shaft: circle, moves ✕]  │
│ Snap 2 [ Housing: hole ✕]         │
│ Motion   [ Rigid | Revolute | Slider ]
│          [ Cylindrical | Planar | Ball ]
│ Axis     [ X | Y | Z ]            │
│ Offset                   [ 0 mm ] │
│ Angle                    [ 0 °  ] │
│ Limits                            │
│ [ Flip ]                          │
├─────────────────┬─────────────────┤
│     Cancel      │     Accept      │
└─────────────────┴─────────────────┘
```

## 4. Grounding

- The first part placed in an assembly, inserted or made with `New part`, is
  grounded (SolidWorks and Onshape fix the first part, Fusion asks). Its
  Insert dialog says "Engine block is grounded, so it won't move.", and the
  `Grounded` button of the Insert and Move dialogs switches it.
- Toggle: `Ground` / `Unground` in the menu of a Parts row or among the tiles
  of a selected part, or Assemble > `Ground` (G) with a part selected. One
  undo entry, which keeps the part where its joints show it. It adds no row
  (Fusion keeps ground out of the timeline).
- Grounded parts show a pin in the Parts row before the eye.

## 5. Parts and Joints panels

The Joints panel has a row for each joint, in the order they were made:
- A glyph of its own per type (Rigid two
  blocks held at a square, Revolute `⟲`, Slider `⇆`, Cylindrical a cylinder
  beside `↕`), told apart at 16 px. Hover highlights both snaps and both parts. Double-click edits.
- Default joint names: `<Type> N`. The row's menu has `Edit`, `Motion link`
  (section 15), `Rename` and `Delete`.

Parts panel rows: cube with link
badge, without it for the assembly's own parts, an instance not renamed showing its source's name, numbered from
its second placement ("Bolt", "Bolt 2", "Untitled 1 (2)"), which it keeps
when others go, like Fusion,
secondary text "from Bolt" with its overrides ("from Arm, length 40 mm"),
pin when grounded, eye. Secondary text without room is cut between its
values, never inside one ("from Arm, …"), and the row's tip then shows it
whole, in one tip with the row's error where it has one. Right side shows `●` in
`DANGER` when the part fails or is involved in a failing joint, its tooltip
naming why and each failed joint on it ("Revolute 1 failed: ..."):
- A part that builds nothing is not placed. Its row names the first step
  that fails, that step's own error and where to fix it ("Base doesn't
  build, Extrude 1 fails. ... Open Base to fix it.").
- A part that builds without a failing step is placed without what the step
  makes ("Fillet 1 of Base fails. ... Open Base to fix it.").
- A placed assembly says the same of the parts inside it, at any depth
  ("Base in Main doesn't build, ...").
- It also names the joints, motion links, patterns and formulas that fail in a
  placed assembly, at any depth ("Revolute 1 of Table failed, so parts may
  stand in the wrong place. Open Table to see why."). The row keeps saying all of
  this while a part is hidden here, inside it too.
- What may only be wrong gives the row the amber warning mark instead, unless it
  shows an error: "Hole 1 of Bracket may not be as meant. Open Bracket to
  check.", one line for each part, for the warnings that leave the part
  (`steps.md`). A joint or pattern inside a placed assembly that found its snap
  or axis by position counts too.
- A part without a body has not failed and shows no badge while no joint uses it.
- The Insert and Move dialogs show the same line in their status block.

An assembly shows at most 200,000 faces, in a browser 50,000 since a page
gets at most 4 GB (`MAX_FACES`). Parts are counted in the order they were
inserted, hidden ones left out, each placement of a part counting again. A
part that no longer fits is not drawn, and its row's `●` says "Not shown, since an
assembly shows at most 200,000 faces. Hide or delete other parts to make
room.", in a browser also "The desktop app shows more." It keeps its
place, its joints hold as always and an export contains it, so the same
assembly differs between devices only in what it draws.

Holding another Parts row while typing an instance name opens its menu.
Choosing `Rename` there finishes the first edit before starting the next.

The menu of a Parts row has `Rename` (this instance, but the part itself where
a part made in this Assembly is placed once, so the Parts panel and the `Parts`
of the part's own tab show one name), `Move` (M),
`Parameters` (section 11), `Make flexible` and `Positions` for a placed
assembly (section 14), `Ground`/`Unground`, `Open` (its source in its own
tab, as a double-click does), `Edit in place` (`edit-in-place.md`), `Move to
own document` for an inline part, and `Delete`, which asks first when joints,
motion links or patterns go with the part, naming them. The Delete and
Backspace keys do the same to the one part
selected as a whole, in the view or by its row, and to a selected joint row.
With a face, several parts or nothing selected, or while a dialog is open,
they delete no part.

A right click or a long press on a part in the view opens the same entries as
a menu there, with `Edit in place`, `Open` and `Hide` first and the pick list under
`Select other`, and a double click on it edits it in place
(`edit-in-place.md` section 1).

The keys of the rows are in `design-panel.md`, Keyboard.

Deleting a part keeps every part that was joined to it where it shows, in
the same undo step, by the rule for a deleted joint (section 3): a part left
free stores where it shows as its placement, and the joints left keep the
turn and slide they show. It holds along a chain, for a placed assembly and
for an inline part going with all its placements, from the Parts row or the
Projects page. When the only grounded part goes, the parts on it stay in
place ungrounded, and no other part is grounded for it. Undo brings back the
part, its joints and every placement as they were.
- Known limit: the Projects page reads where the parts show from the built
  assembly, which it starts building when the confirm opens. Confirmed
  before the assembly was ever built since the project opened, the delete
  moves the joined parts back to their Insert placement.
- The row of a document that was deleted says "What this row places can't be
  found." and then what this person can do right now: "Undo its deletion on
  the Projects page, or delete the row from the Parts panel." while that
  deletion is the next step Undo takes back there (`projects.md`, Undo on the
  page), else "Delete the row from the Parts panel, or get it back with Branch
  from here at an earlier point in History.". With view only access it reads
  "Someone who can edit this branch can delete the row.", and History, which
  takes no change, names neither.
- Known limit: deleting a document an assembly places leaves its rows and
  joints there as failed ones, so the parts joined to it go to their Insert
  placement until the delete is undone.

Selection in the viewport while no tool is armed: the first click on an
inserted part selects the whole part (highlight outline, Parts row selected).
A second click on the same part selects the face under the cursor. This is
Fusion's component-then-face behavior and fixes "just clicking parts is bad".
In a placed Assembly the first click takes all of it (section 16).

A small `+ Insert` link under the last Parts row opens the Insert dialog
(section 1). With one part placed a note below it says "Insert a second part
to join them".

### Parts list

Choose `Parts list` in the heading of the Parts panel, also in the drawer on
a phone. The panel shows each part and its quantity in order of first
placement, with a total at the end. Use `Back` to return to the placements.
The list works in History too. Opening it makes no change to the project.
Finish an open tool that needs the placements before counting. Esc closes
an open tool such as Interference or Section before it returns to the
placements. A folded panel, hidden side panels or a closed drawer leave Esc
to the page, including during a merge review.

- Each placed Part counts once, even with several bodies. A placed Assembly
  contributes its parts, down to the last level. Two placements of the same
  Assembly count everything in it twice. Hidden parts, placed inline parts
  and copies made by patterns count. Skipped copies and inline parts nobody
  placed stay out.
- Rows use the name of the source Part, with its folder or the assembly it
  belongs to. Renaming a placement leaves the count alone. Each different
  set of overrides the build uses has its own row (section 11). The rows
  show the values of the parameters that differ, in the assembly's units.
  A value with a derived unit, such as an area, shows its expression. If
  any labels still read alike, the list numbers every row so a real name
  like "Pin (item 1)" remains distinct.
- The list waits for the accepted assembly to build after a change. An
  assembly with no placements says so. A missing, empty or failed placement,
  a build error (including a failed pattern or joint), an assembly imported
  with missing files or a placement of just one body replaces the entire
  list with an explanation. An import of a whole file into one Part can
  leave out parts with only a warning. Any warning on such an import also
  withholds the list. After `Build again`, the open list updates as soon
  as the recovered assembly builds. No partial quantities appear.
- The list supports up to 10,000 placements including the assembly placements
  themselves, 64 levels of nested assemblies and 256 different rows. It can
  show 4,096 parameter settings and 1,000,000 bytes of labels in all. Each
  variant counts every setting it displays, including shared defaults. The
  same limits apply to the parameters and text read to label one variant.
  Beyond those limits the panel suggests opening a smaller assembly.
  Materials and prices are outside its scope.

The two mounts below use four 12 mm spacers between them. The 20 mm
spacer uses the same Part with a different height, so it gets its own row.

![Two mounting plates, four short spacers and one tall spacer in the parts list.](../screenshots/assembly-parts-list.png)

Choose `Export CSV` beside the total to save the complete list. The desktop
asks where to save it. Cancel leaves the list open and writes nothing. In
a browser the file downloads. An empty or incomplete list has no export
button. If the list changes before the click, check the new list and try again.
Only a visible list can export. If the selected branch or merge preview
lacks the assembly, a pending export of the previous view writes nothing.
As with other exports, an earlier revision
adds its date and time to the suggested file name. A merge preview adds
the branch name or `merge preview` for the result.

The file has the same rows in the same order. `Part` holds the full label,
`Details` the folder within the project, owning assembly or variant values
shown below it, and `Quantity` the number of parts. Summing that column
gives the total, so the file leaves out the total row. It includes no path
to the project or the library on disk.

Import as UTF-8 with a byte order mark, a comma between fields and double
quotes around text. A detail can span several lines. A leading apostrophe
protects text a spreadsheet might read as a formula, even after spaces or
invisible characters. Ordinary labels such as `螺栓-8` keep their spelling.
The export accepts up to 32,000 bytes per text field
and 1,000,000 bytes in all. A larger list or a null character gives an
error and no file.

## 6. First-time user

- The view of an assembly without parts shows an `empty_state` in the center:
  "Start with a new part, or insert one from this project" with `New part` and
  `Insert` pills. It leaves with the first part.
- Every dialog shows a prompt line for the current field ("Click a face, edge
  or circle on the first part.").
- The first time `Joint` is used on this machine, the dialog shows one extra
  line: "A joint snaps two parts together and sets how they can move." with
  a dismiss `✕`.
- Parts that no joint or grounding holds read `free` in the Parts panel,
  so the user sees what is still loose (SolidWorks `(-)` under-defined marker,
  shown gently).

## 7. Dragging parts

Like Fusion, a part drags along the motion its joints leave it, and the
drag edits the assembly in place (`viewport/part_drag.rs`,
`crates/assembly-workspace/src/drag.rs`). This replaces the Alt-drag of section 2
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
| Planar | slides across the joint axis, its turn knob turns it about the axis |
| Ball | rolls about its center, its turn knob turns it about its own axis |
| Rigid on a part of a row above, also through other Rigid joints | as that part, so a handle opens its door |
| On a loop that leaves motion, like a linkage or a door on two hinges | moves with every other part of the loop |
| Moved by a joint with a motion link (section 15) | moves with every part linked to it |
| Free (no joint, not grounded), or in a group with no grounded part | the whole group moves in the view plane |
| Copy of a pattern | as the part it copies, seen from the copy (section 12) |
| Grounded, Rigid on a grounded part, held by a loop | nothing, the drag pans and the part shows its lock mark (section 2) |
| Inside a flexible sub-assembly (section 14), where one of its joints leaves it motion | as in its own assembly, for this instance alone, and with the joints around that hold it |
| Inside any other placed assembly | the whole assembly, by the row it is in |

A joint's motion wins over the group: a Revolute part in a loose group
turns, the group's other parts drag the group.

- The grabbed point follows the cursor as closely as the motion allows:
  on its circle about the axis, its line along the axis, its cylinder, the
  plane of a Planar joint, the sphere about the center of a Ball, or the
  view plane through it. Seen along its
  plane (within about 6 degrees) a Planar part slides across the view only. A Ball part
  rolls the shortest way from where it was grabbed. The grab stays on the
  side of the sphere it started on, near or far (one that starts at the
  outline comes toward the viewer), and at the sphere's outline
  while the cursor is off it. When the grabbed point sits on the axis, the
  cursor's angle about the axis on screen turns it.
- A finger that presses next to the axis of a turning part turns it only once
  it is 16 px away (`ux-core.md` 1.4), so a small part starts the way the
  finger goes. In a loop or with a motion link this holds for a part whose
  joint only turns and whose axis stands still, and the part then follows the
  finger as if it reached that far.
- Chains: parts fixed to each other by Rigid joints drag as one, and only
  the joint next to them on the way to ground (in a group with no
  grounded part, to its root) changes. Parts jointed onto them follow,
  the joints between that joint and ground stay. The order the joints
  were made in and which part was Snap 1 make no difference
  (`joint_moves` names the part each joint moves). A joint between parts
  that Rigid joints fix to each other or both to ground closes no loop. A
  part hanging on a loop by a joint of its own turns or slides on that
  joint alone, from where it stands, also when closing the loop turned it.
  Dragging a chain through several joints at once is after
  0.1.
- Loops (`crates/assembly-module/src/linkage.rs`, `mechanism.rs`): the
  grabbed point follows the cursor as closely as the joints of the loop let
  it, and all of them move to keep the loop closed. It takes small steps
  (at most 10 degrees or a tenth of the loop's size), so the parts never
  jump over to the mirrored way of closing the loop. Where the bars line up
  and the part would have to turn back, it stops, and dragging the bar that
  can pass that point goes on through it. A part dropped there isn't held: the
  next drag takes it back out, and where the bars lie exactly in one line, like
  a lift set flat, they may open to either side. Dragging the sliding block
  opens the lift too, even if the block barely moves at first. Several loops
  that share a joint move as one. How a part can move is found by trying, not by counting
  joints, so joints that say the same twice, like two hinges on one line,
  don't hold it, also when they are out of line by as little as the build
  accepts (`JOINT_TOLERANCE`). A loop of about 100 joints takes a tenth of
  a second per move, there is no time limit.
- A Planar joint in a loop slides both ways and turns, a Ball turns every
  way, each within its limits. A part pulled on past the cone or the highest
  Angle of a Ball goes along that limit as far as the other joints let it.
  A bar held by a Ball at each end swings after the cursor and doesn't spin
  about its own length. It spins only when nothing else can move it, or when
  the view looks along it, within 20 degrees, as the drag starts.
- A loop drag stores the numbers of every joint it moved, also of
  the joint that closes the loop, so the next build has nothing to solve.
  In a loop the build had to close itself, the first move also stores where
  the other joints of the group stood. The drop stores where the parts went
  (section 3).
- In an assembly not solved together (section 3) closing a loop ignores
  limits, so it can leave a joint beyond one. Since a
  joint can't store such a value, the parts then stay as built until the
  drag has brought the joint back within its limits, and it stays within
  them from there on. Meanwhile the label beside the cursor says why:
  "Revolute 1 is past its maximum, 50°".
- A number with an expression holds still in a loop, while the others of a
  Planar or Ball joint move on. Only the Direction of a Ball holds its whole
  turn. Dragging the part the joint places replaces the expression, as for a
  single joint, once the drag moves that number. The joint that closes the
  loop keeps its expression, which places nothing.
- A free part or group moves its root instance's placement
  (`EditInstance { MoveNumbers }`, the numbers that moved), translation only. A jointed part
  changes its joint's stored Angle and offsets (`Joint::dragged`,
  `Joint::slid_across`, `Joint::rolled`, `SetAngle`, `SetOffset` and
  `SetSwing`), the same numbers its
  dialog shows.
- Snapping: the angle and a Ball's tilt snap to 15, 5 or 1 degree and each offset to the
  round step a draft's value handle takes (at most a fifth of the distance
  dragged and a tenth of the value, never finer than 4 px on screen, 8 px
  for a finger). Each number keeps its stored value, and with it its
  expression, until the drag moved it by half a step, so a drag along the
  axis of a Cylindrical joint leaves a typed angle as it is. Shift held
  during the drag drags freely. A free drag never snaps (Move gives exact
  numbers). In a loop the joint that places the dragged part snaps, the
  others follow, and where the loop can't reach the step the part stays
  unsnapped.
- Without limits a Slider slides without end and a Revolute turns past
  full turns (the angle keeps its value, 400 degrees stays 400). A joint
  with limits stops the drag at them, see section 9, also when it is
  another joint of the loop.
- While dragging, the session previews the part and what follows it
  (`AssemblySession::drag`), and nothing reaches the log. Release commits
  one undo step, named like the joint or instance edit. A drag that ends on the values it started from
  stores nothing.
- The view shows the joint axis as in the Joint dialog (dashed `ACCENT`
  line, turn arc, slide arrows) and a label beside the cursor with the
  stored value: "Angle 35°", "Offset 12 mm", both for a Cylindrical,
  "X offset 12 mm  Y offset 5 mm" for a Planar, whose plane shows two
  double arrows, "Tilt 30°  Direction 45°  Angle 0°" for a Ball. A
  free drag shows "Moved 24.5 mm". In a loop both are those of the joint
  that places the dragged part. Hovering a part that can be dragged
  outlines it as today.
- The label sits below and right of the cursor, on its left side where the
  view ends, and inside the view. It moves out of the way of the lock mark,
  which shows while a part inside a grounded flexible instance is dragged
  (`AssemblyWorkspace::part_drag_label_at`). The mark keeps its place on
  the held part.
- Esc during the drag, or a second finger, puts the part back and stores
  nothing. The second finger then pans and orbits as usual. Undo, or a
  dialog, field, menu or analysis opening during the drag, or a change
  that leaves the part another motion (Ground), cancels it the same way.
- Touch: one finger dragging on a part that can move moves it, on empty
  space or a held part it pans. A long press without travel still opens
  the part's menu.
- `dump` logs the part drag (instance, the angle and offset it sets, or
  shift, and for a loop the joint that places the part with its values).

After 0.1: dragging through chains with a solver pull (like sketch point
drags), turn knobs for a part in a loop, snapping a Ball in a loop, turning a free part by
drag, snapping a free drag onto faces.

## 8. Dragging documents from Projects onto an assembly

Code: `crates/cadara/src/place_drop.rs`. Fusion drags a design from its Data Panel into the canvas,
the drop places it there and Move opens. Hinagata keeps its documents on
the Projects page, so the drag starts there and lands on an Assembly
through the tab strip, which sits above both pages on Wide and Medium.

What the user does:
1. On the Projects page, drag a Part or Assembly row (more than 4 px with
   a mouse, a long press and then a move with a finger), or an inline part
   row under its assembly. The faded row follows the cursor as when it
   moves into a folder.
2. Over a document tab, the tab says whether it takes the drop: an
   Assembly tab that can place the document gets an `ACCENT` outline,
   any other tab none, tab tips hide during the drag, and a line under the faded row says why it
   refuses (below).
3. Drop on the Assembly tab: the tab comes to the front and the Insert
   draft opens with the document placed beside the parts already there,
   as Insert places it (section 1, step 4).
4. Or hold the drag over the Assembly tab for 0.5 s: the tab comes to the
   front (like a collapsed folder opening during a drag, or a browser tab
   during a drag), and the drag goes on over its view. Dropping on the
   free view, where no panel, dialog or the header covers it, places the
   document under the cursor and opens the Insert draft.
5. The Insert draft is the same as from the picker: manipulator, Position
   and Rotation fields, Accept stores one undo step, Cancel leaves nothing.
   The first part of an empty assembly is grounded, as always. Like the
   picker, the drop closes Measure and Section and ends Box select.

Dropping anywhere else (the header, a panel, a refusing tab, the Projects
page outside its folders) does nothing. Esc cancels the drag on either
page, and so does a lost finger.

Under the cursor: the part's origin sits on the ground plane (world XY)
where the cursor ray meets it (`ground_point`), rounded to the 0.01 mm the Position fields
show. Insert places a part by its origin too, so a part keeps the height
it was modeled at, and the drop needs no build of the part, so a part
still building lands under the cursor as well. When the ray runs along
the plane or meets it behind the camera, the plane through the view's
center facing the camera takes its place. The part keeps its own
rotation. A drop over another part lands on the ground plane too: Move
then puts it where it goes.

Refused, with the line under the faded row:
- a Part tab: "Only an assembly places parts"
- the assembly itself: "An assembly can't be placed in itself"
- the loop rule, an assembly that uses this one: "Crankshaft already uses
  this assembly"
- an inline part of another assembly: "Leg belongs to Table"
- a document whose content is gone: "Bracket has nothing to place"
- a tab of another project: "Assemblies place documents of their own
  project"
- an assembly with an open dialog: "Press Accept or Cancel in the open
  dialog first"
- a folder: "Drag a document to place it"

Only tabs that would take the drop come to the front on a hold, so a
refusing tab never takes over the page.

Stored: nothing new. The drop opens the Insert draft, and Accept stores
the instance as Insert does.

Left out: a ghost of the part following the cursor in the view, snapping
onto a face under the cursor, drops on Compact
and Phone (no tab strip on the Projects page there, the document switcher
takes no drops), a hold on the Projects tab taking the drag back, dragging
several rows at once, and drags from the Insert dialog.

Choices made where the request left one open, after Fusion:
- The drop opens the Insert draft with its manipulator at once, like
  Fusion opening Move after a drop, so the drop never stores anything on
  its own.
- A drop in the view lands under the cursor, a drop on the tab beside the
  parts, since the tab has no point in the scene.
- The hold switches tabs because Hinagata has no Data Panel beside the
  view, the tab strip is the way from the Projects page to the document.

## 9. Joint limits

Like Fusion's Joint Limits and Onshape's mate limits: a hinged lid stops
at its base instead of swinging through it.

Which limits a joint has:

| Motion | Limits |
|---|---|
| Rigid | none |
| Revolute | Minimum angle, Maximum angle |
| Slider | Minimum offset, Maximum offset |
| Cylindrical | all four |
| Planar | Minimum angle, Maximum angle, and a Minimum and Maximum for each of the two offsets across the axis (`Minimum X offset`) |
| Ball | Maximum tilt, Minimum angle, Maximum angle |

Each limit is off by default and works on its own, so a joint can have only
a Maximum.

The last line of the Joint dialog reads "Limits: how far the joint can go".
A press opens it, for every joint until the app closes, and it is open while a
limit is set, greyed with "Stays open while a limit is set". Under it stands one
row per limit of the motion: a checkbox named after the limit
(`Minimum angle`), which once checked shows the limit's number with its
unit (degrees or mm) on the right, like the other numbers. Unchecked, a
greyed field holds that place, so checking a limit moves no row. A press on
that greyed field checks the limit and opens its number for typing, and so
does a digit typed while Tab's ring is on the unchecked limit.

```
│ Offset            [ 0 mm   ] │
│ Angle             [ 35 °   ] │
│ [ Flip ]                     │
│ v Limits                     │
│ [x] Minimum angle [ 0 °    ] │
│ [x] Maximum angle [ 110 °  ] │
```

- Checking a limit sets it to the joint's current value, so nothing moves,
  and puts typing into it (a digit typed outside fields replaces it, like
  Tab). Unchecking it drops the limit.
- Tab runs through the shown limits after Offset and Angle, and the
  dialog's first number takes typing as before.
- The Minimum stays at most the Maximum (Fusion keeps them in that order).
  A typed Minimum above the Maximum shows "Minimum angle: Enter at most
  the maximum, 110°." in the status block above the footer, a typed
  Maximum below the Minimum "Maximum angle: Enter at least the minimum,
  0°.", the joint keeps its limit and Accept greys out, like an invalid
  number.
- The joint's Angle and the offsets its motion slides by always lie within the
  limits of its motion: Fusion holds a joint inside its limits, so a value
  past a limit clamps to it. A typed Angle of 180 with a Maximum of 110
  sets 110, and the field keeps the typed text until the typing is kept
  (Enter, Tab or leaving it), then shows 110, with "Angle: Held at the maximum,
  110°." in the status block above the footer. A limit typed past the current value moves the part to
  the limit, and so does switching to a motion whose stored limits exclude
  the current value. A limit applies once typed, not keystroke by
  keystroke: typing a Maximum of 110 over an Angle of 35 passes 1 and 11
  on the way and leaves the Angle at 35.
- A limit stays stored when the motion changes to one without it (Rigid,
  or Slider for an angle limit) and applies again when the motion comes
  back. Switching back to Rigid in the same dialog keeps the angle and
  offset where the limits held them, also after Accept, and so does
  unchecking a limit typed in the same dialog.

Limits read in the joint's own direction, like Fusion's: a positive Angle
turns the way the turn arrow on the joint axis points, a positive Offset
slides the way the Offset arrow points. A hinge whose lid opens against
that arrow opens at negative angles, so its limits read -110 and 0.

Dragging (section 7): the part stops at a limit, whether the part itself,
its turn knob or slide arrow (section 2) or the Joint dialog's Offset
arrow drags. The cursor runs on, the part waits at the limit and moves
again once the cursor comes back inside. Snapping applies inside the
limits, and the limit itself is always reached, also when it is off the
snap step. The label beside the cursor shows the held value and names the
limit it reached ("Angle 110° (maximum)"). The Joint dialog's Offset arrow
shows no such label, its value box names the limit instead ("Offset 10 mm
(maximum)").

Drawing: while the Joint dialog is open, while a Joints row is hovered and
while a part drag or a joint handle drag turns or slides the part, the
joint axis shows its limits where the part the joint holds still sets
them (`Joint::motion_frame`), so they stay still while the part moves:
- Turning: an arc around the axis from the Minimum to the Maximum, outside
  the turn arrow (and outside the turn knob's arc during a drag), with a
  tick across it at each limit, and a line from the axis at the current
  angle, which during a drag stops at the tick it is held at. With one limit, its tick and a short arc
  toward the side the joint is free to turn.
- Sliding: a bar across the axis line at each limit.
- Sliding across the axis: a line in the plane at each limit of the snap the
  joint moves, so four limits draw the rectangle it stays in.
- Tilting: the axis of the part the joint holds still, that of the part it
  moves, and the circle at the Maximum tilt its tip stays in, a cone.

The arc, the ticks and the bars draw in ink, the tick or bar the joint
sits at and the line at the current angle in `ACCENT`.

What is stored: `Joint::limits` (`JointLimits`, a Minimum and a Maximum
for the angle, for the offset and for each offset across the axis, and the
most a Ball tilts, `None`
while off, all off for a joint saved without them), changed by
`JointChange::SetLimits` as a draft edit like the other joint fields.
`Joint::apply_change` clamps the angle, the offsets and the tilt after every change.
Accept makes the whole joint edit one undo step.

A drag of a Ball stops at the cone where its tilt reaches the Maximum. From
there the part leans along the cone toward where the drag pulls it and keeps
its Angle, which the first 5 degrees beyond the cone fade out, so a drag
around the cone never jumps (`BallTurn::rolled`). An Angle beyond its limits
waits at the nearer one while the part leans on, also past upside down. Where
a drag leaves the part depends only on where it started and where the cursor
is. In a loop a Ball leans along its cone too, turning as the other joints
ask, and a limit on its Angle also stops it upside down, where the Angle
would jump.

A joint that closes a loop takes limits like any other, a checked one at the
angle or offset where the loop holds it. In an assembly not solved together
(section 3) the loop solve places parts without limits, so the dialog of such
a joint shows only the limits it had before, which stop a drag through the
loop, and lets the user remove them.

Left out: Fusion's Rest position, limits on Rigid joints,
contact and collision, and a choice of
the direction a positive Angle turns.

## 10. Animating joints

Like Fusion's `Animate Joint` and `Animate Model`, a joint plays through
its motion so the user sees how the assembly moves. It stores nothing:
the play is a session preview, no undo step, and the parts go back to
their stored places when it stops. Phase: after 0.1.
The app does not offer it yet: no menu or dialog shows Animate.

Starting:
- A joint row's menu in the Joints panel has `Animate joint` and `Animate
  model` after Edit. `Animate joint` plays that joint, `Animate model` plays
  every joint that can move at once (Fusion's Animate Model).
- A joint can play when a drag can move along it: it is Revolute, Slider
  or Cylindrical, or Planar or Ball, which only turn by their Angle, and nothing else holds the part it moves
  (`BuiltAssembly::freedom` of the part it moves names it). Otherwise the
  entry is greyed with the reason: "Rigid joints don't move", "Both parts
  are grounded" or "Held by other joints". A joint whose limits leave it no
  room (each value it moves has a Minimum equal to its Maximum) is greyed
  with "Its limits are equal". `Animate model` is greyed with
  "No joint can move" when no joint can play. Both are greyed while a
  dialog is open, like Edit.
- The Joint dialog has an `Animate` toggle beside Flip (Fusion's play
  button in its Joint dialog). It plays the drafted joint with the values
  in the dialog, once both snaps are picked and the motion can play, and
  pressing it again stops. Greyed, its tip says why ("Pick both snaps
  first", or the row menu's reasons).
- Starting from the drawer (Compact, Phone) closes the drawer, so the view
  shows. Starting closes Measure, so clicks in the view don't measure
  while it plays.

What plays, from the stored Angle and Offset (or the dialog's):
- Revolute without angle limits: turns a full turn every 4 s, the angle
  growing, without end.
- Slider without offset limits: slides out along the joint axis by the
  moving part's length along the axis, back through the start the same
  distance the other way and back to the start, eased like a pendulum (a
  sine), 4 s per cycle. A part thinner than 10 mm along the axis slides
  10 mm.
- A joint with limits (section 9) swings between them like a pendulum, 4 s
  per cycle, from where it stands toward the Maximum first. A
  limit takes the place of the range's end on its side: a Revolute with
  only a Maximum swings between it and a full turn below it, a Slider with
  only a Minimum between it and the part's length past where it stands.
- Cylindrical: both at once.
- Parts jointed onto the moving part follow, as in a drag. With `Animate
  model` chains add up: a part on a turning arm turns with the arm and
  about its own joint.
- Speed and range are fixed (Fusion has no setting for Animate Joint
  either). The play follows the clock, not the frame rate.

While it plays:
- The suggestion bar names it ("Playing Revolute 1", "Playing all
  joints") with a `Stop` tile, also on Phone where the bar sits above the
  floating buttons. Parts don't drag in the view, and a selected part
  shows no handles.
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

Left out: `Animate model` for the whole assembly outside a joint's row
menu, Fusion's `Animate Joint Relationships` (motion links), motion
studies, a speed setting, recording the play to a video.

Debug driver: `msg animate:<n>` plays the n-th joint, `msg animatemodel`
every joint, `msg janimate` toggles the Joint dialog's Animate, and `msg
stopanimation` stops. `dump` logs what plays with the angle and offset it
shows.

## 11. Parameter overrides per instance

Like Onshape's configured inserts and Fusion's configurations, an
instance can build its part with its own values for the part's
parameters: a Leg with `length` 60 mm in its part document places as a
120 mm leg in the Table, while another Leg instance keeps 60 mm.

Where the user sets them:
- The Insert and Move dialogs show a `Parameters` group under the
  placement fields when the placed part has parameters (Onshape
  configures on insert).
- The row menu of an instance in the Parts panel has `Parameters`,
  which opens the same instance draft with only the part's sizes,
  titled "Parameters of Leg 2". It is greyed with "Leg has no
  parameters" for a part without any, and with "Only parts have
  parameters" for a placed assembly, whose joints section 14 sets. A held instance (jointed,
  grounded) can be configured too, which Move can't do.
- The dialog heads the fields `Sizes of this copy only`, so nobody takes them
  for the part's own.
- One value field per parameter of the part, in the part's order,
  labeled with its name and the Assembly's unit for the part's value,
  showing the expression in effect and its value when it is no number in
  that unit ("= 120 mm"). An expression that names a unit itself, like `80 mm`,
  shows none after it. An overridden field notes the part's own value ("In Leg:
  60 mm") with `Reset` beside it. What is typed is read and noted like in a
  row of the Parameters panel (`design-panel.md`). Typing the part's own text back, a text that reads as the part's own formula or clearing
  the field resets it, so the instance follows the part when that value changes.
  A reset that would make a parameter read itself through another override is
  refused, and the field says why.
  Enter in a field keeps what was typed with the dialog open, Enter with
  nothing typed since the field took the focus accepts the dialog, as in
  the placement numbers.
- An override takes an expression like any number field, read in the
  Assembly's units and with the part's other parameters, so `width * 2`
  works and a `width` that reads `length` follows an overridden
  `length`. It must be the same kind of value as the part's own (a
  length stays a length), else the field says "This is not a length.".
  A text that does not work yet takes effect on its own once another field
  or a change of the part makes it work. Accept stays greyed until every
  text typed has taken effect. Invalid text is never stored.
- Every parameter of the part can be overridden. Fusion and Onshape ask
  the part to declare which ones are configurable, Hinagata has no such
  flag yet.

What the user sees:
- The instance builds with its values: the view, picking, joints,
  Measure, Section and drags all see that instance's geometry.
- The Parts row note says what is set: "from Leg, length 120 mm" for one
  override, "from Leg, 2 parameters set" for more (Onshape shows the
  configuration beside the instance name).
- The part's own tab, Parameters panel and thumbnail keep the part's
  values. The Insert picker's preview shows the part's values too.
- Editing the part in place at an instance (`edit-in-place.md`) builds
  it with that instance's overrides, and an open draft previews at every
  instance with its own overrides (`edit-in-place.md` section 3).

What is stored:
- Per instance in the assembly's persistent data,
  `Instance::overrides`: a map from the part parameter's id to an
  `Expression` (text and the units it was typed in). Parameters gain a
  stable `id: Uuid`, kept by renames and by changing their expression.
- One `InstanceChange::ChangeOverrides` sets the parameters that changed, so
  those two people or two branches set apart both stay. Accept stores the
  last value of each and leaves out one that ends as it was. Versions before
  24 of the module set the whole map (`SetOverrides`), which still applies so.
- An override of an inline part reads the assembly's parameters beside
  the part's own, like the part's numbers do (`assembly-parameters.md`).
  Renaming or deleting an assembly parameter rewrites the overrides
  reading it in the same undo step, and Delete names their instances
  among its users.

When the part changes:
- Renaming a parameter keeps its id, so the override follows and shows
  under the new name.
- Deleting a parameter leaves its override stored but unused: the build
  ignores it and the dialog no longer lists it. An assistant can reset it, which
  drops it. Undoing the delete brings
  the parameter back with its id and the override applies again. A new
  parameter with the old name is another parameter, not overridden.
- A parameter whose kind changes (a length becomes an angle) makes the
  stored override fail where steps read it, as a wrong value in the part
  would, and the dialog shows the error under its field.
- An override of an inline part reading another parameter of the part by
  name (`width * 2`) follows it. Renaming `width` puts the new name into the
  override of every placement reading it, also of one typed in an open
  dialog, and Delete names those placements among the users and puts the
  value `width` has there in its place. That is one undo step of the part.
  The assembly may have a `width` too, which the override would read
  without a word otherwise.
- The part takes no name of a parameter of the assembly that such an
  override reads. Adding it or renaming to it is refused under the row,
  "Leg 2 reads the parameter “gap” of the assembly.".
- A rename or delete sets the overrides reading the name, all in one change
  of the placement. When two people change the same override at once the later
  change holds, and an Undo in the assembly's tab of an override set before
  a rename leaves what the rename wrote.
- An override of a part with its own document is text: renaming or deleting
  `width` there leaves it reading a missing name, as the part's panel
  changes no other document. The placement and its field show the error
  until it is typed again.
- An override that makes a step of the part fail, where the part's own
  values build, marks the instance's Parts row with the error badge and
  the dialog names the step in its status lines above the footer
  ("Fillet 1 fails with these values." and why, `steps.md`), so the line
  moves none of the fields. One that leaves the part with nothing to
  build, where the part's own values build something, says "Leg builds
  nothing with these values.".

Undo: typing into a field is one draft undo step per field, like the
placement numbers, and Accept commits the whole draft (placement and
overrides together) as one assembly undo step, "Set part parameters"
when only overrides changed.

Joints: a snap names its face, edge or vertex in the placed part's own
naming, which doesn't depend on parameter values, so it resolves in the
overridden build of its instance and moves with the changed geometry
(a joint on the end face of a longer leg follows the end). Fingerprints
that repair a name are taken from that instance's build and moved into
place with `Fingerprint::transformed`, like any placed face. A face an
override removes (a pattern count lowered) puts the joint into its error
state, "The face this joint used is no longer in the part. Pick the snap
again.", as a part edit does.

Builds: the model cache keys a part build on its data, the build kind and
the overrides that change it: overrides of parameters the part no longer
has and overrides equal to the part's own expression are dropped from the
key. Instances with the same effective overrides share one build, an
instance without any shares the part's own build, and each distinct set
builds once.

Thumbnails and export: the assembly's thumbnail and exports show every
instance with its overrides, a placed sub-assembly with the overrides of
its own instances. A part's thumbnail and export use its own values.

Left out: named configurations (Fusion's configuration table, Onshape's
configuration inputs), overrides on placed assemblies, overrides of a
part from its own document reading the assembly's parameters,
suppressing features per instance, and renaming parameter names inside
override text along with the part or the assembly.

Debug driver: `msg partparams:N` opens the `Parameters` dialog of the
Nth instance, `msg override:name=text` types into a parameter field of
the open instance dialog (empty text resets it), and `dump` lists each
instance's overrides.

## 12. Exploded views

An exploded view shows the parts moved apart along straight lines, to show
how they go together. It never changes where a part is placed: joints,
exports, thumbnails and other assemblies read the real places
(`crates/assembly-module/src/explosion.rs`).

Making one:
- `Explode` in the Assemble group ("exploded view" and "take apart" find
  it) opens the Explode dialog, greyed with fewer than two placed parts.
  Parts selected before it fill the first step.
- A step moves its parts together along one line. A click in the view or on
  a Parts row takes a part into the open step, another click on it takes it
  out, and a box takes all it holds. Parts of earlier steps are picked
  where they stand now. Only picked parts move, parts joined to them stay.
- Arrows in the middle of the picked parts move them: X, Y and Z of the
  assembly, and for a part a joint placed the way it leaves that joint. A
  part in a hole of the other one around the joint's axis leaves towards the
  end where it is wider than the hole, so a bolt leaves towards its head
  whichever side it was put in from and wherever the joint holds it. Any
  other joint on a flat face, a circle or a cylinder's end leaves out of the
  flat face there, so a board leaves a tray through its opening. Any other
  joint leaves out of the side of the other part it sits on, or away from
  the other part for a joint on its origin. That way out is chosen from the
  start, else Z. Pulling an arrow sets direction and distance together,
  with the snap steps of `ux-core.md` section 2.5, also through zero to the
  other side, and the parts follow a finger as they follow the mouse. Esc or
  Undo during a pull takes back the pull alone.
- `Along` takes an edge or a face of a placed part too: a straight edge, a
  circle's or cylinder's axis, a flat face's normal. X, Y and Z of the
  assembly stand below it under `Origin axis`, in the colors of their arrows, darker to read. A direction is kept in
  the frame of the part it follows, so it turns with the part when a joint
  turns it. `Flip` turns it around.
- `Distance` is typed, or shown and typed at the tip of the arrow, clear of
  the other arrows where there is room. It takes plain arithmetic (`2*40`)
  and no parameter names. A negative distance runs against the direction.
- `Space evenly`, shown for a step of two or more parts, moves the part
  nearest along the line by the distance, the next by twice that, the one
  after by three times, so a stack of washers is one step. Parts whose
  middles lie at one height, less than 0.05 mm from the next, move alike.
  A negative distance or `Flip` counts from the other end. The arrows stand
  one distance from the middle of the parts, whatever the parts farther out
  move, so a pull sets the distance between them.
- `Suggest steps`, shown while no step has parts, fills the list with
  ordinary steps to change or delete, as one Undo in the dialog. Grounded
  parts stay, or the largest part when none or all are grounded. A part held
  by a joint leaves along it, the way its arrow points, with the parts joined
  onto it, which never change that way. Another one leaves along the axis of
  the assembly it lies farthest off the parts that stay.
  The copies of a pattern leave as the part they copy does, turned as they
  are, and stay when it is grounded. Copies of one part leaving the same way
  share a step, spaced evenly when they lie in line. Each goes as far as its box needs to clear the ones it
  passes, plus a tenth of the assembly's size, and the outermost parts come
  off first. It checks no collisions on the way, so a hinge in a housing or a
  bar joined to the underside of another one needs a hand.
- `+ Next step` starts a step with nothing picked, greyed while a step
  moves nothing. Pulling another arrow of a step that has a distance starts
  one with the same parts, so an L shaped way out is two pulls.
- The list holds the steps in order. A press opens one, and the view then
  shows the steps up to it, the later ones greyed. Rows drag to reorder,
  and their menu has `Move up`, `Move down` and `Delete`. Steps add up, so
  their order changes no end position.
- Accept saves the exploded view as one undo step named after it
  ("Exploded 1"), without the steps that move nothing, and shows it whole.
  Cancel shows what showed before, also after Undo opened the dialog again.

Showing one:
- Each one is a row in the Views panel, above the sections and the named
  views (`ux-core.md` section 5.1). The eye of a row shows its parts apart,
  one view at a time. The row menu has `Edit`, `Rename`, `Duplicate` and
  `Delete`, and a double click edits. With the keyboard's ring on a row F2
  renames, Delete or Backspace deletes and H does what the eye does. A row
  whose steps lost their parts or their direction shows the warning mark
  with the reason.
- Controls above the suggestion bar slide the parts while a view shows: its
  name, Play, a slider from `Together` to `Apart` and `Put together`, which
  closes the view. On a phone held upright they take two lines, and a phone
  on its side leaves out the name (`Panels::controls`). They show whatever
  is selected and hide while a dialog, Measure, Section or Interference is
  open.
- With the keyboard Tab and F6 reach the controls before the suggestion bar
  (`ux-core.md` 6.5). Left and Right move the slider by a twentieth, and
  Home and End go to Play and `Put together`.
- The slider goes through the steps in their order, each step that moves a
  part taking an equal share of it, so the last step comes apart last.
  Nothing it does is saved or can be undone, and it moves no camera.
- Play slides on to `Apart`, or back to `Together` once there, one second
  per step and at most 8 s in all. Pressed again, Esc, a click in the view
  or any other action stops it where it is.
- An eye opens a view where the slider left it in this tab, or apart when
  that was together. Accept shows it apart.
- `Trail lines` in the dialog draws a thin chain line from where each part
  stands to where it shows, around the corners of its steps, from the
  middle of the part. Parts hide the lines behind them, and while a slow
  move builds, the lines stay with the parts the view still shows. The
  choice is saved with the exploded view, on for a new one. Hidden parts
  have no line.
- Accept and opening an eye move the camera only to bring a moved part back
  into the free area (`framing.md`).
- With view only access (`sessions.md`) the eye and the controls work as for
  anyone. In History the eye shows the parts apart or together, without the
  controls.
- Which view shows belongs to the tab and is not saved. A document opens
  together. A named view keeps it (`named-views.md`), so recalling one shows
  the parts as far apart as they were when it was saved.

What the other tools do while the parts show apart:
- Select, Hide, Show, Rename, Parameters, Open, Delete, Undo and Redo work,
  and the parts stay apart.
- Ground grounds the part at its real place.
- Insert, New part, Move, Joint, Edit in place, Interference and playing
  joints show the parts together first and say so once: "Shown together
  again to place parts." (to find overlaps, to play the joints).
- Opening an eye closes Interference, which compares where the parts really
  stand and checks only once the view draws them together again.
- Measure works inside one part, and between parts the exploded view moves
  together. Position and Center of mass read where the part stands. Picks on
  parts shown apart from each other show no numbers but "These parts are
  apart." with `Put together`, which keeps the picks and measures them where
  they stand (`section-measure.md`).
- A drag on a part moves the camera, not the part, and a selected part shows
  no handles.
- Section cuts what shows, where it shows. A new one starts in the middle
  of the parts where they really stand.
- Exports and thumbnails read the real places. A hidden part stays left
  out of an export.

When parts change:
- A deleted part stays in its steps and is skipped, so Undo of the delete
  brings it back into them. A step left without parts does nothing ("Its
  parts are gone."), as does one whose direction follows a deleted part
  ("The part this direction follows is gone.", with `Pick again` in the
  dialog).
- A joint that moves or a part that grows keeps the distance: the steps
  start from wherever the part stands.
- Two people editing the steps of one view at once: the later edit wins
  whole. When another person deletes the view shown here, the parts go
  together and a notice says so. When its dialog is open, Accept adds it
  again as the dialog has it.
- An evenly spaced step counts the parts that are there. When one of them is
  deleted, those behind it move up a place and show one distance closer,
  also in a named view, and Undo of the delete puts them back.
- A placed assembly moves as one piece, its own exploded views don't show.

A drawing shows an exploded view with the way each part took (`drawings.md`).

## 13. Patterns of placed parts

A pattern copies placed parts in a line, around an axis or into the holes
of a part: one bracket becomes a row of brackets, one leg six, one bolt a
bolt in every hole.

- `Pattern` in the Assemble group, among the tiles of a selected part or
  selected parts and in the command search opens it, greyed until a part is
  placed. A second one on a part that a pattern copies already opens that
  pattern from its tile (`Edit pattern`), the toolbar always starts a new
  one.
- A pattern is an entry of its own (`InstancePattern`), not a set of
  inserted parts. The copies are computed at every build from where the
  copied parts lie then, after the joints, so turning the joint of the
  first leg turns all six, and nothing about a copy is saved but whether
  it is hidden. Its id is saved there, and in an Assembly placing this one
  by every joint, pattern axis and section on the copy.
- A pattern copies instances, sub-assemblies with all they place, and
  patterns that come before it in the list, which gives a grid. It copies
  parts, not the joints between them.
- Copies hold still like grounded parts and add nothing to the joints that
  place the copied parts. `Move` and `Ground` don't take a copy, and the
  tip of its greyed `Move` and a notice for `M` or `G` say "Placed by
  Pattern 1".
- Pulling a copy pulls the part it copies: the copy follows the hand, the
  joint of the first leg turns, and all six fold together. Limits, snapping
  and the one undo step are those of the first leg's own drag (section 7),
  and a selected copy shows its joint handles where it lies. Copies of a
  free part move it so that the pulled copy stays under the hand, and a copy
  of a bar of a loop moves the whole loop. A copy of
  a part that can't move pans the view, and so does a copy that turns about
  no axis of its own while its part moves: one whose pattern runs along an
  edge of a part the drag moves in another way than what the copy was made
  from.
- A loop closed by a joint on a copy that would move with it holds still,
  also when the copy only follows another copy, or a part joined to one. So
  do two free parts that a loop over a copy holds together.
- A part can be joined to a copy, by the `Joint` tile or a snap on it. The
  part moves onto the copy, never the copy, and follows it like any joined
  part: a cap on "Bolt #4" stays on it when the first bolt moves. Two
  copies can't be joined: with one snap on a copy, the other copies show no
  snap, and a click on one says why in a notice.
- Joints on a copy are placed after its pattern, so they can't move a part
  the pattern was computed from: a copied part, or the one holding its
  axis or holes. Such a joint fails with "This joint would move Plate,
  which Pattern 1 follows." when only moving that part would let it hold.
  Otherwise it names the joints or limits in its way, as without a pattern.
- A later pattern can copy a part joined to a copy.
- When a copy goes, by a lower count, a lost hole or `Leave out`, the
  joints on it stay and fail with "A part this joint uses is gone or could
  not be placed." until it returns. Deleting the pattern or the copied part
  deletes these joints after a question naming them, also those whose copy
  was gone already, and one Undo brings all back. Only a joint on a copy in
  a hole that is gone too can stay, while another pattern fills holes.
- A part joined to a copy that goes stays where it shows, with what is
  joined to it, already in the preview of the Pattern dialog. In the same undo
  step it stores its placement, or the angle and offset of a joint that still
  holds it, as after deleting a joint. This covers a lower count, `Leave out`
  and deleting the pattern, the copied part or the joint a Holes pattern
  follows. A hole lost by a change of the part it is in edits nothing in the
  assembly, so there the part goes back to its stored placement.
- A grounded part joined to a copy it doesn't lie at fails with "Bolt #4
  holds still and Plate is grounded, so the joint can't move either."
- A copy moves with the part holding the axis or the holes its pattern
  follows when the part it copies is fixed to that one. So a bracket joined
  to a bolt in a hinged lid and to its copy leaves the hinge free, and
  dragging the bracket turns the lid.

The dialog:

```
┌ Pattern 1 ─────────────────────────┐
│ Type    [ Linear |Circular| Holes ]│
│ Parts   [ Leg                    x]│
│ Axis    [ Table top, edge        x]│
│ Origin axis  [ X ][ Y ][ Z ] [Flip]│
│ Count   [ 6            ]           │
│ Angle   [ 360 deg      ]           │
│              [ Cancel ] [ Accept ] │
└────────────────────────────────────┘
```

- `Parts` takes whole parts from the view, a box or their rows, a second
  click taking a part out again. A click on a copy of another pattern
  takes that whole pattern, and refuses one that comes after this one. The
  copies of the open pattern can't be picked. It opens with the selected
  parts and then picks its direction, or picks parts when none was
  selected. While it is empty the dialog shows only what to click, no
  error, and the pattern's row carries no red mark.
- `Direction` or `Axis` takes a straight or round edge or a flat or round
  face of a placed part, or an origin axis, by click or by `X`, `Y`, `Z`
  under it. A pick ends picking. The axis follows the part it lies on,
  which may be a copied one, as a row along the bracket's own edge.
  Copies can't hold the axis, so a pick on one says so in a notice. The
  axis shows in the view as in a Part's Pattern (`picking.md`, Axis fields).
- `Count` includes the copied part, 2 to 500. A pattern makes at most 500
  copies, those of a pattern it copies counted too.
- `Spacing` goes from one place to the next. In a new pattern it follows
  the parts and the direction, one and a half times their size along it in
  whole millimeters, until a value is typed. A typed one stays through
  Undo after Cancel and comes back with `Linear` after a look at
  `Circular`.
- Another `Type` keeps a changed count and a picked axis, and starts with
  its own `Spacing` or `Angle`. In a pattern opened again an expression
  typed there before is gone then, also when the type is switched back.
- `Angle` is the whole sweep, 360° at first. A full turn spreads the places
  evenly, less puts the last one on its end.
- `Count`, `Spacing` and `Angle` take expressions over the Assembly's
  parameters (`assembly-parameters.md`).
- While no field picks, the view shows drag handles for the numbers: an
  arrow on the first copy for `Spacing`, a knob on the last place of the
  turn for `Angle`, and a knob half a step past the last copy for `Count`.
  They start from the middle of the copied parts, or from their farthest
  corner when the middle lies on the axis. They drag, snap and place their
  value boxes as in a sketch pattern (`sketch-patterns.md` section 5), by
  mouse and touch: the copies follow the hand, one drag is one undo step
  inside the dialog, and Esc during it puts the number back without an undo
  step. Nothing under a handle hovers. `Count` stays between 2 and the most
  the pattern may make, where the places a copied pattern leaves out count
  too.
- A number typed as an expression has no handle, so a drag never replaces
  it. Typed into the box of a handle, the box stays until Enter, Tab, Esc or
  a press elsewhere. `Holes` has no numbers and no handles.
- On a phone the sheet ends at `Count`, the rest is behind `All inputs`.
- Accept, Cancel, Undo inside the dialog and Undo after Cancel work as in
  Insert and Joint. One pattern is one undo step.

`Holes` fills the holes like the one a copied part sits in, here in a Cover:

```
┌ Pattern 1 ─────────────────────────┐
│ Type    [ Linear | Circular |Holes]│
│ Parts   [ Bolt                   x]│
│ Holes in: Cover                    │
│ 8 holes, 7 copies                  │
│              [ Cancel ] [ Accept ] │
└────────────────────────────────────┘
```

- The holes are those the same step made: the copies of a hole in a
  Pattern step, the centers of one Hole step, the circles one Extrude cuts
  from a sketch. In an imported part, whose steps are unknown, they are
  the holes of its body. They have the size of the joined hole, run the
  same way and open on the same side. Holes of another step stay empty,
  also of the same size. A rounded corner of a pocket is no hole.
- A hole through several walls, as through both flanges of a bracket,
  counts once and gets one copy, in the wall where the copied part sits in
  its own hole.
- Each copy sits in its hole as the copied part sits in its own, with the
  offset, turn and flip of its joint, and at the same height in a hole with
  a chamfer or fillet of its own. More holes in the part bring more copies,
  and a hole that goes takes its copy along.
- A copy belongs to its hole: by the sketch point the hole is drilled at,
  the circle it is cut from or its place in a Pattern step. So deleting one
  sketch point, or clicking it off and on again in the Hole dialog, leaves
  what is left out, hidden or joined in the other holes. Moving the joint
  within its hole, as from the top of a counterbore to its shoulder, does
  too. The holes of a body extruded from a drilled face go by the same
  points. Centers without a sketch point and imported holes count by their
  order.
- `Holes in` says whose holes are filled. Only where the copied parts sit in
  the holes of several parts, as a bolt through a cover and its housing,
  it is a choice, one button per part, the first with free holes chosen. A part
  with several sets of holes the copied parts sit in has a button for each,
  with its number: `Cover, 8 holes`. Which joint holds the part in its hole is
  never asked. There are no numbers, the part with the holes decides how many.
- A new pattern leaves out a hole another placement of the same part is
  joined in or a copy of the part lies in already, also a copy another pattern
  made of the same placement, and the line says so
  ("8 holes, 6 copies, 1 filled already"). `Pattern` on a part whose holes are
  all filled opens on `Linear`. So does the hole of a copied
  part joined into another of the holes, as with two bolts of a plate
  selected together: that part stays there and does not go along.
- More holes than a pattern holds copies for are not offered to be filled.
  The dialog says "There are 600 holes like this one. Filling them takes
  599 copies, and a pattern holds at most 500."
- Without such a joint the dialog says "Join Bolt to one of the holes
  first." with a `Joint` button, which closes it and opens a joint of the
  part. A lone hole says "No other hole like this one. Use Circular.",
  also for holes around a pipe, which point different ways.
- `Pattern` opens on `Holes` when a joint holds a selected part in a hole
  with free ones like it, else on `Linear`.
- Accepting a new joint that puts a part in such a hole selects the part,
  and its third tile reads `Fill 7 holes`. One click makes the pattern
  without a dialog, as one undo step. A new joint on a copy selects the part
  joined to it, never the copy.
- Moving the joint to another of the holes fills the one it left. Once
  the joint is deleted, on no hole or failed, the pattern places no copies
  and says why. When its hole is gone from the part it says "The hole this
  pattern starts from is gone. Edit its joint and pick another hole." A part
  with one hole left keeps its pattern without copies.

In the Parts panel a pattern has a row below the first part it copies,
"Pattern 1" with "6 x Leg", closed after Accept. Its arrow opens the rows
of its copies, "Leg #2" to "Leg #6", numbered from the copied part on.

- A click on the pattern's row selects its copies, a click on a copy's row
  or on a copy in the view that copy. Double-click on the pattern opens the
  dialog, on a copy's row the document of its part, on a copy in the view it
  edits the part it copies in place (`edit-in-place.md` section 1).
- The eye of the pattern hides or shows all copies, the one of a copy that
  copy alone. Hidden copies are kept per user like hidden parts, and stay
  hidden when the count changes and in a reopened tab.
- The menu of the pattern's row has `Rename`, `Edit`, `Hide copies`,
  `Break up` and `Delete`, the menu of a copy's row `Hide`, `Leave out`,
  `Take out of pattern`, `Edit pattern`, `Open` and `Edit in place`, which edits
  the part it copies.
- `Leave out`, in the menu, among the copy's tiles, with Delete on selected
  copies or by a click on a copy while the dialog is open and no field
  picks, in a new pattern too, leaves its place empty. With several copied parts everything at
  that place goes. The other copies keep their numbers and ids. The dialog
  says "2 left out" with `Restore`, which fills these places again, but not
  a hole another pattern has filled since. It is an info line of the status
  block (`steps.md`), so it stays in sight above the footer of a phone's
  sheet.
- The last copy left, by a count of 2 or with the others left out, has no
  `Leave out` in its menu or among its tiles, since the pattern would place
  nothing. Delete on it deletes the pattern, as on the pattern's row.
- `Take out of pattern` makes the copy, and what the pattern copies with
  it, parts of their own where they lie. They keep their ids, so a hidden
  one stays hidden, and take the next free number, or the copy's name when
  the copied part was named. A joint between two parts copied together comes
  along, and a part from `Holes` gets its own joint to its hole. What is
  joined to the copy stays where it is too: its joints store the angle and
  offset they show, as after a drag. An expression or a limit keeps its
  number, and where that takes parts away because no loop of joints holds
  them any more, a notice names the joint, "Revolute 2 holds its parts at
  another angle or offset now, set by an expression or a limit." A joint
  that failed as neither side could move works once the copy is a part of
  its own, and moves what is free to its place. A part no joint holds to
  the parts there were is free, and a notice says so, or that what is
  joined to it moves with it. The place stays left out of the pattern, also
  when the part moves or goes.
  While the part is there, the dialog says "Leg #3 was taken out and keeps
  its place.", also after a change of `Type`, and only deleting the part
  frees that place.
- `Break up` does the same for all copies and removes the pattern. A
  pattern copying it goes on with the parts.
- Each of these is one undo step.
- Deleting the last part a pattern copies deletes the pattern, after a
  question naming it with its number of copies. One Undo brings both back.
  Deleting one of several copied parts keeps the pattern with the rest.
  The question before the part holding the axis or the holes goes says
  "Pattern 1 follows it and will place no copies."
- A pattern whose axis is gone places no copies. Its row carries the red
  mark, and the row's tip and the dialog say why. Nothing else in the
  Assembly changes.
- An axis found again by its position or its neighbors, as after the hole it
  is on was made again a little aside, may be the wrong one. The row and
  the dialog then warn like a joint: "Axis was found by its position, check
  it." or "Direction was found ...", in the dialog with `Pick again`.

Copies count as parts in Interference, Measure, Section, the thumbnail and
exports (`export.md`), and in an Assembly placed in another one.

## 14. Flexible sub-assemblies

A placed assembly is one rigid part, its joints standing where its own
document has them. An instance made flexible moves those joints for
itself, like SolidWorks' flexible sub-assemblies and Onshape's: in a
cabinet that places one Door twice, one door can stand open at 90° while
the other is shut, and the Door document stays as it is.

Where the user sets it:
- The row menu of a placed assembly has `Make flexible`, one undo step, with
  "Its joints can move here too" under it. It
  is greyed with "No joint in Door can move" when that is so. Every
  instance is rigid until then, also in projects saved before.
- Dragging a part of a flexible instance moves it along the joints of its
  own assembly (section 7), a loop of them too, with the same axis, label,
  snapping, limits and Esc. The release stores one undo step, "moving
  parts of Door 2". A part that no joint of its assembly moves drags the
  instance as before.
- `Positions` in the row menu, greyed with "Make it flexible first" while
  the instance is rigid, opens "Positions of Door 2", the instance's draft
  like `Parameters of Leg 2`. It has one group per joint that can move,
  with the numbers its motion leaves free, named as in the Joint dialog:
  `Angle`, `Offset`, the two offsets across the axis of a Planar joint and
  the `Tilt` and `Direction` of a Ball joint. A value that differs from the
  document's notes it, "In Door: 0°", with `Reset` beside it. Clearing a
  field resets it too. A number past a limit says "Held at the maximum,
  110°.". A joint that closes a loop shows the values the others give it,
  greyed with the reason of section 3.
- A value typed for a joint in a loop moves the loop as in the Joint dialog
  (section 3): that joint keeps it, or says "Held at 84° by the other
  joints.", and the others follow. Their rows show where they stand, and
  Accept stores that too, as a drag does. A joint with an expression gives
  way only when the loop can't reach the typed value otherwise. Its value
  then wins over the expression, while pulling another joint leaves it alone.
  Of two values of one loop that can't both hold, the one typed last does.
- `Reset` takes the loop back the same way. Where the loop can't go back
  as a whole, since another of its joints stays apart, the reset joint
  follows the document and the others stand where they fit it.
- The Parts row notes it before the source: "flexible, from Door",
  "flexible, 90°, from Door" for one value apart from the document's,
  "flexible, 2 positions set, from Door" for more.
- `Make rigid` drops the instance's positions, so its parts go back to
  where the document has them. A grounded instance can be flexible: its
  frame stays and its joints move. Both entries are greyed with "The model
  is building" while the assembly builds.

How it behaves:
- The instance builds with its positions, so the view, picks, joints,
  Measure, Section, thumbnails and every export show it as it stands.
  Joints without a position of their own follow the document, also one that
  a typed value or `Reset` puts at the value the document has.
- A position wins over the document's value and over an expression on that
  joint, and stays within the joint's limits, also when the document
  narrows them later. A loop closed or a motion link (section 15) added in the
  document later keeps the positions too, and the joints without one follow.
  Where two positions no longer fit each other, that of the joint that
  applies first holds.
- A part joined to one inside, like a handle on a door's leaf, follows it
  and turns with it, also when the door's own document moves the leaf. It
  keeps its place on the leaf when the door becomes flexible or rigid, and
  the joint keeps its numbers.
  The release of a drag and Accept store where such parts went (section 3).
  When that part is the held one, pulling the leaf leaves the leaf where it
  is and swings the rest of the door, since the joint places the instance
  by its leaf.
- Joints around the instance move its own joints where they hold two parts
  of it that move against each other: a strut from the wall to the leaf of a
  placed Door, two Doors whose leaves a bar connects, or a leaf jointed to a
  grounded part while the frame is grounded too. All these joints then
  close together, within the limits of each, as if the parts of the Door
  were placed one by one. Dragging the leaf, the strut or the bar moves them
  all, and the release stores the positions of the instance and the numbers
  of the joints around it as one undo step. Joints that hold one part of the
  instance only, its frame or its leaf, move no joint of it, and parts fixed
  to each other, like a leaf and its handle, count as one.
  Motion links inside the instance (section 15) hold there too: a strut that
  turns one of two linked gears turns the other, past full turns as well.
- Where joints around it hold the instance, a value typed in `Positions`
  holds against them too: they follow, Accept stores their numbers along,
  and a value they don't allow says "Held at 84° by the other joints.". So
  does a value the joint already has while an edit elsewhere, like a longer
  bar, holds the leaf off it. The same goes for a joint around it typed in
  the Joint dialog.
- There the Parts row and the dialog say where the joints stand, not what is
  stored, and `Reset` is offered wherever that is not the document's value.
- What fails to close is an error of the joint around the instance, and
  names a joint or motion link inside with its instance, "Hinge in Door 2".
- An assembly with a joint saved before joints were solved together
  (section 3) moves no joint of a flexible instance.
- A sub-assembly that places a flexible one itself brings that one's
  joints along: once the outer instance is flexible they drag and show in
  `Positions` too, named with the whole way, "Cabinet 2, Door, Hinge".
  An instance that is rigid in its document stays rigid inside.
- A joint that holds in its document but not at the instance's positions,
  also one farther down, marks the Parts row with the error badge. The
  dialog names the first such joint with the way to it, "Hinge fails with
  these positions.", says why, and "Give it another value or Reset it." So
  does a motion link that fails there, and one between two positions that
  don't fit it: "Motion link 1 keeps a joint off its position. Give one of them
  another value or Reset it."
- A copy of a pattern (section 13) stands at the positions of the instance
  it copies.
- A position of a joint that was deleted, or whose motion no longer has
  that value, stays stored and does nothing, like an override.

What is stored: `Instance::flexible`, `None` for a rigid instance, else a
list of positions (`crates/assembly-module/src/flexible.rs`): the instances
leading to the joint's assembly, the joint's id, and each of its numbers
that has a position. `InstanceChange::SetFlexible` makes an instance flexible, which
changes nothing on one that is, or rigid, which drops its positions.
`InstanceChange::SetPosition` gives one number of one joint a value or
takes it away, and does nothing on a rigid instance. A drag and the dialog
write one per number that changed, all in one entry. So two people can
move two doors of one cabinet at once, Undo shuts only the door its person
opened, and a late change makes no rigid instance flexible again.

Snaps: a snap keeps a fingerprint of its geometry to find it once its name
is gone. In a flexible instance it is written as the document has the
part, and read from where the part stands
(`Occurrence::stored_reference`), so opening a door loses no snap. Where
the geometry leaves the turn of a snap's frame open, as a face or a circle
does, a flexible instance reads it from the part the snap lies on and a
rigid one from the placed assembly, as before (`joint-alignment.md`
section 1). `Make flexible` and `Make rigid` store the turn between the two
in `Snap::turned`, in the same undo step (`Assembly::switched`). It is left
out while nothing is turned, so back to rigid removes it unless the
document changed in between. Picking the snap again drops it.

Builds: the model cache keys a flexible instance's build by the positions
that change it, so instances that stand alike share a build, and one with
no positions shares the document's. Where joints around an instance move
its joints, the outer build places its parts itself and stores nothing
until a drag or Accept.

Left out: expressions and
limits per instance, moving a part inside that no joint moves, and
Interference between the parts of one flexible instance, which counts as
one part.

Debug driver: `msg partflexible:N` makes the Nth instance flexible or
rigid, `msg partpositions:N` opens its `Positions` dialog, `msg
position:Hinge=90` types into the field of a joint (`Hinge/offset` for its
offset, `Hinge/x_offset` for the one along X, `_` for a space, empty text
resets it) and `msg
positionreset:Hinge` is its `Reset`. `dump` logs the positions of each
flexible instance and how the parts in it drag.

## 15. Motion links

A motion link makes the values of two joints move together by a ratio, like
Fusion's Motion Link: gears, a rack and pinion, belts, a lead screw. Phase:
after 0.1.

Making one:
- `Motion link` in the Assemble group, after `Joint`, and in the menu of a
  joint row, which then is Joint 1. A selected joint, or the joints that move
  the selected parts, fill the fields, one that moves several of them once. It
  is greyed with the reason while there are no two motions to link ("Add two
  joints that turn or slide first"), in an assembly not solved together
  (section 3), where it points to `Solve joints together`, and in the menu of a
  Ball joint. The menu says so in one line.
- The dialog has two joint fields. While one picks, a click on a joint row, or
  on a part in the view, fills it: the part stands for the joint that moves it,
  also through Rigid joints. A part no joint moves is refused with a notice, and
  so are a Rigid joint and a joint whose only motion the other field has.
- A Ball joint can't be linked: it turns every way, so no single angle of it
  could follow another joint. Picking it, or a part it moves, says "Ball 1 turns
  every way, so it can't be linked. Pick another joint.".
- Each field has a number under them, "Joint 1 turns" in degrees or "Joint 2
  slides" in the Assembly's length unit: how far that joint moves while the
  other one moves its own. They start at 360° and 10 mm, 0.5 in in an
  Assembly in inches, and must be above 0. They take no
  expressions. Two gears fill them in ("Gears" below). A typed number stays
  when another joint that moves the same way is picked for its field, and goes
  when the field is emptied.
- A Cylindrical joint asks which of its motions is meant, `Angle` or `Offset`.
  Both can be linked to each other, which makes a screw and its nut one
  joint. Choosing the motion the other field has swaps the two. A Planar joint
  links its turn about the axis, and its slides across stay free.
- `Flip` turns the direction around, as two gears that mesh need.
- The parts both joints move are outlined, and an arrow on each shows which way
  it goes when Joint 1 grows: round the axis of a joint that turns, along that
  of one that slides. `Flip` turns the arrow of Joint 2 around, so a rack that
  would run against its pinion shows before `Accept`. The head of a turn lies on
  the side away from the other arrow. Hovering the link's row shows the same
  arrows.
- Linking joints, changing a number and `Flip` move nothing: the link holds
  from where the joints stand at that time. So teeth that mesh stay so.

What it does:
- A drag of a part, a typed Angle or Offset, an expression and the positions of
  a flexible sub-assembly move the linked joints along. Several links chain, and
  a joint of a loop can be linked too.
- The limits of all linked joints hold: a drag stops where the first one is
  reached, and a typed value says "Held at 90° by the other joints.". Both
  motions of a screw stop at the limit reached first: an Angle of 900° at 2 mm
  per turn ends at 540° where the Offset may go to 3 mm.
- Values count past a full turn: 720° of a screw that slides 10 mm per turn is
  20 mm of its nut.
- Accept and the drop of a drag store the values of all joints they moved, in
  one undo step.
- Linked parts show no turn arc and no arrow when selected, like the parts of a
  loop (section 7).
- A link reads the motion of its joints as their numbers. Another `Axis` of a
  sliding joint makes its Offset another number, so the linked joint moves to
  where that one says.

Gears, for two joints that turn a part with a Gear step (`gear.md`):
- With both joints picked, each number becomes the teeth of the other gear, so
  20 and 40 teeth turn 40° and 20°, and `Flip` is set the way the teeth
  roll: on for gears that face the same way, off where one is turned over. A
  line says "Set from the gears' 20 and 40 teeth.".
- While no number is typed, each joint picked fills in both numbers and
  `Flip` anew, and one that turns no gear sets them back to 360° and off.
  Once a number is typed, before or after, both numbers and `Flip` stay
  whatever is picked. For two gears the line then says "The gears have 20 and 40
  teeth.", with `Use them`.
- `Interlock teeth` turns the part of Joint 2 until its teeth lie in the middle
  of the gaps of Joint 1's, the shorter way round, or the other way where a
  limit of Joint 2 is in the way. Joint 1 stays, but where an expression gives
  the angle of Joint 2, Accept turns Joint 1 instead. It reckons with where the
  gears lie, so they may face each other, be turned over or sit anywhere
  around each other. Accept stores it in the same undo step as the link. It is
  greyed once the teeth interlock, and where no turn would do it.
- A gear and a rack (`gear.md`) work the same where one joint turns the gear
  and the other slides the rack along its bar. The numbers are 360° and what a
  turn rolls off, π × module × teeth, and `Flip` is set so the rack goes the
  way the teeth push it. The line says "Set from the teeth: one turn of the gear
  moves the rack 75.4 mm.", and `Interlock teeth` slides the rack where that is
  Joint 2. A gear in a ring turns the way the ring does, so `Flip` is off
  where they face the same way. Two rings, two racks or a ring and a rack don't
  run on each other and fill in nothing.
- One line names what doesn't fit, the first of:
  - "The axes of the gears are 12° off parallel, so their teeth can't mesh."
  - "The gears have modules of 2 mm and 1.5 mm. Teeth mesh only with the same
    module." Modules that read the same with two decimals count as the same.
  - "The axes of the gears are 62.5 mm apart. Their teeth need 60 mm.", from
    0.01 mm off. For a rack "The axis of the gear is 13 mm from the middle of the
    rack's teeth. Its teeth need 12 mm." or "The gear lies behind the teeth of
    the rack, so they can't mesh."
  - "The gears are 3 mm apart along their axes, so their teeth don't meet.",
    or "The gears only touch at their ends, so their teeth don't meet."

  It blocks nothing, since a third gear or a chain between two gears links them
  as well. Only the first two grey `Interlock teeth`.
- Where the teeth fit but `Flip` runs them against each other, a warning says
  "The teeth push the rack the other way.", for two gears "the second gear",
  with `Flip` to turn it around. It blocks nothing either.
- Once `Teeth` of a gear changes, a link filled in from the teeth has a wrong
  ratio, since it takes no parameters. Its rows show the warning badge and
  `Update` in place of the other joint's name. `Update` takes the new numbers in
  one undo step and moves nothing, as does `Update to the new teeth` in the
  row's menu. The row's tooltip and the dialog, there with `Update`, say "The
  gears have 20 and 60 teeth now, this link is for 20 and 40.", or for a rack
  "The teeth changed. Now one turn of the gear moves the rack 94.25 mm.", also
  after another `Module`.
- A gear counts where its axis is the joint's axis, within the 0.000001 mm
  and radians a joint holds, and no other gear of that part lies on it. Which of
  the joint's two parts holds it doesn't matter, so a grounded gear counts too,
  but the parts both gears turn on must be one or fixed to each other. A gear
  inside a placed sub-assembly counts like one of the part itself. A copy a
  Pattern or Combine step made doesn't, nor does a gear a Combine step used up
  to cut a hole in its shape or to keep what another body shares with it.

In the Joints panel a new link has one row below all others until Accept, so
no joint moves away from under the pointer between the two picks. Then each
link has a row under both of its joints, noting the other one ("with Slider
1"), its tooltip the ratio ("360° per 10 mm of Slider 1"). Hovering it
outlines the parts it moves. Its menu has `Edit`, `Rename` and `Delete`, a
double-click edits it, a selected one offers `Edit` and `Delete` in the
suggestion bar. A deleted joint takes its links along, and the question before
a part is deleted names them, for a part of the assembly's own also on the
Projects page.

A link that can't hold does nothing. Its rows show the error badge, its dialog
says why and Accept is disabled:
- "This link conflicts with Motion link 1 and Motion link 2. Edit or delete one
  of them.", which names the joints or links that hold its joints otherwise. A
  link that fits only where the parts stand now, like a crank and a rocker of a
  linkage linked 1 to 1, is refused with the same words.
- "This link can't hold within the limits of Slider 1. Change them or delete
  this link."
- a joint is gone, failed, or no longer turns or slides, or joins two parts that
  are fixed to each other.
- a joint became a Ball, or a Planar joint while its Offset is linked. The link
  holds again once the joint has a type with the linked motion.
- "This link holds nothing until all joints are solved together. Choose Solve
  joints together in the menu of a joint.", when an undo of that or a joint of
  someone who had not seen it took it back (section 3).

As with joints, links hold in the order they were made, after all joints, and the
one that comes last and can't hold is the one that fails.

Stored: `Assembly::motion_links`, each with its name, two joints with the motion
meant, how far it moves and where it stood when linked, `reversed`, and the
teeth its numbers came from, left out where they were typed
(`crates/assembly-module/src/motion_link.rs`). `Interlock teeth` changes only
where Joint 2 stood, so the teeth stay in place however the joints are solved
later (`gears.rs`). The solver takes each link as one
more equation beside the joints that close loops (`mechanism.rs`, `Tie`).

Left out: links between joints of different sub-assemblies, links of the slides
across a Planar joint, a ratio that follows a parameter, turn and slide handles
on linked parts, gears on a part that is only fixed to the one its joint turns.

Debug driver: `msg motionlink` opens the dialog, `docs/debug-driver.md` lists the
others.

## 16. The parts inside a placed Assembly

An Assembly placed in another one, say Gearbox in Table, is one part of the
Table: it moves, joins, grounds, hides and copies as a whole. The parts in it
can be seen, selected, measured and edited in place from the Table
(`edit-in-place.md` section 1). Where they lie, how they are joined and which
there are only Gearbox changes, since every Gearbox placed anywhere shows the
same (code:
`crates/assembly-workspace/src/inside.rs`).

- In the Parts panel the row of a placed Assembly, and the row of a copy of
  one, has an arrow that opens the rows of the parts in it, closed at first
  and again in a reopened tab. An Assembly among them unfolds the same way.
  The rows have the names of the parts in Gearbox, "Bolt" and "Bolt 2", and an
  eye, but no pin or `free` mark.
- The eye hides one Bolt in this Gearbox only: the other Gearbox, the document
  Gearbox and other users still show it. A hidden Bolt is out of the view,
  picks, Section, Measure, Interference and the exports of the Table, like a
  hidden part, and shows in the thumbnail like one. The camera frames Gearbox
  without it. A joint on it still holds.
  It stays hidden in a reopened tab, in History and when it is changed, moved
  or renamed in Gearbox, but not when it is deleted there and inserted again.
  Undo leaves it alone.
- A click in the view selects all of Gearbox, the next one the face or edge
  under the cursor, as for a part. To select a Bolt in it, click its row, or
  hold the press (or right click) and choose it in the pick list under
  `Select other` (`picking.md`), which names it "Bolt 2 in Gearbox" and has Gearbox after it.
- The selected Bolt shows its outline and its row, which the pick list
  unfolds. The next click on it in the view takes its face or edge, a click on
  another part of Gearbox all of Gearbox. A click on empty space, Esc and a
  box drop the selection.
- The suggestion bar names it and offers `Edit in place`, `Open` for the Bolt,
  `Open Gearbox` and `Hide` or `Show`. A double click on its row opens the Bolt,
  one on the Bolt in the view edits it in place (`edit-in-place.md` section 1).
- `Open Gearbox` selects the Bolt there, so it can be moved or joined at once.
- The menu of its row has `Open`, `Edit in place`, `Open Gearbox` and `Hide` or `Show`, and
  `Move`, `Ground` and `Delete` greyed with "Change it in Gearbox". The Move
  and Ground tools say the same, and so does a notice on M or G.
- Measure takes it like a part (`section-measure.md`).
- While a Pattern's Parts field picks, a click on its row takes Gearbox.
- A Bolt deleted in Gearbox leaves the selection.

The path of a part inside is the ids of the instances from the open Assembly
down to it (`Leaf` in `crates/modeling-module/src/occurrence.rs`), so it keeps
its meaning when the parts are renamed, moved or built anew. Of all this only
the paths of the hidden ones are saved, per user (`saved-format.md` section
6). The build leaves them out of what it draws, but not out of what joints and
patterns read (`Occurrence::shown_source`).

## icara mapping

Existing: `panel` (Insert, Move, Joint), `segment_button` (motion type),
`pill_button` (Flip, empty state actions), `collapsible_panel` (Parts),
`captioned_group` + `labeled_button` (Assemble group), `shield`, theme colors.

NEW (shared with other specs): `dialog_footer`, `value_field`,
`selection_field`, `prompt_line`, `tree_row`, `file_row`, `thumbnail`,
`context_menu`, `empty_state`, `tooltip`.

NEW (this spec):
- The document picker: the project tree plus preview used inside the Insert
  dialog (`crates/assembly-workspace/src/picker.rs`, not in icara).
- Viewport side (render and update nodes, not icara): manipulator arrows,
  rings and center handle, snap point markers and triad preview,
  error tint for conflicting joint previews.

## Phasing

Phase 1 (smallest version that feels right):
- Insert dialog with project tree, thumbnails, preview, self and cycle
  exclusion, smart initial placement.
- Manipulator with translate and rotate, Insert and Move drafts with fields.
- Joints Rigid, Revolute, Slider on face centers, circle centers and edge
  midpoints, with offset, angle, flip, conflict message.
- Ground (auto first, toggle), pin glyph.
- Joints rows, Parts panel link rows, component then face
  selection, first-time empty state.

Phase 2: dragging parts (section 7), dropping documents from Projects
(section 8), Cylindrical, Planar and Ball joints, joint limits, local axes for
the manipulator, `Replace with...`, free-part markers.

Phase 3: in-context modeling on inserted geometry, motion studies, contact
sets.

Not built yet: local axes for the manipulator and `Replace with...`.

Built since: exploded views (section 12), patterns of placed parts (section 13), flexible
sub-assemblies (section 14), motion links (section 15) and a parts list
with CSV export (section 5).

Out of scope: inserting from other projects (Notes.md: assemblies only work
inside one project).

## Acceptance criteria

Debug messages: `msg insert:<doc index>` (opens the dialog with
that row selected), `msg joint`, `msg jtype:<rigid|revolute|slider|cylindrical|planar|ball>`,
`msg ground`, `msg move`. Snap picks use `move`/`press`/`release` in the
viewport, `dump` must log snap under cursor, joint fields, and grounded parts.

1. In a project with an assembly A and a part B, open A, `msg insert:0`, `shot`:
   the dialog shows the project's tree with thumbnails, and A itself is grey.
2. Insert B, Accept: the Parts panel shows `B` with a link badge and a pin.
   `msg undo` removes the row and the part.
3. Insert B a second time: it is placed next to the first (bounding boxes do
   not overlap, check via `dump`), and the rows read `B` and `B 2`.
4. `msg move` on B 2, drag the X arrow 100 px: the X field changes, Cancel
   restores the position.
5. `msg joint`, hover a circular edge of B 2: a filled snap marker at the
   circle center is visible. Click it, then a circular edge of B: B 2
   moves so the snaps coincide (`dump` positions).
6. `msg jtype:revolute`, Accept: the Joints panel shows `Revolute 1`, `dump`
   lists it with both snaps, and hovering the row highlights both parts.
7. A joint between two grounded parts: Accept is greyed and the message is
   visible with `Unground`, a click on which lets the first part move.
8. Fresh empty assembly, `shot`: the empty state with `New part` and `Insert`
   is centered in the viewport. After adding a part it is gone.
9. First click on an inserted part selects the part (Parts row highlighted),
   the second click on it selects a face (`dump` selection kind).
10. No screenshot of an assembly document shows `Fix in place`, `Fasten`,
    `Dist`, or `0 0 0 Apply` controls.

## Decisions

Every recommendation below was accepted.

1. Moving a free part: edit the insert's placement (no new row) or add a
   `Move` row to the timeline (Fusion captures positions as timeline steps)?
   Recommendation: edit the placement, so the timeline shows design intent,
   not every nudge.
2. Auto-ground the first insert? Recommendation: yes, only when the document
   has no own parts, with the toast offering `Unground`. (Now the first part
   of any assembly, and its Insert dialog says so, section 4.)
3. Should joint motion drags (spinning a revolute part) persist? Recommendation:
   no, session-only preview in phase 2, a saved "rest position" comes with
   joint limits later (left out of section 9). (Replaced by section 7.)
4. Which part moves in a joint: first pick (Fusion) or second pick?
   Recommendation: first pick, as Fusion, with the grounded exception above.
