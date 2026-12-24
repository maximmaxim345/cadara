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
 │ motor block              ⌄   │  chevron only on hover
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
  the document origin. Hover tooltip: "Origin". Right-click: `Show origin
  planes` / `Hide origin planes`.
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
  text "Click a plane, then Sketch" ("Tap" after a finger) in `DISABLED_INK`.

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
| draft | icon and text `DISABLED_INK`, name in italics, no eye, not selectable or draggable |
| being edited | the row itself becomes the draft: greyed, italic, rail ends at it, rows below are rolled back while the dialog is open |
| rolled back | icon and text `DISABLED_INK`, no rail tick. Still selectable, editable, renamable, reorderable |
| error | `DANGER` (NEW color, muted red) `!` badge overlapping the icon's bottom right, name stays `INK`. Tooltip shows the error text (`StepError`). Steps after it build on the last good model |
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
  profile, Rib curve), like in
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
- With several rows selected Suppress, Show, Hide and Delete act on all of
  them. What takes one step (Edit, Rename, Roll back to here, the plane or
  feature a new tool starts from, the actions of the suggestion bar) needs
  exactly one row selected. The suggestion bar then reads "3 steps
  selected" and offers nothing. A drag moves the row under the pointer alone,
  whatever is selected. The view highlights what every selected step made.
- Double-click row: edit the step (opens its draft dialog, rolls back to it). A
  sketch opens in sketch mode. Double-click a rolled-back row edits it too.
- Right-click row: select it alone (if not already in the selection) and open
  the context menu.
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
  makes each following tap add a row or take it out.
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
3. `Show` / `Hide` (only for eye rows) (H)
4. `Roll back to here` (moves the cursor to just after this row) and `Roll to
   end` when the cursor is not at the end
5. `Select more` (only at touch density, and not while it is on)
6. separator
7. `Suppress`, or `Unsuppress` on a suppressed step (see Suppress)
8. `Delete` (Delete / Backspace)

With several rows selected the menu shows items 3, 5, 7 and 8. It reads
`Hide` while one of the steps with an eye shows, and `Suppress` while one
is not suppressed, so mixed ones end alike.

Keyboard (only while the Design panel has focus, which a click in it gives,
and never while a text field is focused):
- Up / Down: move selection. Shift+Up / Shift+Down: grow or shrink it.
  Enter: edit. F2: rename. Delete: delete. Esc: clear selection. H: toggle
  visibility.
- Ctrl/Cmd+Z / Ctrl/Cmd+Shift+Z keep their global meaning.

Inline rename:
- F2 or `Rename` swaps the name label for a text field of the same size and
  position, text fully selected. No separate rename box anywhere.
- Enter or clicking elsewhere commits (one undo entry named "Rename Sketch 1").
  Esc reverts. Empty or whitespace-only names revert.
- Duplicate names are allowed (Fusion allows them).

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
- Dropping below the cursor is allowed, the step becomes rolled back.
- Esc during a drag cancels it. One undo entry per successful drop.

Delete:
- Deleting a step that others depend on opens a small confirm dialog: "Delete
  Sketch 1? Extrude 1 and Fillet 2 use it and will show errors." with
  `Cancel` and `Delete`. Independent steps delete without a prompt (undo is
  the safety net). One undo entry for the whole deletion, multi-selection
  included. Several steps ask once, and only when a step outside the
  selection depends on one of them: "Delete 3 steps? Extrude 4 uses them
  and will show errors."
- A step that acts on the body without naming it (a Subtract, a Hole, a
  Shell, a Fillet of the whole body) depends on the deletion when every step
  before it that makes a body goes or depends on it.

Drafts and the panel:
- While any draft is open, the panel is in the disabled state above: no select,
  edit, drag, rename, delete, or cursor drag. The eye still works. This fixes
  "editing Extrude 1 while in Sketch 1 breaks the UI" by making it impossible.
- Esc in the draft dialog cancels the draft unless it has changes, and
  restores the cursor position from before the edit.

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
- The row stays at its place in the timeline, drawn in `DISABLED_INK` with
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
- Names persist across rebuilds as long as the part traces back to the same
  originating feature. Default names are `Part N`, N counting up per document
  and never reused.

Row: 32 px, cube glyph (outline isometric cube, as in the mockup), name, eye.
Same separators and hover/selected fills as the Design rows. No rail.

Rules:
- Click row: select the part (whole body highlights in the viewport, faces of
  it get the selection tint, its edges keep their line). One row at a time,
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
- Eye: hides the part in the viewport and excludes it from picking. Kept per
  user in the document's `PersistentUserData`, no undo entry (see decision 2).
- F2 / double-click the name / context `Rename`: inline rename, same rules as
  Design. Renaming a part is undoable.
- A part keeps its name and its eye when its body gets another id, the way
  a Move finds the body it picked: a copy made by a body Pattern keeps them
  when a step on its source moves above the Pattern, and a part keeps them
  when a line of its profile is drawn again (`naming.md` section 16).
  Export names the part the same way.
- The cube glyph is filled with the color of the part's material, a near
  black one a little lighter so its lines stay readable, and stays an
  outline on a part without a material. The tip of the row names the
  material and its density ("PLA, 1.24 g/cm³", "No material").
- Context menu: `Rename`, `Material…`, `Show`/`Hide`, `Isolate` and
  `Export…`. `Material…` opens the Material dialog (`materials.md` section
  1) for the parts picked with this one, or for this one alone when it is
  not among the picked ones. It is greyed while a step or sketch is open.
  `Isolate` hides every other part and shows this one, kept like the eye.
  While this part is the only one shown it reads `Show all` and shows every
  part again. It is greyed while the panel lists one part.
- Empty state: "No parts yet" in `DISABLED_INK`.
- Parts of rolled-back geometry are not listed (they do not exist at the
  cursor).

## Parameters panel

- A click on a Parameters row's value opens the row with the value
  selected, a double click on the row with the name selected, and Tab from
  the name selects the value, so typing replaces it.
- A new row's fields read Name and Value.
- A plain number shows the unit the inputs reading it take, directly or
  through other parameters (mm when nothing reads it, none when they
  disagree or take a count).
- The names sit in a column as wide as the widest of them, at most 90 px,
  past which a name ends in an ellipsis and its tip shows it whole.
- How Parameters folds when the column is short is in `ux-core.md`
  section 5.1.

## Document title and its menu

Replaces the always-visible text input.

- Idle: the title box shows the document name as plain wrapping text (max 2
  lines, then ellipsis), 16 px, in a translucent outlined panel. No input
  chrome.
- Hover: `HOVER_FILL` background and a `⌄` chevron at the right end.
- Click (anywhere on the box): opens the document menu below the box, left
  aligned, same width:
  - `Rename` (F2 when the title has focus)
  - `Duplicate` (`duplicate.md`)
  - `Description...` opens an inline multi-line field under the name
  - `Units: Millimeters ▸` submenu (mm, cm, m, in). Phase 2, shown greyed in
    phase 1 with tooltip "Coming soon"
  - `History` after `Export` (`history.md`), greyed with "Finish the sketch
    first" while a sketch is open, and `Back to present` in its place while
    the tab is in History, where the title box's small line reads "Read
    only" after the kind or "in Table"
  - separator
  - `Show in project` (switches to the Projects tab, reveals and selects the
    document)
- `Rename`: the text becomes an editable field in place, text selected. Enter
  or click away commits (undoable), Esc reverts. The tab label updates live.
- Double-click on the title is a shortcut for `Rename` (Finder and Fusion
  browser convention).

## icara mapping

Existing: `collapsible_panel` (Design, Parts), `panel` (feature dialogs,
confirm dialog), `heading`, `icon_button` (chevrons), `pill_button` and
`segment_button` (dialog content), `shield`, theme colors `PANEL`, `INK`,
`OUTLINE`, `HOVER_FILL`, `ACTIVE_FILL`, `DISABLED_INK`, `ACCENT`.

NEW:
- `timeline`: draws dot, continuous rail, row ticks and the bent cursor
  arrow for a list of row heights plus a cursor index and draft flag.
- `tree_row`: icon, name, optional trailing widget, state enum (normal,
  selected, draft, rolled back, error, disabled), hover fill, no border.
- `eye_toggle`: open or struck eye glyph button with no chrome.
- `inline_text`: label that swaps to a same-size `text_input` on demand, with
  commit and revert callbacks.
- `context_menu`: right-click popup of items with shortcuts, separators and
  disabled items, closes on Esc or click outside.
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
Units submenu, Description, Duplicate, `Hide others`, panel resize handle,
horizontal timeline option (Notes.md).

Out of scope: feature groups/folders in the timeline.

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
   browser)? Recommendation: no, keep the mockup's dot and give it the
   context menu, it keeps the timeline purely chronological.
