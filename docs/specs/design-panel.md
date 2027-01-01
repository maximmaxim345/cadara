# Design panel, Parts panel, document title

Scope: the left column of the part view in `docs/mockups/modeling.png` and
`extrude.png`: the document title box, the `Design` timeline panel, the
`Parts` panel, and how feature dialogs sit next to them.

Builds on work in progress: drafts (session-only feature being created or
edited, greyed row at the insert position, one undo entry on Accept, editing
rolls the model back to the step) and autosave. This spec does not redesign
drafts, it defines how the timeline shows them.

Replaces from the current prototype (`a0.png`, `b2.png`, `d2.png`): the
always-visible title text box, the pill-shaped outlined rows, the `up`,
`down`, `x`, `Edit sketch` button row, the rename text box under the tree, the
target glyph used as visibility toggle, and the disconnected dot, bar and `↳`.

## Layout

Placement follows `modeling.png`: a single left column, 16 px from the window
edge and 12 px below the header band, width 300 px (min 240, max 360 later
with a drag handle). Title box, then Design, then Parts, 10 px apart.
Sections and then Views sit between Design and Parts, each once it has a
row (`section-measure.md`, `named-views.md` section 1). The
Parts panel takes the remaining height and scrolls. Design grows with its
content up to 55% of the column height, then scrolls.

Design scrolls to a step on its own, only as far as it takes to show the whole
row: when the step's dialog opens, new or edited, when a face, edge or other
thing it made is picked in the view, and when the arrow keys select it. It does
so once per pick, not for a hover, and not while a finger or the mouse button
is down in the tree, so the tree stays where the user scrolls it. The opened
drawer starts at that step.

```
 ┌──────────────────────────────┐
 │ 6 cylinder inline engine     │  title box: plain text, wraps to 2 lines
 │ motor block              ⌄   │  grey chevron, darker on hover
 └──────────────────────────────┘
 ┌──────────────────────────────┐
 │ Design                    ⌃  │  serif heading, 1 px rule below
 ├──────────────────────────────┤
 │ ●                            │  origin dot (start of history)
 │ ├ ▱ Plane 1            (o)   │  tick from rail to icon
 │ │ ─────────────────────────  │  hairline separator, starts at icon
 │ ├ ✎ Sketch 1           (o)   │
 │ │ ─────────────────────────  │
 │ ├ ⇈ Extrude 1                │  body-producing: no eye
 │ │ ─────────────────────────  │
 │ ├ ✎ Sketch 2           (ø)   │  hidden: struck eye always shown
 │ │                            │
 │ └→                       ⠿   │  cursor: rail bends into an arrow, grip
 │   ⇈ Extrude 3                │  rolled back: grey ink, no rail
 └──────────────────────────────┘
 ┌──────────────────────────────┐
 │ Parts                     ⌃  │
 ├──────────────────────────────┤
 │   ◇ Part 1             (o)   │
 │   ◇ Part 2             (o)   │
 └──────────────────────────────┘
```

Feature dialogs (`extrude.png`) sit immediately right of the column, 12 px
gap, top aligned with the title box, width 360 px. They never open on the far
right of the window. The draft row in the timeline and the dialog are then
side by side, which is what makes "inserting at the cursor" readable.

```
 [title      ]  ┌ Extrude ──────────────┐
 [Design     ]  │ Depth      [ 10 mm  ] │
 │ ├ ⇈ Extr 3   │ [Add|Subtract|New body]│
 │ └ ⇈ Extr 4 ◀─┤ (draft row, greyed)   │
 [Parts      ]  │ [ Cancel ][ Accept  ] │
                └───────────────────────┘
```

## The rail

- One continuous 1.5 px `OUTLINE` line in the left gutter (x = 14 px inside the
  panel body). It is drawn as one widget, not per row, so dot, line, ticks and
  arrow always join.
- Top: 8 px filled dot at the rail start, 4 px above the first row. The dot is
  the document origin and takes no hover or click.
- Each active row gets a 6 px horizontal tick from the rail toward its icon,
  vertically centered on the row (the `├` in the sketch).
- Cursor: after the last active row the rail turns 90 degrees right into a
  10 px arrow (`└→`, exactly as drawn in `modeling.png`). A six-dot grip `⠿`
  sits right-aligned on the same line. The cursor row is 24 px tall.
- Rows below the cursor (rolled back) have no rail and no tick.
- While a draft exists, the cursor line is replaced by the draft row: the rail
  ends in a `└` corner into the draft row's tick and the arrow and grip are
  hidden (`extrude.png`, `Extrude 4`). The draft row sits at the cursor
  position, so new drafts insert where the cursor was.
- Empty document: dot, then the cursor directly under it, then the placeholder
  text "Click a plane, then Sketch" ("Tap" after a finger) in `DIMMED_INK`.

Convention: rollback marker (Fusion 360 timeline marker, SolidWorks rollback
bar), drawn vertically as the mockup does.

## Row anatomy and states

Row height 32 px, icon 18 px, name 14 px sans, eye 20 px hit target at the right
edge. Separator: 1 px hairline, color between `PANEL` and `OUTLINE`
(`SEPARATOR`, NEW), spanning from the icon's left edge to the right padding.
No outline, no rounded box, no pill around rows.

| State | Visual |
|---|---|
| normal | `INK` icon and text, transparent background |
| hover | `HOVER_FILL` background over the full row width (rail excluded), 6 px radius |
| selected | `ACTIVE_FILL` background, same shape. The step's result highlights in the viewport |
| hover + selected | `ACTIVE_FILL`, slightly darker |
| draft | icon and text `DIMMED_INK`, name in italics, no eye, not selectable or draggable |
| being edited | the row itself becomes the draft: greyed, italic, rail ends at it, rows below are rolled back while the dialog is open |
| rolled back | icon and text `DIMMED_INK`, no rail tick. Still selectable, editable, renamable, reorderable |
| error | `DANGER` (NEW color, muted red) `!` badge overlapping the icon's bottom right, name stays `INK`. Tooltip shows the error text (`StepError`), and a finger's tap on the badge shows it for 3 seconds without selecting the row. Steps after it build on the last good model |
| hidden | struck eye shown permanently, name stays `INK` (hiding is not suppressing) |
| disabled (another draft open) | whole panel 60% opacity, hover shows only the tooltip "Finish or cancel Sketch 2 first" ("Press Accept or Cancel in Fillet 1 first" for a step dialog) under the hovered row, like an error's |

## Eye toggle

- Glyph: outline eye (open) and eye with a diagonal slash (hidden), drawn as in
  `modeling.png`, 20 px, `INK`. No circle, no target.
- Shown on rows whose output is reference geometry: sketches, datum planes,
  axes and points. Body-producing features (extrude, fillet, ...) have no
  eye, because body visibility lives in the Parts panel (as in the mockup).
- Visible state: eye shown always (mockup), not only on hover.
- Click toggles visibility only. It never selects the row, never starts a drag,
  never creates an undo entry.
- Rolled-back rows keep the eye but it is `DISABLED_INK` and inert.
- A sketch hides once a built step builds from its regions or curves
  (Extrude, Revolve, Sweep profile and path, Loft sections, Coil
  profile, Rib and Contour flange curves), like in
  Fusion. Its eye shows it again and that choice sticks, also when another
  step uses it later. Hiding it again returns it to that default.
- A step dialog shows the sketches it reads while it is open without
  opening their eye, and rolling back above the using step shows the
  sketch.
- What the user showed or hid (steps, parts, assembly instances) is saved
  per user in the document's `PersistentUserData`, outside undo like the
  camera (`saved-format.md` section 6), and copied into the session
  (`SessionData::step_visibility`, `hidden_parts`,
  `AssemblySession::hidden`) when the document opens.

## Interaction rules

Mouse:
- Click row: select it (replaces the selection). Ctrl/Cmd+click adds the row
  to the selection or takes it out, Shift+click selects every row from the
  last one clicked to this one, across the rollback marker too. Click empty
  panel space: clear the step selection.
- Selecting rows releases what is picked in the view, as a pick in the view
  ends the row selection. While Measure is open its picks stay.
- With several rows selected Suppress, Show, Hide, Delete and Group into
  folder act on all of them. What takes one step (Edit, Rename, Roll back to
  here, the plane a new tool starts from, the actions of the suggestion bar)
  needs exactly one row selected. A new Pattern copies all of
  them (`steps.md`). The suggestion bar then
  reads "3 steps selected" and offers nothing. A drag moves the row under
  the pointer alone, whatever is selected. The view highlights what every
  selected step made.
- Double-click row: edit the step (opens its draft dialog, rolls back to it). A
  sketch opens in sketch mode. Double-click a rolled-back row edits it too.
- Two entries of the menu say in a second line what they do, as their names
  don't: `Roll back to here` "Builds only up to this step" and
  `Suppress` "Leaves it out without deleting it".
- Right-click row: select it alone (if not already in the selection) and open
  the context menu.
- A step or folder row and a row of the Parts panel show a small grey `⋮`
  while the mouse is on them. A click on it opens the menu of a right click on
  that row, below the button. The press itself is no click on the row and
  starts no drag, and the menu selects the row as a right click does, because
  its actions work on the selected rows.
  - It stands at the end of the name, left of the error or warning sign and of
    the eye or a folder's count, which all stay where they are. It takes no
    room while the mouse is elsewhere. A long name ends before it as long as
    it shows, and nothing in the row moves.
  - A row shows none while its name is typed, while a dialog keeps it from
    opening a menu and while a click on it picks it for a field.
  - Tab doesn't stop at it, as Space opens the menu of the row with the ring.
    A finger gets no button, it has the long press.
- Press on a row and move more than 4 px vertically: start a reorder drag (see
  below). Less than 4 px is a click.
- Press on the grip `⠿` or the arrow and drag: move the cursor. It snaps to the
  gaps between rows and moves live (model rebuilds while dragging). Release
  commits the position (session state, no undo entry, as today).
- Hover a row: the step's output highlights in the viewport. The faces the
  step made tint like a face under the pointer, a shown sketch draws its
  curves and regions hovered. A selected row keeps its step highlighted
  while the pointer rests on no other row. A selected face keeps its
  selection tint, and while a dialog is open no row highlights. A row
  whose step goes away or moves while the pointer rests on it (Delete,
  Undo, Redo) stops highlighting until the pointer enters a row again. The
  highlight only draws: it builds and meshes nothing and leaves the ray
  traced picture as it is.

Touch:
- A tap selects the row alone. `Select more` in the row menu (a long press)
  makes each following tap add a row or take it out, and a tap on a folder
  row its steps.
- While that is on, the head of the Design panel reads "3 selected" in place
  of its title, with `Actions`, which opens the menu of the selection, and
  `Done`, which ends it and keeps the rows selected. A long press on a row
  opens the same menu, adding the row first when it is not selected.
- Choosing an action in that menu ends it too. A tap outside the panel or
  Esc ends it and clears the selection, and so does opening a dialog. A
  press anywhere inside the panel keeps it on, and so does a scroll, a pinch
  or a long press outside it.

Context menu (NEW `context_menu`), items in this order, disabled items shown
greyed with no tooltip needed:
1. `Edit` (Enter)
2. `Rename` (F2)
   On the row of an imported file `Replace file…` follows
   (`attachments-and-step-import.md`)
3. `Show` / `Hide` (only for eye rows) (H)
   On a sketch's row `Export DXF…` follows (`export.md`), greyed while suppressed
4. `Roll back to here` (moves the cursor to just after this row) and `Roll to
   end` when the cursor is not at the end
5. `Select more` (only at touch density, and not while it is on)
6. separator
7. `Group into folder` (Ctrl/Cmd+G, see Folders)
8. `Suppress`, or `Unsuppress` on a suppressed step (see Suppress)
9. `Delete` (Delete / Backspace)

The menu scrolls when the window is too short for all its rows.
With several rows selected the menu shows items 3, 5, 7, 8 and 9. It reads
`Hide` while one of the steps with an eye shows, and `Suppress` while one
is not suppressed, so mixed ones end alike.

Keyboard (only while the Design panel has focus, which a click in it gives,
and never while a text field is focused):
- Up / Down: move selection. Shift+Up / Shift+Down: grow or shrink it.
  Enter: edit. F2: rename. Delete: delete. Esc: clear selection. H: toggle
  visibility. Folder rows take these keys too (see Folders).
- Ctrl/Cmd+Z / Ctrl/Cmd+Shift+Z keep their global meaning.
- What Tab and F6 add is under Keyboard below.

Inline rename:
- F2 or `Rename` swaps the name label for a text field of the same size and
  position, text fully selected. No separate rename box anywhere. The tree
  scrolls to the field when its row is out of view.
- Enter or clicking elsewhere commits (one undo entry named "Rename Sketch 1").
  Esc reverts. Empty or whitespace-only names revert.
- Holding another row opens its menu without ending the edit. Choosing
  Rename or Group into folder there keeps the name being typed before
  editing the other row or the new folder. Opening Material and color from
  the Parts panel also saves the name, even if the dialog is cancelled.
- Duplicate names are allowed (Fusion allows them). A new step counts past
  the highest number in use for its label. If a rename took 4294967295, it
  uses the first free number starting at 1.

Reorder drag:
- The dragged row follows the cursor, held at the height it was picked up at
  (a finger holds its middle), and draws over the panels, faded to 70% over
  the panel color so what it covers does not show through. Its own row keeps
  its place until the drop. A 2 px `ACCENT` insertion line shows between
  rows at the drop target, over the dragged row.
- A drop target that would put the step before a step it depends on, or put a
  dependant before it, shows the line in `DANGER` and the drop is a no-op. A
  notice above the suggestion bar says why ("Extrude 1 uses Sketch 1, so it
  must stay after it.") and goes away after its time like every notice
  (`history::notice_time`). The rows stay where they are.
- An Extrude of faces uses the steps that made those faces. The sketch
  offered when the dialog opened can move past it or be deleted freely
  unless the Extrude also uses it through another pick.
- Dropping below the cursor is allowed, the step becomes rolled back.
- Esc during a drag cancels it. One undo entry per successful drop.

Delete:
- Deleting a step that others depend on opens a small confirm dialog: "Delete
  Sketch 1? Extrude 1 and Fillet 2 use it and will show errors." with
  `Cancel` and `Delete`. Independent steps delete without a prompt (undo is
  the safety net). One undo entry for the whole deletion, multi-selection
  included. Several steps ask once, and only when a step outside the
  selection depends on one of them: "Delete 3 steps? Extrude 4 uses them
  and will show errors." A long warning scrolls above the buttons.
- A step that acts on the body without naming it (a Subtract, a Hole, a
  Shell, a Fillet of the whole body) depends on the deletion when every step
  before it that makes a body goes or depends on it. An Import counts as
  a body for both deleting and moving steps. A cut must stay below its
  only Import, even when the cut uses a sketch on a world plane.
- A Lid depends on the step that opened its rim, though it only picks the
  face around the opening: a Shell, else a Subtract drawn inside the rim, else
  a Hole. A Subtract or a Hole counts only on an Extrude of one outline, as
  a body drawn with its opening or imported stays open without them. When
  several did, it depends on them together. The same holds for dragging.

Drafts and the panel:
- While any draft is open, the panel is in the disabled state above: no select,
  edit, drag, rename, delete, or cursor drag. The eye still works. This fixes
  "editing Extrude 1 while in Sketch 1 breaks the UI" by making it impossible.
- Esc in the draft dialog cancels the draft unless it has changes, and
  restores the cursor position from before the edit.

## Keyboard

Tab and F6 reach the panels between the title box and the suggestion bar, each
as one part of the page (`ux-core.md` section 6.5). This holds for the Design,
Sections, Parts and Parameters panels of a Part and for the Parts, Joints,
Sections and Parameters panels of an Assembly.

- The ring starts on the selected row, without one on the row it was on last,
  else on the first. Up and Down go from row to row and to the panel's own
  buttons, like its title with the chevron, `+ Parameter` or `+ Insert`.
  Home and End go to the first and last. The list scrolls along.
- Tab and F6 only pass a row: it shows the ring, and what is selected in the
  panels and picked in the view stays. Up, Down, Home and End select the row
  they lead to, as by a click, also where the ring can't go further. In the
  list of a dialog, like the Insert picker, Tab selects the row too.
- Space, Enter, the menu keys, F2, Delete and H act on the row with the ring
  and select it first, whatever was selected before.
- Enter does what a double-click does: it edits a step, joint, section or
  parameter, renames a part of a Part and opens a part placed in an Assembly.
- Space, Shift+F10 and the Menu key open the row's menu under it with the ring
  on its first entry. The menu has everything the row can do, so its eye and
  its other buttons are no stops of their own. After the entry ran the ring
  is back on the row.
- F2 renames, Delete or Backspace deletes and H hides or shows, where the menu
  of the row does that too, else they do nothing and never act on another row.
  A step or parameter others use asks first.
- When its row is gone, or renamed, the ring goes away. The next Tab goes on
  with the row after it.
- While a dialog's field takes rows, like Combine or a Pattern, the ring only
  passes the rows, and Space and Enter pick them. While Measure is open the
  same holds for the Parts rows, and the arrow keys still select in the Design
  tree.
- Esc takes the ring and leaves what is selected.
- After a click in the Design tree its keys work as above without a ring, and
  Space opens the tool search. After a click in Parts F2 and H do.
- Moving a step stays a drag.

## Suppress

Suppress takes a step out of the model without deleting it (Fusion and
Onshape convention).

- The row menu offers `Suppress`, and `Unsuppress` on a suppressed step
  (`StepMessage::Suppress`). It acts on the selected rows, several of them
  in one undo step.
- Suppression is part of the design: a flag on the step
  (`Step::suppressed`, `ModelingTransaction::Suppress`) in the document's
  `PersistentData`, saved with the project, one undo step per toggle
  ("Suppress" or "Unsuppress"), named in the Undo and Redo tips ("Undo
  suppressing Extrude 1") and the two finger undo notice.
- The walk skips a suppressed step. Later steps that read its geometry fail
  as after a Delete of it (warnings, Pick again), with an error naming it
  ("Sketch 1 is suppressed.", `StepError::suppressed`), and build again on
  Unsuppress with their references intact, unless an edit meanwhile picked
  their inputs again. A pick on a face or edge of a suppressed or deleted
  step is never repaired from its neighbors or position onto another step's
  geometry (`docs/specs/naming.md` section 10).
- The row stays at its place in the timeline, drawn in `DIMMED_INK` with
  its name struck through, also when rolled back. It keeps hover, select,
  rename, reorder, roll back and delete. It has no eye and no error badge.
- A suppressed sketch, datum or image draws nothing in the view, like a
  hidden one, and a new step never binds to a suppressed sketch. A sketch
  used only by suppressed steps shows by default, and a new Extrude,
  Revolve or Sweep picks its only region (`seed_only_region`).
- A new step never takes the part number of a suppressed body. A new
  Extrude picks its mode as if suppressed bodies were missing
  (`Draft::body_before`), an edited one counts them, so a cut stays a cut after Unsuppress.
- The Delete prompt leaves suppressed users out.
- The rollback marker may sit after a suppressed step, the walk stops there
  as usual.
- Double-click edits a suppressed step: its draft builds and previews as if
  it were not suppressed, and Accept keeps it suppressed. The suggestion
  bar offers no Finish and extrude for a suppressed sketch. Suppress is not
  offered while a draft or sketch is open.

## Folders

A folder holds adjacent steps under one name, so a part with many steps
stays readable. It changes nothing about the model: grouping, ungrouping,
renaming and collapsing never move a step and never change what builds.
How folders are stored, and what two people get who change them apart, is in
`saved-format.md` section 18.

Making one:
- `Group into folder` in the row menu, or Ctrl/Cmd+G, puts the selected
  steps and every step between the first and the last of them into a new
  folder. One selected step makes a folder of one. The folder is named
  "Folder N" with the lowest free number, opens, and its name opens for
  renaming. Making it is one undo entry, naming it another.
- When the selection holds all steps of exactly one folder and steps beside
  it, those steps join that folder and it keeps its name.
- Steps the selection takes out of another folder leave that one. A folder
  left without steps is gone.
- There are no folders inside folders: `Group into folder` is greyed while
  steps of one folder lie on both sides of the selection, and while the
  selection is exactly one folder.
- The rows a press reaches with Shift or Ctrl/Cmd include folder rows, each
  standing for all its steps. Shift+Up and Shift+Down take a collapsed folder
  as one row and an open one step by step.

The row:
- It stands above its first step and shows a triangle, the folder icon, the
  name and the number of steps. The rail passes it with a tick, and the rows
  of its steps are indented 14 px while it is open.
- A click on the triangle collapses or opens it. A collapsed folder with a
  failed step shows the error sign, else with a warning the warning sign,
  and its tip gives the step and its text. An open one leaves the signs to
  its steps.
- A click elsewhere on the row selects all its steps, like Ctrl/Cmd+click on
  each. Double click, `Rename` and F2 rename it.
- It draws rolled back when all its steps are, and struck through in
  `DIMMED_INK` when all are suppressed.
- Hovering it highlights nothing in the view.
- Its menu: `Rename`, `Collapse` or `Open`, `Show` or `Hide` (only with a
  step that has an eye), `Roll back to here` (after its last step) and `Roll
  to end`, a separator, `Suppress` or `Unsuppress`, `Ungroup`
  (Ctrl/Cmd+Shift+G), `Delete`.
- Keys: Up and Down stop on it like on a step, Left collapses it and Right
  opens it, Left on a step inside goes to its folder. H, Delete and F2 act
  on it.

What acts on all its steps:
- `Suppress` and `Unsuppress` are one undo entry, named in the tips ("Undo
  suppressing Bolt holes").
- `Show` and `Hide` set the eye of each step that has one, in one saved
  change of this user and outside undo like every eye (see Eye toggle).
  Bodies stay with the Parts panel.
- `Ungroup` removes the folder and keeps the steps where they are.
- `Delete` deletes the steps, and the folder with them, as deleting several
  selected steps does, in one undo entry.

Collapsed or open:
- Which folders are collapsed is this user's own state, saved in
  `PersistentUserData::collapsed_folders` outside undo. A folder is open
  until its user collapses it.
- A folder stays open without changing that choice while the rollback marker
  or an open draft stands inside it, while its name is being edited, and
  while a step inside made a face, edge, region or datum selected in the
  view, so the marked row shows. Selecting a row in it releases that pick,
  and the folder stays open while one of its rows is selected. Its triangle
  is greyed meanwhile. After that it is as the user left it.
- A step that fails marks a collapsed folder and does not open it.
- A folder that collapses with only some of its steps selected takes them out
  of the selection, so no action reaches a row that does not show. One with
  all of them selected stays selected.
- A folder the marker is dragged out of stays open until the drag lets go.

The rollback marker:
- It stands inside a folder only between two of its steps. Above the first
  and below the last step it stands outside. Dragged along the tree it jumps
  over a collapsed folder.
- A new step goes where the marker stands, so it joins a folder only when
  the marker stands inside it.

Dragging:
- A step dropped between two steps of an open folder joins it. At the ends
  the row under the pointer decides: over the lower half of the folder row
  or the upper half of the first step it lands first in the folder, over
  the lower half of the last step last in it, and past them outside. The
  insertion line starts at the indent when the step lands inside. So a drop
  that leaves the order alone still puts a step into a folder or takes it
  out.
- A step dropped on a collapsed folder lands above or below it.
- Dragging the folder row moves all its steps as one, in one undo entry
  ("Undo moving Bolt holes"). It follows the rules of a single step: no step
  goes before one it uses or after one using it, with the same red line and
  notice. A folder can't land inside another: the line is red and the notice
  reads "A folder can't go inside another folder." Over the lower half of
  that folder's last step it lands below it.
- By finger all of it starts with a long press, as for a step.

While a draft is open the folder rows are fixed like the other rows, only
the triangle works.

## Panel translucency

- Panel background: `PANEL` at 85% alpha (NEW `panel_translucent_style`), the
  outline stays fully opaque 1.5 px. The model shows faintly through, as in
  `modeling.png` where the engine is visible behind the Parts panel.
- Applies to the title box, Design, Parts and feature dialogs. The header band
  and tab strip stay opaque.
- No blur (iced has none cheaply). If readability suffers over dark geometry,
  raise alpha to 90%, never lower than 80%.
- Clicks on the panel never reach the viewport (existing `icara::shield`).

## Parts panel

Definition shown to the user: a part is one connected solid. The panel lists
every part that exists at the cursor position.

- One extrude in Add mode of two disjoint regions on an empty document yields
  two parts (Part 1, Part 2). This matches Fusion 360, which makes a body per
  disconnected lump.
- A later Add feature that joins two parts merges them into one. The merged
  part keeps the name of the part created first. The other name disappears.
- `New body` always creates a new part even when touching others. It stays
  that part, with its name, whatever later steps do to it, also
  when it was made from or up to a face of another part or from the same
  sketch region (projects saved before module version 3:
  `saved-format.md` section 11).
- Subtract that splits a part into disjoint pieces yields the original name
  for the piece with the oldest faces and new default names for the rest.
  The oldest faces stay with one piece when a dimension changes, where the
  largest piece could flip (`materials.md`, open question 3).
- Split leaves the original name on the piece in front of its plane and gives
  the others new default names (`split.md`).
- Names persist across rebuilds as long as the part traces back to the same
  originating feature. Default names are `Part N`, N counting up per document
  and never reused.

Row: 32 px, cube glyph (outline isometric cube, as in the mockup), name, eye.
Same separators and hover/selected fills as the Design rows. No rail.

Rules:
- Click row: select the part (whole body lights in the viewport,
  its faces softly so their shading stays, inside the selection's outline). One row at a time,
  Ctrl/Cmd and Shift change nothing. Esc, a click on empty space in the view or a
  click on a face or edge there ends the selection, the face or edge taking
  its place. A click with Shift or Ctrl/Cmd held adds the face or edge to
  the selected part. A part matches by its body, so of two bodies whose
  faces share names only the selected one highlights.
- Hover a row: the part's faces tint like a face under the pointer, as for
  a hovered Design row. A selected face or part keeps its selection tint, a
  hidden part shows nothing, and while a dialog is open no part
  highlights. The highlight only draws: it builds and meshes nothing.
- The Design and Parts panels share one selection: a click on a row of one
  ends the selection in the other, so only one panel shows a selected row
  and Delete acts on it.
- Click a body in the viewport with nothing else armed: selects its face (see
  sketch spec), and the owning part row gets a light hover fill so the user
  sees which part the face belongs to.
- Eye: hides the part in the viewport and excludes it from picking, its
  selected faces and edges leave the selection (`picking.md`). Kept per
  user in the document's `PersistentUserData`, no undo entry (see decision 2).
- F2 / double-click the name / context `Rename`: inline rename, same rules as
  Design. Renaming a part is undoable.
- A part keeps its name and its eye when its body gets another id, the way
  a Move finds the body it picked: a copy made by a body Pattern keeps them
  when a step on its source moves above the Pattern, and a part keeps them
  when a line of its profile is drawn again (`naming.md` section 16).
  Export names the part the same way.
- The cube glyph is filled with the color of the part's material, a near
  black one a little lighter so its lines stay readable. A part without a
  material has the color its imported file gives it, else an outline. The tip
  of the row names the material and its density ("PLA, 1.24 g/cm³", "No
  material", "No material, color from gearbox.step").
- The tip of a row here, in Design and in an Assembly's Parts and Joints
  opens right of the panel at the height of its row, so it covers no row
  (`icara::row_tooltip`). Where the window has no room there, as on a phone,
  it opens above its row.
- Context menu: `Rename` (F2), `Material and color…`, `Show`/`Hide` (H), `Isolate`,
  `Flat pattern` (`flat-pattern.md`) and `Export…`. A right click, a click on the row's `⋮` or a long press also
  selects the row, so F2 and H act on it. `Material and color…` opens the Material dialog (`materials.md` section
  1) for the parts picked with this one, or for this one alone when it is
  not among the picked ones. It is greyed while a step or sketch is open.
  `Isolate` hides every other part and shows this one, kept like the eye.
  While this part is the only one shown it reads `Show all` and shows every
  part again. It is greyed while the panel lists one part.
- Empty state: "No parts yet" in `DIMMED_INK`.
- Parts of rolled-back geometry are not listed (they do not exist at the
  cursor).

## Parameters panel

- A click or a double click on a Parameters row's value opens the row with
  the value selected, a double click elsewhere on the row with the name
  selected, and Tab from the name selects the value, so typing replaces it.
  Tab and Shift+Tab in the value go back to the name.
- F2 opens the selected row with the name selected. Selecting a step or body
  of a Part, or a part or joint of an Assembly, takes the selection from the
  parameter, and the other way around.
- Enter in the name moves on to the value while the value can't be saved
  yet, as in a new row, and else saves the row. Enter in the value saves it.
- A new row's fields read Name and Value. Enter or a press outside closes it
  while both are empty. A value without a name stays, and the row says "Enter
  a name."
- Tapping + Parameter finishes the previous row before starting a new
  one. If the row has an error, it stays open with the error instead.
  Holding or dragging on + Parameter leaves the edit alone. Choosing
  Rename from another row's menu saves the current row first, or leaves
  it open with its error so typing can continue. The panel
  scrolls a new row into view even when the keyboard is already open.
  The user can then scroll away and back without losing the edit.
- What more typing can mend (no value yet, a name that is a unit or taken
  so far) shows under the row in red only once Enter or a press outside it
  tried to save it, and goes away with the next key. Every other error
  shows while typing.
- The rule for a number typed without a unit: either the size that is built is
  the one the number means in the document's unit, or a line under the field
  says how it is read. Where a formula takes only a count, like `n` in
  `n * 5 mm`, the number means that count and needs no line. The rule holds
  for a formula with every plain number in it, whatever unit the document had
  when it was typed.
- A value without a unit shows the unit the step inputs and other
  parameters reading it take, directly or through more parameters: "30 mm",
  "(width / 2) mm". It shows the document's unit when nothing reads it. It
  shows none
  - when a reader takes a count, as in `n * 5 mm`,
  - when a reader multiplies or divides several parameters without a unit,
    as in `width * n`, or divides a plain number by it, as in `600 / width`,
    because nothing says which one is the length,
  - when it divides a value with a unit, as `height` in
    `width / height * 10` with `width` at 2 in. After a switch the row then
    says "read as 1 mm" beside the 1,
  - when readers take different units,
  - when nothing reads it and the units changed since it was typed.
- A number in another unit than the document's shows its value beside it:
  "30 mm", "= 1.1811 in" after a switch to inches. A formula shows its value
  in the document's units, as always.
- A value without a unit or a name typed into a row, like `2`, `-2`, `1/2`
  or `1 + 1`, is in the document's unit for every reader, also for those
  typed before a switch. Where a reader would take another unit, the row
  stores the document's with it, "2 in", "1/2 in" or "(1 + 1) in", and
  the line says "Stored as 2 in, as older steps take a length here."
  - Under a written number, as in `n * 5`, it may be a count, which the app
    can't tell. It is stored as a length too, and the line adds "For a count
    type 5 mm.", which builds what a plain 5 did.
  - A formula that writes its own unit after the name, like `width mm`, can't
    read `2 in`. The row then stores the number in that unit and shows
    "50.8 mm", "= 2 in". The line says "Stored as 50.8, as older steps read
    this number in mm."
- Where it may be a length or a count the text is stored as typed: among
  several parameters, and as a divisor. The line says "As a length, older
  steps read this as 5 mm. Type 5 in for inches." Where every formula fails
  on 5 in it says "Type 127 for 5 in.", and it suggests nothing where no text
  is right for every reader.
- "Without a unit older steps read this as 5 mm." stands under a formula
  without a unit, like `width / 2`, and where no text fits all readers, like
  a parameter an offset and an angle both read: 1 stays 1° for the angle and
  is 1 mm for the offset.
- A typed unit always counts as typed. Where a formula can't take it, the
  line says "Older steps read this number in mm. Type 50.8 for this size.",
  or "Some formulas take only a number without a unit here."
- A row opened and left with its text unchanged saves nothing.
- The names sit in a column as wide as the widest of them, at most 90 px,
  past which a name ends in an ellipsis and its tip shows it whole.
- When a row changes its name and formula together, the old name in that
  formula follows the rename too. A formula that would then read itself
  shows the error before the row can be saved.
- A rename that would make the expressions reading the parameter too long
  (`saved-format.md` section 11) says so under the row and can't be saved:
  "Renaming “d” would make a formula too long. Try a shorter name."
  Deleting a parameter whose value would do the same keeps it. No question
  opens, and the notice "Couldn't delete “d”. Replacing it with its value would
  make a formula too long. Simplify the formulas that use it first." shows
  until its time is over or the next change.
  The same holds for an assembly, its overrides, the inline parts reading
  its parameters and the open dialog.
- In an inline part a rename and Delete reach the values its placements set
  too, and a name of the assembly one of them reads can't be taken
  (`assembly.md` section 11).
- How Parameters folds when the column is short, and what it shows without
  a parameter, is in `ux-core.md` section 5.1.

### Parameters in a number field

- A number field of a dialog takes names and formulas. While a name is typed at
  its end, the parameters it begins stand in a list under the field with their
  values, and Tab takes the first.
- The field being typed into shows a small grey `fx` at its end, between the
  text and the unit. A click on it opens the same list with every parameter, a
  second click or Esc closes it. The field keeps the focus, its text and its
  caret.
- A click on a parameter puts its name at the caret, in place of a selected
  text, and typing goes on behind it. Where a name is begun before the caret the
  list has only the parameters it begins, as while typing, and the picked one
  completes it.
- Without a parameter the list says "Add a parameter in the Parameters panel
  first."
- The `fx` never cuts the text. Where the text needs its room, a formula keeps
  the `fx` in place of the unit, as its value stands beside the field with the
  unit, and a plain number keeps the unit and goes without `fx`. So does a number
  in the narrow box beside a long label.
- A field at touch density has no `fx`: a button for a finger leaves the number
  no room in the box. The value boxes in the view and the rows of the Parameters
  panel have none either, as they show no list of names.

## Document title and its menu

Replaces the always-visible text input.

- Idle: the title box shows the document name as plain wrapping text (max 2
  lines, then ellipsis), 16 px, in a translucent outlined panel. No input
  chrome. A grey `⌄` chevron at the right end says that it opens a menu.
- In a session its small line ends with where the project's changes stand,
  such as "Assembly · Up to date" (`sessions.md` section 5).
- Hover: `HOVER_FILL` background, and the chevron turns to ink. Nothing moves.
- Click (anywhere on the box): opens the document menu below the box, left
  aligned, same width:
  - `Rename` (F2 when the title has focus)
  - `Duplicate` (`duplicate.md`), not for a part modeled in an Assembly,
    which has `Move to own document` and `Show assembly` here
  - `Copy to project…` (`copy-to-project.md`), wherever `Duplicate` is
  - `Replace file…` for an Assembly imported from a file
    (`attachments-and-step-import.md`, Part 4)
  - `Length: Millimeters ▸` and `Angle: Degrees ▸`, submenus with every
    unit and a check on the one in use (Units of a document, below)
  - `New drawing` (`drawings.md`), greyed with the reason when there is
    nothing to draw
  - `Show lesson` while the running lesson is hidden (`lessons.md`)
  - `Export` (`export.md`) and `3D print` (`print.md`)
  - `History` (`history.md`), greyed with "Finish the sketch
    first" while a sketch is open. In History `Return to latest` takes its
    place, at `Present` `Close History`, and the title box's small line
    reads "Read only" after the kind or "in Table". Outside History it names
    the open branch there once the project has two ("Assembly · Tall",
    `branches.md` section 1)
  - separator
  - `Show in project` (switches to the Projects tab, reveals and selects the
    document)
  - `Invite…`, or `Session…` once the project is in one (`sessions.md`)
  - separator
  - `App settings…`, last, opens the settings of the app (`settings.md`).
    Everything above it is about this document
- Starting unit: `Length unit` under `New documents` in the settings of the app
  (`settings.md`), for every project, kept with the other settings
  (`saved-format.md` section 9). It starts at millimeters.
  - A new Part, a new Assembly and a Part made from a STEP file start in it.
    Undo takes the new document back in one step.
  - It never changes a document that exists, and switching a document's own
    unit never changes it. A duplicate keeps the unit of its original.
  - Angles always start in degrees.
  - A part modeled in an Assembly has the units of the Assembly instead.
- `Rename`: the text becomes an editable field in place, text selected. Enter
  or click away commits (undoable), Esc reverts. The tab label updates live.
- Double-click on the title is a shortcut for `Rename` (Finder and Fusion
  browser convention).

### Units of a document

- The unit of numbers shown and typed, in a Part and in an Assembly alike. A
  switch keeps the model as it is and is one undo step that saves the units
  and nothing else. Undo and History name it "Length unit: Inches".
- An Assembly shows every size in its units: joints, limits, positions,
  parameters, labels and value boxes in the view, Measure, Interference,
  Section and errors. Files are always written in millimeters.
- Parts modeled in an Assembly follow its units, also in their own tab and
  while edited in place. The menu of such a part switches the Assembly's
  units, and Undo in the tab that made the switch takes it back. Moved to
  its own document, the part keeps the units it showed.
- A part from another document keeps the units of that document. Placed in
  an Assembly, its overrides show and are typed in the Assembly's units, and
  editing it in place shows the part's own.
- A plain value of a step shows in the new unit: 25.4 mm reads "1 in".
- A formula keeps the unit it was typed in. While that is not the
  document's, the app shows it with that unit written after its plain
  numbers: `width + 5` typed in millimeters reads "(width + 5) mm" in an
  inch document, and `width + 5` again once the document is back.
- Accepting such a text unchanged saves nothing.
- A text still being typed in an open dialog keeps its value the same way,
  also when another tab, another person or Undo switches the units. A field
  still showing the stored value rounded keeps that value itself.
- A plain parameter has no unit of its own, so a new formula reads it in the
  document's unit: with `width` a plain 30 that older steps read in
  millimeters, `width` typed in an inch document is 30 in. The note under
  the field shows that.

## icara mapping

Existing: `collapsible_panel` (Design, Parts), `panel` (feature dialogs,
confirm dialog), `heading`, `icon_button` (chevrons), `pill_button` and
`segment_button` (dialog content), `shield`, theme colors `PANEL`, `INK`,
`OUTLINE`, `HOVER_FILL`, `ACTIVE_FILL`, `DIMMED_INK`, `ACCENT`.

NEW:
- `timeline`: draws dot, continuous rail, row ticks and the bent cursor
  arrow for a list of row heights plus a cursor index and draft flag.
- `tree_row`: icon, name, optional trailing widget, state enum (normal,
  selected, draft, rolled back, error, disabled), hover fill, no border.
- `eye_toggle`: open or struck eye glyph button with no chrome.
- `inline_text`: label that swaps to a same-size `text_input` on demand, with
  commit and revert callbacks.
- `context_menu`: right-click popup of items with shortcuts, separators and
  disabled items, closes on Esc or click outside. Its keys are in
  `steps.md`, Menus. A disabled item says why under its name, on as many
  lines as the reason takes.
- `dropdown_menu`: the same menu opened by a click on an anchor (not built
  yet, the title menu uses `context_menu`).
- `hairline` and `menu_separator`: hairline rule in `SEPARATOR` color.
- `panel_translucent_style` plus constants `SEPARATOR` and `DANGER`.
- `tooltip` style wrapper (iced `tooltip` with the paper panel look).

## Phasing

Phase 1 (smallest version that feels right):
- Rail widget, row states normal/hover/selected/draft/rolled back/error/hidden,
  separators, eye, translucency.
- Context menu with Edit, Rename, Show/Hide, Roll back to here, Delete.
- Double-click to edit, F2 inline rename, delete with dependency confirm.
- Remove the `up`/`down`/`x`/`Edit sketch` row and the rename box.
- Title as text plus menu with Rename and Show in project.
- Parts panel with disjoint-solid parts, eyes, rename. Name tracking may be
  positional in phase 1 if per-body identity is not ready (see decision 3).

Phase 2: drag to reorder with dependency check,
a description of the document, Duplicate, `Hide others` (built as
`Isolate`), panel resize handle, horizontal timeline option (Notes.md).

Out of scope: folders inside folders.

## Acceptance criteria

Driver checks use `msg`, `uimove`/`uipress`/`uirelease`, `shot` and `dump`.
New debug messages needed: `msg rename:<n>` (start inline rename of step n),
`msg menu:<n>` (open the row context menu), `msg title_menu`.

1. Fresh document, `shot`: the Design panel shows the dot, directly followed by
   the bent arrow and grip, and "Click a plane, then Sketch". No text box
   anywhere above the tree.
2. After adding Sketch 1 and Extrude 1, `shot`: the rail is one unbroken
   vertical line from the dot to the arrow corner, with a tick per row, and
   rows have no outline boxes (pixel check: no `OUTLINE` color horizontal run
   longer than 20 px inside the row area except the hairline separators).
3. Moving the cursor above Extrude 1 (drag the grip with `uipress`, `uimove`,
   `uirelease`): Extrude 1 renders grey without a tick and the body
   disappears from the viewport and from the Parts panel.
4. With a draft extrude open, `shot`: the draft row is grey italic at the
   former cursor position, the rail ends in a corner into it, no arrow, and
   the dialog's left edge is within 20 px of the panel's right edge.
5. With a draft open, `uipress` on Sketch 1 does not change the selection
   (`dump` shows the same selected step) and a tooltip is visible.
6. `uipress` on a sketch row's eye: the sketch disappears from the viewport,
   the struck eye stays visible without hovering, `dump` shows the selection
   unchanged, and `msg undo` does not bring it back.
7. `msg rename:1`, type text, Enter: the row shows the new name, the tab
   label is unchanged, `msg undo` restores the old name.
8. Rectangle and a separate circle extruded once: the Parts panel lists
   `Part 1` and `Part 2`. A second extrude joining them leaves one row
   named `Part 1`.
9. Title box: `shot` shows plain text without an input border, clicking it
   opens the menu with `Rename` and `Show in project`.
10. Viewport geometry is faintly visible through the Parts panel (screenshot
    pixel under the panel over a body differs from the same pixel over empty
    canvas).
11. `msg suppress:1` with Sketch 1 and Extrude 1: the Extrude row draws grey
    and struck through, the body and its Parts row disappear and Sketch 1
    shows. `msg undo` brings the body back.
12. `msg row:0` and `msg rowsto:2` of three steps: three rows draw selected
    and `dump` lists them. `msg delete` deletes them without a question,
    one `msg undo` brings all three back.
13. Steps 2 to 4 of six grouped, `shot`: one folder row above them with "3",
    its steps indented. Collapsed, `dump` lists the folder and hides the
    three rows, and a failing step 3 shows the error sign on the folder.
    Reopening the project keeps it collapsed, `msg undo` ungroups the steps
    and leaves their order.

## Decisions

Every recommendation below was accepted.

1. Should the eye on sketches be shown always or only when hidden and on hover?
   Recommendation: always, as drawn in `modeling.png`.
2. Should visibility (steps and parts) persist per user across sessions?
   Recommendation: yes, store it per user and document in the library state
   (not shared, not in undo), so reopening a document keeps the view.
   Later moved into the document's `PersistentUserData`, still outside
   undo (`saved-format.md` section 6).
3. Part identity: if per-body identity through the walk lands later, accept
   positional names (Part N by creation order) in phase 1? Recommendation:
   yes, but ship rename only once identity is stable, otherwise renamed parts
   can swap names after an edit.
4. Should the top dot become a full `Origin` row with an eye (Fusion 360
   browser)? Recommendation: no, keep the mockup's dot, it keeps the
   timeline purely chronological.
