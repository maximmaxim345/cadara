# UX core: gestures, handles, suggestions and small screens

Status: draft for the owner's review, with an interactive prototype at
`.claude/campaign/ux-prototype/index.html`. No code starts before the
review.

Scope: one gesture scheme for mouse, touchpad, touch and pen, handles on
the selection with their value box and snap steps, the suggestion bar, the
view cube menu, the layout at each screen size, touch in the custom
widgets and the on-screen keyboard on the web. It covers the four phase 6
branches `feat/gestures`, `feat/selection-handles`, `feat/touch-widgets`
and `feat/responsive-layout`.

Builds on: the tool fits of `refactor/pick-fields`
(`crates/cadara/src/part/tool_fit.rs`) and the preselection
(`selection::Preselection`), the draft handles of `feat/preview-diff`
(`ToolPreview::handle`, `value_handle.rs`), the pick list of
`feat/pick-polish`, the `Workspace` boundary (`crates/workspace`) and the
camera work (view cube clicks go orthographic, the first orbit returns to
the chosen projection).

Owner input: "first impressions decide, clunky is worse than missing
features" (`NEXT.md` item 6). From the notes of 2026-10-11: orbit around
the model point under the cursor at drag start with a pivot dot, view cube
faces go orthographic, snap steps that get smaller for small values (agreed
as zoom based steps in round numbers). From `vision.md`: handles on the
selection, a suggestion bar in a fixed place, unfit tools grey out and
hide on small screens, one gesture scheme everywhere, drawers and sheets.

## Today

- Viewport input (`modeling-workspace/src/viewport/navigation.rs` and the
  update node) reads `mouse::Event` only. Plain left drag pans, right drag
  or shift drag orbits around `camera.target`, the wheel zooms toward the
  point under the cursor (`wheel_zoom`, line deltas 0.15 per line, pixel
  deltas 0.005 per pixel). A press that travels less than 4 px is a click.
  Nothing handles `iced::Event::Touch`, so on a phone the viewport and the
  view cube ignore fingers.
- A touchpad two-finger swipe arrives as pixel scroll deltas and zooms like
  a wheel. Pinch does nothing on native builds. In the browser a pinch
  arrives as a wheel event with ctrl held, which zooms by accident.
- Handles exist only inside an open step dialog: `value_handle.rs` draws an
  arrow (extrude depth, fillet or chamfer size, shell thickness) or a knob
  on an arc (revolve angle) where the walk anchored it. Steps are fixed at
  1 mm and 15 degrees, shift drags without snapping. No value is shown at
  the handle, only in the dialog field.
- The toolbar asks `tool_fits` for every create tool. `ToolFit::Invalid`
  greys a tool with the reason as its tip, `Complete` and `Partial` leave it
  enabled and the tip names what the selection drops. Nothing uses
  `Complete` yet.
- Under the view cube sit Home, Fit and the projection toggle, Look at and
  Fit in sketch mode (`part/view_controls.rs`).
- The layout has one size. Side panels sit in a left column, dialogs float
  next to them, the header holds tabs and the toolbar groups, and groups
  that don't fit collapse into a `Tools` menu (`icara::toolbar_band`).
- Built-in iced buttons respond to taps. The custom widgets in `icara`
  (`tree_row`, `timeline`, `explorer`, `inline_text`, `selection_field`,
  `menu`, `overflow`, `tab`, `search`) match mouse events only, so taps on
  Design tree rows do nothing and lists don't scroll by dragging.
- iced draws text fields into the canvas, so a browser on a phone never
  opens its keyboard.
- The web build doesn't relayout when the browser window changes size: the
  phone test showed the collection side panel until a reload.

## 1. Gestures

One recognizer turns raw input into gestures, and the viewport, the view
cube and the handles read gestures, never raw events. The same physical
idea maps to every input: the primary pointer pans and picks, the secondary
one (right button, a second finger, a touchpad swipe) rotates, and pinch or
the wheel zooms.

### 1.1 Shared rules

- A press becomes a drag once it travels 4 px with a mouse or pen, 10 px
  with a finger. Shorter presses are clicks or taps.
- Rotating orbits around the pivot: the model point under the pointer when
  the drag starts (for two fingers, under their midpoint), else the point
  on the focal plane, else `camera.target`. A dot marks the pivot while the
  orbit runs and fades out over 300 ms after it ends. The pivot becomes the
  new `camera.target`, so zoom and the next orbit start from it.
- Dragging vertically rotates about the screen horizontal axis through the
  pivot, horizontally about the world up axis through it, as today
  ("dragging down shows more of the top").
- Zoom keeps the point under the pointer (or the pinch midpoint) fixed, as
  `wheel_zoom` does today.
- A press on a handle (section 2) drags the handle instead of the camera.
  A press on a handle that never travels passes through as a click on what
  lies under it, so a handle never takes a pick.
- Long press: 500 ms without travelling past the drag threshold opens the
  pick list of `feat/pick-polish` at the press point (everything under it:
  face, edge, body, sketch region, sketch curve). With a mouse the same
  press and hold works, and so does a right click that doesn't travel.
- Double click or double tap within 300 ms and 10 px: on empty space it
  fits the scene, on a sketch region or curve it opens that sketch, on a
  face it opens the step that made the face (open question 6).

### 1.2 Mouse

| Input | Gesture |
|---|---|
| Left click | Select (toggle, as today) |
| Left drag on a handle | Drag the handle |
| Left drag elsewhere | Pan |
| Right drag | Orbit around the point under the cursor |
| Shift + left drag | Orbit (one-button mice, touchpad click and drag) |
| Middle drag | Pan |
| Wheel (line deltas) | Zoom at the cursor |
| Right click without travel, or press and hold | Pick list |
| Double click | Fit on empty space, edit on a sketch or face |
| Shift while dragging a handle | Fine, no snap steps |

### 1.3 Touchpad

Touchpads send pixel scroll deltas, wheels send line deltas. That is a
heuristic: some mice send pixel deltas (high resolution wheels on macOS,
every wheel in some browsers). A setting `Scroll input: Automatic, Mouse
wheel, Touchpad` overrides it. Automatic reads the first scroll event of
the session and switches to Touchpad on the first pixel delta that also
has a horizontal component.

| Input | Gesture |
|---|---|
| Tap or click | Select |
| Two-finger swipe | Orbit around the point under the cursor (pivot taken when the swipe starts, a new swipe after 200 ms without scroll events takes a new one) |
| Shift + two-finger swipe | Pan |
| Pinch | Zoom at the cursor |
| Click and drag | Pan, on a handle drags it |
| Shift + click and drag | Orbit |
| Two-finger tap (right click) | Pick list |

- Pinch on native macOS: winit reports pinch as its own window event. To
  check in the branch whether iced 0.14 forwards it. If it doesn't, the
  branch adds the smallest patch that forwards it as an iced event and
  notes it as a framework workaround.
- Pinch in the browser arrives as a wheel event with ctrl held. With ctrl
  held and pixel deltas the recognizer reads it as pinch (zoom, never the
  browser's page zoom, which the web build already prevents).

### 1.4 Touch

| Input | Gesture |
|---|---|
| Tap | Select (toggle) |
| One finger drag on a handle | Drag the handle (touch grab radius 22 px) |
| One finger drag elsewhere | Pan |
| Two fingers moving together | Orbit around the point under their midpoint |
| Two fingers pinching | Zoom at the midpoint |
| Long press | Pick list |
| Double tap | Fit on empty space, edit on a sketch or face |
| Two-finger tap | Undo (open question 7) |

- Two fingers do orbit and zoom at once, like a map: the change of their
  distance zooms, the move of their midpoint orbits. Each has a dead zone
  (8 px of midpoint travel, 4 % of distance change) so a pure pinch doesn't
  tilt the view and a pure swipe doesn't zoom. Twisting two fingers does
  nothing in 0.1.
- A third finger cancels the gesture in progress and restores the camera
  from its start, as an escape hatch.
- In sketch mode with a drawing tool active, one finger draws (tap places a
  point, a drag draws from press to release like the rectangle drag
  today), two fingers pan and pinch zooms, and orbiting needs the view
  cube (open question 4). With the Select tool one finger pans like in the
  model.
- Touch has no hover. Highlights that hover gives (the face under the
  cursor, a tool tip, the inferred constraint glyphs) show while the finger
  is down instead, and a tool's tip shows on a long press of its button.
- While a finger draws or drags a handle, the point being placed shows
  40 px above the finger with a thin line down to it, so the finger never
  hides the snap. The value box (2.4) also sits above the finger.

### 1.5 Pen

A pen picks, draws and drags handles like a precise finger, with the mouse
thresholds (4 px). Pens that report hover give the same hover highlights as
a mouse. Once the session has seen a pen, fingers only navigate (one finger
pans, two orbit, pinch zooms, never a pick or a drawn point), so a palm or
a resting finger never draws (open question 5). The pen's barrel button
acts as a right click.

- To check in the branch: how winit on the web reports pen pointer events
  (as touch with a pointer kind, or as mouse). The recognizer needs the
  kind, and if winit drops it, the web build reads the `PointerEvent`
  kind through the same JS bridge as the keyboard (section 6).

### 1.6 Recognizer

- `modeling-workspace` gets `gesture.rs` with a `Recognizer` that eats
  `mouse::Event`, `touch::Event` and the keyboard modifiers and emits
  `Gesture { Tap, DoubleTap, LongPress, DragStart, Drag, DragEnd, Orbit,
  Pan, Zoom, Cancel }`, each with position, pointer kind and modifiers.
  The view cube, the handles and the sketch tools read gestures. The
  camera functions in `navigation.rs` take gestures instead of raw events.
- The timers (long press, the double tap window) run through the
  conditional timers of `refactor/viewport-messages`, never a 20 ms poll.
- The debug driver gets `touch ID down X Y`, `touch ID move X Y`,
  `touch ID up` (several IDs make two-finger gestures), `pen down X Y`,
  `pen move X Y`, `pen up`, and `pixelscroll DX DY [ctrl]` for touchpad
  swipes and browser pinches.

## 2. Handles on the selection

### 2.1 When they show

Handles show on the selection while no dialog or draft is open, and only
when the matching tool's fit is `Complete` with nothing dropped. The fit
already knows whether the selection fills the tool, so the handle and the
suggestion bar can never disagree with the toolbar.

| Selection | Handle | Tool it opens |
|---|---|---|
| One or more flat faces | Extrude arrow on the last picked face | Extrude |
| One or more sketch regions (outside sketch mode) | Extrude arrow on the last picked region | Extrude |
| One or more edges | Edge handle on the last picked edge | Fillet or Chamfer |
| An inserted part (assembly) | The placement manipulator (`feat/joint-alignment`) | Placement edit, no step |
| A body, curved faces, mixed selections | none | the suggestion bar only |

- One arrow for several faces: the depth applies to all of them, each along
  its own normal, as the Extrude dialog does with several faces.
- A handle hides while its arrow projects shorter than 24 px on screen (the
  face is seen edge on). The suggestion bar still offers the tool.
- A handle sits at the face's center, moved onto the face if the center
  falls outside it (an L shaped face), and for a region at its pole of
  inaccessibility (the point inside farthest from the outline), so it never
  sits on a hole.

### 2.2 Extrude arrow

- The arrow starts on the face and points along the outward normal (for a
  sketch region, along the sketch plane's normal), 48 px long on screen.
- Dragging past the threshold creates an Extrude draft holding the
  selection, with the depth following the drag. Pulling out gives a
  positive depth (Add), pushing in a negative one (Subtract), the rule of
  `Extrude::mode` today. The preview draws green and red as every draft
  does.
- The Extrude dialog (or sheet) opens as the drag starts, so the depth also
  shows in its field. Release keeps the draft open with the dialog, and
  Finish accepts it (open question 1). A drag released at 0 cancels the
  draft, so a drag that changed its mind leaves nothing behind.
- After release the draft's own handle takes over (the arrow from
  `ToolPreview::handle`), so the user can keep dragging the same arrow.

### 2.3 Edge handle

- A round knob at the edge's middle with a short arrow pointing into the
  material along the bisector of the two faces' inward normals. At a
  concave edge the arrow points into the empty corner (open question 8).
- Dragging along the arrow sets a fillet radius, dragging against it a
  chamfer distance. The draft is one step whose kind follows the sign:
  crossing zero switches between Fillet and Chamfer, and the dialog title
  and its `Fillet | Chamfer` switch follow. Once the user taps the switch,
  the kind stays and the drag only sets the size, the same way a picked
  Extrude mode stays.
- Several edges get one knob on the last picked edge, the size applies to
  all of them.
- The switch needs Fillet and Chamfer to convert into each other inside a
  draft (same picks, size copied). That is new in `modeling-module`.

### 2.4 Value box

- Every dragged handle (selection handles and the draft handles of
  `value_handle.rs`) shows a value box next to its tip: the field's label,
  the value and the unit, `Depth 12 mm`, `Radius 2.5 mm`, `Angle 90°`, and
  under it the current step in small text (`step 0.5 mm`), so the snapping
  is visible.
- The box sits 16 px beside the tip, on the side away from the arrow's
  screen direction, and stays inside the viewport. On touch it sits above
  the finger.
- Clicking or tapping the box makes it a text field holding the number with
  the dialog field's rules (expressions, parameters, units). Enter commits,
  Esc restores the value it had. The dialog field and the box show the
  same value at all times.
- The box stays after release while the draft is open, and hides once the
  dialog closes.

### 2.5 Snap steps

- A length step is the smallest of 0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1, 2,
  5, 10, 20, 50, 100 mm whose length on screen at the handle, along the
  handle's direction, is at least 12 px with a mouse or pen and 20 px with
  a finger. Zooming in to a small feature gives small steps, zoomed out the
  steps grow. Values snap to whole multiples of the step, so they stay
  round.
- An angle step is 15 degrees while the knob's circle is under 150 px in
  radius on screen, 5 degrees under 600 px and 1 degree above.
- Shift (mouse, touchpad) drags without snapping, shown as `step free`. On
  touch the user zooms in or types into the value box.
- The step is computed when the drag starts and kept for the drag, so
  zooming with the other hand doesn't make the value jump.

## 3. Suggestion bar

### 3.1 Place

- A floating panel centered at the bottom of the viewport, 16 px above its
  bottom edge (on phones and with a sheet, right above the sheet). It never
  follows the cursor, so nothing appears under the next click.
- Left of the actions it names the selection (`1 face`, `2 edges`,
  `Body 1`). Up to three actions follow, then `More`, which lists every
  tool the selection fits (`Complete` or `Partial`), in toolbar order.
- It hides while a dialog or a drag is open (the dialog is the context
  then) and while nothing is selected, except in an empty document and in
  sketch mode (3.2). On phones it never hides: with nothing selected it
  shows `Tools` alone, which opens the tool sheet (section 5).
- The panel keeps its place when the selection changes, only its content
  changes, so a user who reaches for the second action finds it in the
  same spot.

### 3.2 What it shows

Each kind of selection has a fixed list of candidates in order. A candidate
shows only when its tool's fit is `Complete`, so every suggestion opens
with its inputs filled. The first three that pass show, the rest go into
`More`. Non-step actions (Measure, Hide, Ground, constraints) have their own
checks.

| Selection | Candidates in order |
|---|---|
| Nothing, empty part | Sketch on XY, Sketch on XZ, Sketch on YZ |
| One flat face | Extrude, Sketch on face, Shell with this face open, Measure |
| Several flat faces | Extrude, Shell with these faces open, Measure (two faces) |
| Two faces on different parts (assembly) | Joint, Measure |
| A curved face | Fillet its edges, Shell with this face open, Measure |
| One straight edge | Fillet, Chamfer, Measure |
| A circular edge | Fillet, Circular pattern around its axis, Measure |
| Several edges | Fillet, Chamfer |
| A body (Parts row) | Move, Pattern, Hide |
| Sketch regions (outside sketch mode) | Extrude, Revolve (when the sketch has a line), Edit sketch |
| An inserted part without joints | Joint, Ground |
| A step row with an error | its repair (`Pick again` for the named input), Edit step |
| Sketch mode, nothing selected, a closed profile | Finish and extrude, Finish |
| Sketch mode, nothing selected, under defined | `3 free`, Show free (highlights what can still move) |
| Two sketch lines | The constraint that fits best first (Perpendicular near 90°, Parallel near 0°, else Angle), then Equal, then the other of the two |
| Two circles or arcs | Concentric, Equal, Distance (center to center) |
| A point and a line | Coincident, Midpoint, Distance |

- Some candidates send picks to a field the preselection wouldn't choose on
  its own (the circular edge goes into Pattern's Axis field, not its
  Features field). A candidate is a tool plus a preset: the pattern type
  and which picks go into which field. The fit is judged with the preset.
- Sketch constraint candidates come from `constrain::evaluate`, which
  already rates every constraint for the picks, plus the angle between the
  lines for the order.
- "Finish and extrude" finishes the sketch and opens Extrude with its
  closed regions picked.
- Lists are static, never learned from use (open question 10).

### 3.3 Relation to the toolbar and tool fits

One `tool_fits` answer drives four things, so they never disagree:

| Fit | Toolbar (wide) | Toolbar (small screens) | Handle | Suggestion bar |
|---|---|---|---|---|
| `Invalid` | Greyed, tip says why | Hidden, still in the tool sheet greyed | none | never |
| `Partial` | Enabled, tip names dropped picks | Shown only when essential (Sketch, Extrude) | none | only in `More` |
| `Complete` | Enabled, tip names dropped picks | Shown | when listed in 2.1 | candidate |

- `ToolFit` stays as it is. The suggestion bar adds a `Suggestion` list to
  the workspace boundary: `Panels::suggestions: Vec<Suggestion<M>>` with a
  label, a glyph, the message to send and whether it goes into `More`. The
  shell draws the bar, the workspace decides its content.
- `icara::Tool` gets `essential: bool` and `fit: Fit { Invalid, Partial,
  Complete }`, so the shell's toolbar band can hide tools by size without
  knowing the workspace.

## 4. View cube and its menu

- The cube stays in the top right corner below the header, with hover
  highlights, clicks on faces, edges and corners, and drags that orbit.
  Clicking a face goes orthographic, the first orbit afterwards returns to
  the chosen projection.
- The three buttons under it become one small button (`View ▾`, a toolbar
  group of one) that opens a menu:
  - Home view
  - Fit (F)
  - Perspective, Orthographic (radio pair, O toggles)
  - Look at sketch (only in sketch mode, in place of Home)
  - Top, Front, Right, Iso (standard views, for touch where the cube's
    edges and corners are small targets)
- On touch the cube takes taps on its faces, edges and corners like clicks,
  and one finger dragging on the cube orbits. On phones it is 64 px wide
  instead of 96 px.
- F still fits, O still toggles the projection, a double tap on empty space
  fits.

## 5. Screen sizes

Sizes use the window's logical width. A window shorter than 560 px counts
as one class smaller (phones held sideways, open question 12).

| Class | Width | Devices |
|---|---|---|
| Wide | 1280 px and more | desktop, laptop |
| Medium | 900 to 1279 px | tablet landscape (1024), small laptop windows |
| Compact | 600 to 899 px | tablet portrait (768) |
| Phone | under 600 px | phones (390) |

What changes per class:

| Part | Wide | Medium | Compact | Phone |
|---|---|---|---|---|
| Design, Parts, Parameters | Left column as today | Drawer, open by default, floats over the viewport | Drawer, closed by default | Drawer, 85 % wide, closed by default |
| Drawer button | none | `☰` at the left of the header | same | same |
| Step dialogs | Float next to the panels | Float next to the open drawer, else at the top left | Bottom sheet | Bottom sheet |
| Toolbar | Every tool, `Invalid` greyed | `Invalid` hidden, groups collapse into menus when tight | Essentials, `Complete` tools, `Tools ▾` | None, `Tools` in the suggestion bar |
| Document tabs | Tabs | Tabs, scroll sideways | Document switcher | Document switcher |
| History group | Undo, Redo, Export | same | Undo, Redo, Export in the `⋯` menu | Undo and Redo in the header, Export in `⋯` |
| Suggestion bar | Bottom center | same | Above the sheet | Full width above the sheet, the main actions |
| View cube | 96 px, `View ▾` under it | same | same | 64 px, `View ▾` under it |
| Touch targets | 28 px | 28 px, 44 px after a touch | 44 px | 44 px |

### 5.1 Drawer

- The drawer holds the title box, Design, Parts and Parameters as today's
  column does, scrolling as one list.
- On Medium it opens by default and stays open until closed with `☰` or its
  close button, so tablet landscape keeps the desktop feel. On Compact and
  Phone it closes on a tap on the viewport, on a swipe toward the edge and
  when a step dialog opens.
- Selecting a row in the drawer selects in the view as on desktop. Editing
  a step from the drawer (double tap on its row) closes the drawer on
  Compact and Phone.

### 5.2 Bottom sheets

- A step dialog becomes a sheet across the bottom with a grab bar. It has
  two heights: peek (title, the first number field and the footer) and
  full (every input, at most 60 % of the window). It opens at peek, so the
  preview stays visible. Dragging or tapping the grab bar switches.
- The footer (Cancel, Finish) stays at the bottom of the sheet at both
  heights. The status block sits above the inputs as in the dialog.
- The camera frames the free area above the sheet (`feat/camera-free-area`
  reports the sheet as covering the bottom).
- The sketch dialog and the sketch pattern dialog become sheets too.
  Workspace dialogs that aren't steps (Export, Section, Insert) become full
  height sheets.
- To make this possible, `Panels` gets `dialog: Option<Element>` as its own
  slot beside `overlays`, so the shell decides where the dialog goes.

### 5.3 Hidden tools

- Medium hides `Invalid` tools. Compact shows the essential tools (Sketch,
  Extrude), then every tool whose fit is `Complete`, then `Tools ▾`. Phone
  shows no toolbar.
- `Tools ▾` and the phone's `Tools` open the tool sheet: every group with
  every tool, `Invalid` tools greyed with their reason written under them
  (no tip on touch), `Complete` ones marked with a dot.
- Sketch mode follows the same rule with the sketch tools (Line,
  Rectangle, Circle, Arc essential, the rest in the sheet) and the
  constraint tools greyed by `constrain::evaluate` as today.

### 5.4 Document switcher

- On Compact and Phone the tab bar becomes one button with the current
  document's name and kind glyph (`P Bracket ▾`). It opens a list of open
  documents (with the draft pencil mark), each with a close button, plus
  Projects at the top.
- A swipe sideways on the header switches to the neighbour document.

### 5.5 Projects page

- Cards: three columns on Wide, two on Medium and Compact, one on Phone.
  Card text wraps and ends with an ellipsis after three lines, titles after
  two.
- The left panel (Collection or Project, Filter) moves above the content as
  a collapsed card on Compact and Phone, tapping its heading opens it.
- The breadcrumb collapses to the parent (`‹ Personal`) on Phone. Search
  becomes an icon button that expands into the field.
- Document rows in the explorer get 44 px height on touch, drag to move
  starts after a long press (a plain drag scrolls).

### 5.6 Relayout on resize

- Every class decision reads the window size from the latest `Resized`
  event. The web build listens to the browser's resize (and
  `visualViewport` resize, for the on-screen keyboard) and resizes the
  canvas and the iced window, fixing the stale layout of the phone test.
- A class change keeps state: an open dialog becomes a sheet with the same
  draft, an open drawer stays open if the new class allows it.

## 6. Touch in custom widgets and the keyboard

### 6.1 Pointer events in `icara`

- `icara` gets `pointer.rs`: one `Pointer` event (Press, Move, Release,
  Cancel, with position, pointer kind and finger id) made from
  `mouse::Event` and `touch::Event`. Every custom widget matches on it in
  place of mouse events.
- A tap is a press and release within 10 px and 500 ms. Rows act on tap,
  never on press, so a finger that starts a scroll on a row doesn't select
  it.
- Rows don't capture a finger press until it becomes a tap or a long press.
  A drag on a row scrolls the panel, so lists scroll by dragging. To check
  in the branch whether iced 0.14's `scrollable` scrolls on finger drags
  once the rows stop capturing them, else the panel's scrollable is wrapped
  in a small drag-scroll widget.
- Long press on a row opens its menu (today a right click). Reordering the
  timeline marker and moving explorer rows starts with a long press, then
  a drag.
- Hover-only parts (the eye on a Design row appears on hover today, tips)
  are always shown on touch density.

### 6.2 Touch density

- Touch density turns on with the first touch event of the session and
  stays on (open question 9). It also turns on for Compact and Phone, and a
  setting can force it.
- It raises rows, buttons and pick chips to 44 px, the edge pick radius to
  20 px and the handle grab radius to 22 px.

### 6.3 Keyboard on the web

- While an iced text field has focus, the web build focuses a hidden HTML
  `<input>` placed over the field (transparent, font size 16 px so iOS
  doesn't zoom), so the browser opens its keyboard.
- Each `input` event replaces the iced field's text and caret with the
  hidden input's value and selection. That carries autocorrect, IME
  composition and backspace without translating key events. Enter and Esc
  arrive as key events and work as today. When the iced field loses focus
  the hidden input blurs, and a blur from the browser (the keyboard's
  dismiss key) unfocuses the iced field.
- Number fields use `inputmode="text"` in 0.1, since they take
  expressions and parameter names (open question 11). `enterkeyhint="done"`
  labels the return key.
- When the keyboard opens, `visualViewport` shrinks, and the shell moves an
  open sheet above the keyboard.
- The bridge works around the framework (iced has no on-screen keyboard
  support on the web), which is fine inside the app. It lives in the
  `cadara` wasm entry, behind one function the text fields call through
  `icara`.

## 7. Debug driver

- New commands listed in 1.6, plus `msg layout` in `dump`: the size class,
  touch density, whether the drawer is open and whether the dialog shows as
  a sheet.
- `dump` lists the suggestions on screen and the handle on the selection
  (kind, anchor, value, step).
- `msg suggest:<n>` presses the n-th suggestion, `msg drawer` toggles the
  drawer, `msg sheet:full` and `msg sheet:peek` set the sheet height.

## Acceptance criteria

Each step in its own command file with a short sleep, as the other specs.

1. Box from a 40 x 30 rectangle extruded 20 mm. Click the top face: `dump`
   shows an extrude arrow on it and the suggestions Extrude, Sketch on
   face, Shell. Drag the arrow 60 px up: an Extrude draft opens with a
   positive depth, Add. Release: the dialog stays, the depth is a multiple
   of the shown step.
2. Same face, drag the arrow down: the depth is negative, the preview red,
   the mode Subtract. Drag back to 0 and release: no draft, the undo depth
   is unchanged.
3. Press on the arrow and release without moving: the face is deselected
   (a plain click on it), no draft.
4. Click a top edge: a knob at its middle. Drag along its arrow: a Fillet
   draft. Drag past the start against the arrow: the title says Chamfer.
   Tap the switch back to Fillet, drag against the arrow again: it stays
   Fillet.
5. Zoom far in on the box, drag the arrow: `dump` shows a step of 0.1 mm or
   less. Zoom out until the box is 50 px wide: the step is 5 mm or more.
6. Click the value box during a draft, type `12.5`, Enter: the depth field
   shows 12.5 mm.
7. Select an edge: the Shell tip names the dropped edge, and Shell is not
   in the suggestions.
8. Empty part: the suggestion bar shows Sketch on XY, XZ, YZ. Extrude is
   greyed with "Draw a sketch first".
9. `touch 1 down`, `touch 2 down`, both moved 80 px right: the camera
   orbits around the point under the midpoint, `shot` shows the pivot dot.
   Moving them apart zooms at the midpoint.
10. `touch 1 down` then up after 600 ms on a face: the pick list opens.
11. `pixelscroll 0 40` orbits, `pixelscroll 0 40 ctrl` zooms.
12. `resize 1024 768`: the drawer is open over the viewport, Invalid tools
    are hidden. `resize 768 1024`: the drawer is closed, the tab bar is a
    switcher, opening Extrude shows a sheet at peek height.
13. `resize 390 844`: no toolbar, the suggestion bar shows Tools. Tap the
    Design tree row of a step in the drawer (touch commands): it selects.
    Long press on it: its menu opens.
14. Web build in a phone browser: tapping the depth field opens the
    keyboard, typing 15 changes the preview.
15. Web build: rotating the phone relayouts without a reload.

## Branch cut

- `feat/gestures` (M, `modeling-workspace`, `cadara`): the recognizer,
  orbit around the point under the pointer with the pivot dot, touchpad
  detection and its setting, pinch (native check, ctrl wheel in the
  browser), touch and pen on the viewport and the view cube, long press and
  double tap hooks, the `View ▾` menu, driver commands. Commits:
  1. `refactor(modeling-workspace)`: camera functions take gestures, mouse
     only, no behavior change.
  2. `feat(modeling-workspace)`: the recognizer with touch, touchpad and pen.
  3. `feat(modeling-workspace)`: orbit pivot under the pointer and its dot.
  4. `feat(cadara)`: the `View ▾` menu, scroll input setting, driver
     commands.
- `feat/touch-widgets` (M, `icara`, `cadara`), parallel to gestures since
  it stays out of the viewport: `icara::pointer`, every custom widget on it,
  tap, long press, drag scroll, touch density, relayout on resize on the
  web, the hidden input keyboard.
- `feat/selection-handles` (L, `modeling-module`, `modeling-workspace`,
  `cadara`, after gestures): handles on the selection, drafts from a drag,
  the Fillet and Chamfer switch, the value box on every handle, zoom based
  snap steps, the suggestion bar with presets, `Panels::suggestions`,
  `Tool::fit` and `Tool::essential`. Commits:
  1. `feat(modeling-module)`: Fillet and Chamfer convert in a draft.
  2. `feat(modeling-workspace)`: snap steps from the zoom, the value box.
  3. `feat(modeling-workspace,cadara)`: selection handles, drafts from a
     drag.
  4. `feat(workspace,cadara)`: suggestion bar, candidates, presets.
- `feat/responsive-layout` (L, `cadara`, `icara`, `workspace`, after
  touch-widgets and selection-handles): size classes, drawer, sheets with
  `Panels::dialog`, hidden tools and the tool sheet, the document switcher,
  the Projects page on small screens, the phone header.

## Open questions

1. Should a handle drag commit on release, or leave the dialog open for
   Finish? Recommendation: leave it open. The draft is the existing
   mechanism (Esc never discards it, Finish makes one undo step), the user
   can adjust the mode or type a value, and Fusion's press pull works the
   same way. Committing on release would save one tap but make every
   accidental drag a step.
2. Left drag on empty space: pan (as today and as one finger), or box
   select? Recommendation: pan, so mouse and touch match. Box select can
   come later on ctrl or cmd drag.
3. Touchpad two-finger swipe: orbit (the plan) or pan (what macOS apps
   mostly do)? Recommendation: orbit, as the vision says, with shift swipe
   panning and the setting to swap them.
4. Sketch mode on touch with a drawing tool: one finger draws, two fingers
   pan and pinch, no two-finger orbit. Recommendation: yes. Orbiting while
   drawing is rare and the cube still does it.
5. Once a pen is seen, fingers only navigate. Recommendation: yes, it is
   what Shapr3D does and it stops palms from drawing. Without a pen fingers
   pick and draw.
6. Double click or double tap on a face: open the step that made it, or
   nothing? Recommendation: open the step, the fastest way back into an
   edit, and `feat/pick-polish` plans to show that step on click.
7. Two-finger tap for Undo on touch, like Procreate and Shapr3D?
   Recommendation: yes, with a short notice naming what was undone, since
   tablets have no keyboard for Ctrl+Z.
8. Edge handle at a concave edge: the arrow points into the empty corner
   and dragging along it fillets. Recommendation: yes, "along the arrow is
   a fillet" stays true everywhere, which is easier to learn than "into the
   material".
9. Touch density from the first touch of the session (and on Compact and
   Phone), or only from the screen size? Recommendation: first touch plus
   a setting. Touch laptops get big targets without phones' layout.
10. Suggestions from static lists or learned from what the user picks?
    Recommendation: static in 0.1, so actions stay in the same spot.
11. Number fields on phones: the system text keyboard, or an own keypad
    with digits, operators and units in the sheet? Recommendation: the
    system keyboard in 0.1 (expressions and parameter names need letters),
    an own keypad after 0.1 if typing turns out slow.
12. Phones held sideways (844 x 390): use one class smaller when the window
    is under 560 px tall? Recommendation: yes, Phone layout with the sheet
    at peek height, since Medium's drawer would cover half the view.
13. Under defined sketches: show the free count and highlight what is free
    in 0.1, and add the missing dimensions automatically after 0.1?
    Recommendation: yes, auto dimensions need placement rules that
    `feat/dimension-placement` only starts.
14. Medium (tablet landscape): drawer open by default and floating, or
    closed? Recommendation: open, since 1024 px still fits the panels and
    tablet landscape should feel like the desktop.

## Changes to older specs and CLAUDE.md

- `CLAUDE.md` "Viewport interaction semantics": the gesture tables replace
  the pan, orbit and zoom lines once `feat/gestures` merges, and the view
  cube paragraph names the `View ▾` menu.
- `CLAUDE.md` UI principles: "Tools that don't fit grey out and hide on
  small screens" with the table of 3.3.
- `docs/debug-driver.md`: the new commands.
