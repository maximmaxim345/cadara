# UX core: gestures, handles, suggestions and small screens

Status: reviewed. The answers are recorded under Decisions, the changes
asked for are worked in, and no questions remain open.

Scope: one gesture scheme for mouse, touchpad and touch, handles on
the selection with their value box and snap steps, the suggestion bar, the
view cube menu, the layout at each screen size, touch in the custom
widgets and the on-screen keyboard on the web.

Builds on: the tool fits (`crates/part-workspace/src/tool_fit.rs`) and the
preselection (`selection::Preselection`), the draft handles
(`ToolPreview::handle`, `value_handle.rs`), the pick list
(`picking.md`), the `Workspace` boundary (`crates/workspace`) and the
camera work (view cube clicks go orthographic, the first orbit returns to
the chosen projection).

Input: "first impressions decide, clunky is worse than missing
features". From the notes: orbit around
the model point under the cursor at drag start with a pivot dot, view cube
faces go orthographic, snap steps that get smaller for small values. Then:
steps follow the value, 1 mm up to 10 mm, then 10 mm. From the vision for
the app: handles on the
selection, a suggestion bar in a fixed place, unfit tools grey out and
hide on small screens, one gesture scheme everywhere, drawers and sheets.
From the review: the drawer's close button feels wrong, a
phone held sideways wastes its top bars and needs a square view with the
dialog at the side, the `⋯` menu should go, the reason under greyed tools
belongs on the desktop too, the pivot must not confuse when nothing or
something far away lies under the cursor, and the sheet's grab bar
misleads. From a second look: a grab bar may stay when it
really drags and keeps its label, a phone held upright needs no top bar
either, the drawer button belongs to the view, a group that doesn't fit
scrolls sideways inside its border and fades out the tool cut at its edge
(replaced by the `more` buttons of 5.3), the tool gallery's look carries over to the suggestions, and
navigation is one pattern on Wide and Medium and another on Compact and
Phone, the Projects page included. From the answers of the same day: a
ring at the middle reads like a bug, so only a grabbed pivot shows a mark,
and desktop users need to hide the side panels too, with one panel button
on every size.

## 1. Gestures

One recognizer (`crates/viewport/src/gesture.rs`) turns mouse, touch and touchpad
input into gestures, and the viewport, the view cube and the handles read
gestures, never raw events. The same physical
idea maps to every input: the primary pointer pans and picks, the secondary
one (right button, a second finger) rotates, and pinch or the wheel zooms.
A touchpad's two-finger swipe pans, as in most macOS apps, and rotates with
Shift.

### 1.1 Shared rules

- A press becomes a drag once it travels 4 px with a mouse, 10 px with a
  finger. Shorter presses are clicks or taps.
- Rotating orbits around the pivot, taken when the orbit starts from what
  lies under the pointer (for two fingers, under their midpoint,
  `navigation::pivot_at`). "The middle" below is the center of the box
  around the model vertices inside the view.
  - Something under the pointer that is not deeper than the middle: the
    pivot is that point, so the user turns what they grabbed.
  - Something under the pointer deeper than the middle (through a hole,
    past a near part onto a far one): the pivot is the middle.
  - Nothing under the pointer: the pivot is the middle, so turning from
    empty space turns the model in view in place, never around a point
    beside it or far off.
  - Nothing in view: `camera.target`.
- A pivot on what was grabbed shows as a filled dot from the moment the
  orbit starts until 300 ms after it ends. The middle and `camera.target`
  show no mark, since turning the model in view in place needs no
  explanation and a mark in empty space reads like a bug. The orbit puts
  `camera.target` on the view axis at the pivot's depth, so zoom and the
  next orbit start from there.
- Dragging vertically rotates about the screen horizontal axis through the
  pivot, horizontally about the world up axis through it, as if grabbing
  the model ("dragging down shows more of the top", like the view cube).
  An orbit turns as the view looked before its roll (1.4).
- Sketch mode orbits too, and `Look at` (`msg lookat`) looks straight onto
  the sketch plane again.
- When the camera moves under a resting mouse (a framing, Fit, a view cube
  turn, a sketch aligning, a wheel zoom) the hover is computed again where
  the pointer rests, once per camera change and not while a button is down
  (`hover_camera`), and so it is when a menu or panel over the resting
  mouse goes away.
- Zoom keeps the point under the pointer (or the pinch midpoint) fixed
  (`navigation::zoom`). A wheel line zooms by a factor of e^0.15, a
  scrolled pixel by e^0.005 (`LINE_ZOOM` and `PIXEL_ZOOM`).
- A press on a handle (section 2) drags the handle instead of the camera.
  A press on a handle that never travels passes through as a click on what
  lies under it, so a handle never takes a pick.
- Long press: 500 ms without travelling past the drag threshold opens the
  pick list (`picking.md`) at the press point (everything under it:
  face, edge, body, in an Assembly the part and each placed Assembly around
  it, sketch region, sketch curve). With a mouse the same
  press and hold works, and so does a right click that doesn't travel. On a
  part of an Assembly it opens the part's menu, which holds the pick list
  under `Select other` (`edit-in-place.md` section 1.1).
- Double click or double tap within 300 ms and 10 px: on empty space it
  fits the scene, on a sketch region or curve it opens that sketch, on a
  face it opens the step that made the face and on a datum plane its
  Datum step, like a double click on its Design tree row
  (`ViewRequest::OpenStep`). On a part of an Assembly it edits the part in
  place (`ViewRequest::OpenPlaced`, `edit-in-place.md` section 1). It opens
  what lies where the first of the two was, and leaves the selection as that
  made it. In sketch mode and while a field picks it is two clicks, except
  that with Select a double click on a polygon, a fillet or chamfer, or a
  pattern's or offset's copies or the sources only it copies opens its dialog
  (`ViewRequest::OpenShape`).

### 1.2 Mouse

| Input | Gesture |
|---|---|
| Left click | Select (toggle, as today) |
| Left drag on a handle, a sketch point or a sketch curve | Drag it |
| Left drag elsewhere | Pan |
| Right drag | Orbit around the pivot under the cursor, also from a sketch curve |
| Shift + left drag | Orbit (one-button mice, touchpad click and drag), also from a sketch curve |
| Middle drag | Pan |
| Wheel (line deltas) | Zoom at the cursor |
| Right click without travel, or press and hold | Pick list, on a part of an Assembly its menu |
| Double click | Fit on empty space, edit on a sketch or face or a part of an Assembly |
| Shift while dragging a handle | Fine, no snap steps |

### 1.3 Touchpad

Touchpads send pixel scroll deltas, wheels send line deltas. That is a
heuristic: some mice send pixel deltas (high resolution wheels on macOS,
every wheel in some browsers). `Scroll input: Automatic, Mouse wheel,
Touchpad` in the settings of the app (`settings.md`) overrides it. Automatic reads pixel deltas as a wheel
and switches to Touchpad on the first one without modifiers that moves
along both axes at once, which a shifted or tilted wheel never sends.
After switching tabs, a swipe uses the keys held now, including keys
pressed or released in another tab.

| Input | Gesture |
|---|---|
| Tap or click | Select |
| Two-finger swipe | Pan |
| Shift + two-finger swipe | Orbit around the pivot under the cursor (pivot taken when the swipe starts, a new swipe after 200 ms without scroll events takes a new one) |
| Pinch | Zoom at the cursor |
| Click and drag | Pan, on a handle drags it |
| Shift + click and drag, two-finger click and drag | Orbit |
| Two-finger tap (right click) | Pick list, on a part of an Assembly its menu |

- There is no setting to swap pan and orbit in 0.1.
- Pixel deltas arrive in physical pixels and move the view by logical
  ones.
- A wheel pixel scroll (not a pinch) that would zoom past a wheel line
  zooms by whole lines instead, one per 100 px, since a browser sends a
  wheel notch, or several merged, as one large pixel scroll.

- Pinch on native macOS: winit reports pinch as its own window event, which
  iced 0.14 drops. `native_pinch.rs` listens for it with an `AppKit` event
  monitor, and the shell passes it to the view as a pixel scroll with ctrl
  held, only on a document page and while the pointer rests on the free part
  of the view.
- Pinch in the browser arrives as a wheel event with ctrl held. With ctrl
  held and pixel deltas the recognizer reads it as pinch (zoom, never the
  browser's page zoom, which the web build already prevents).

### 1.4 Touch

| Input | Gesture |
|---|---|
| Tap | Select (toggle) |
| One finger drag on a handle | Drag the handle (touch grab radius 22 px) |
| One finger drag elsewhere | Pan |
| Two fingers moving together | Orbit around the pivot under their midpoint |
| Two fingers pinching | Zoom at the midpoint |
| Two fingers twisting | Roll the view about their midpoint |
| Long press | Pick list, on a part of an Assembly its menu |
| Double tap | Fit on empty space, edit on a sketch or face or a part of an Assembly |
| Two-finger tap | Undo, with a notice naming what was undone (`Workspace::undo` names it) |

- Two fingers orbit, zoom and roll at once, like a map: the change of
  their distance zooms, the move of their midpoint orbits and their twist
  rolls the view about their midpoint. Each has a dead zone (8 px of
  midpoint travel, 4 % of distance change, 7 degrees of twist) so a pure
  pinch doesn't tilt the view and a pure swipe doesn't zoom. Half the
  view's shorter side of midpoint travel turns half a turn
  (`navigation::touch_orbit_rate`), so a phone and a tablet feel the same.
- An orbit turns as the view looked before its roll. A view cube click,
  `msg view:` and a sketch aligning end the roll.
- A two-finger tap is two fingers lifting within 0.5 s without orbit, zoom
  or roll. On the project page it undoes too (`projects.md`, Undo on the
  page).
- A second finger during a one-finger drag drops what the drag drew or
  moved (`GestureKind::DragCancel`) and the two fingers take over.
- A third finger cancels the gesture in progress and restores the camera
  from its start, as an escape hatch.
- In sketch mode with a drawing tool active, one finger draws (tap places a
  point, a drag draws from press to release like the rectangle drag
  today), two fingers pan and pinch zooms, and orbiting needs the view
  cube. With the Select tool one finger pans like in the model.
- Touch has no hover. Highlights that hover gives (the face under the
  cursor, a tool tip, the inferred constraint glyphs) show while the finger
  is down instead, and a tool's tip shows on a long press of its button.
  Once the last finger is gone nothing stays lit, also after a tap on a
  button that closed a dialog or ended a sketch.
- While a finger draws or drags a handle, the point being placed shows
  40 px above the finger with a thin line down to it, so the finger never
  hides the snap. The press that starts a drawn shape places its first
  point where the finger lands, like a tap, so a drag from the origin
  starts on it. The value box (2.4) also sits above the finger. The points
  a shape placed so far show as dots until it is drawn
  (`ToolState::pending`).
- A line drawn with a finger snaps Horizontal or Vertical from farther off
  than with the mouse (`sketch.md` section 2).
- A finger down grabs a handle within 22 px, and a tap on a handle clicks
  what lies under it.
- A finger that presses within 16 px of the axis of what it turns (a jointed
  or linked part, a turn knob, an angle or count handle, a ring of the
  manipulator) turns nothing until it has left that circle, and the turn
  counts from there (`viewport/turn_start.rs`). Its first pixels can lead
  across the axis of something small and to its other side, which turned it
  the wrong way round. A joint that also slides slides at once. A joint axis
  seen from the side has no such circle, there the turn follows the front of
  the part. A mouse turns from its first move.
- Floating panels take finger presses like mouse presses (`icara::shield`).

### 1.5 Pen

Out of 0.1. A pen acts as whatever the platform reports it as (a finger
or a mouse), with no pen rules of its own: no palm rejection, no "fingers
only navigate once a pen was seen".

### 1.6 Recognizer

- `viewport` has `gesture.rs` with a `Recognizer` that eats
  `mouse::Event`, `touch::Event` and the keyboard modifiers and emits a
  `Gesture`: its `GestureKind` (`Hover`, `Tap`, `DoubleTap`, `LongPress`,
  `DragStart`, `Drag`, `DragEnd`, `Orbit`, `Pan`, `Zoom`, `Roll`, `Cancel`,
  `DragCancel` or `TwoFingerTap`), its position, the pointer kind (mouse or
  touch) and the modifiers.
  The view cube, the handles and the sketch tools read gestures. The
  camera functions in `navigation.rs` take gestures instead of raw events.
- The timers (long press, the double tap window) run through conditional
  timers, never a 20 ms poll.
- The debug driver gets `touch ID down X Y`, `touch ID move X Y`,
  `touch ID up` (several IDs make two-finger gestures), and
  `pixelscroll DX DY [ctrl|shift]` for touchpad swipes and browser
  pinches.

### 1.7 Box selection

- Box selection lives in `viewport/box_select.rs`. A press on empty space
  (nothing a click picks but a shown datum, no handle, not the view cube)
  held in place for 0.4 s (`gesture::BOX_HOLD`) starts a box. During the
  hold a dashed square shows at the pointer with a ring that fills, from
  0.1 s in so a click shows none. Travel past the drag slop before the
  ring is full pans as before.
- A drag from there draws the box. Dragged to the right it has a solid
  `ACCENT` outline and takes what lies fully inside it. Dragged to the left
  it has a dashed `SUCCESS` outline and also takes what it crosses. Faces
  and edges count only where the view shows them (a depth grid of the view
  taken when the box starts), and what the box takes draws hovered while
  it drags. With sections shown, a face or edge counts by the part the
  sections keep. Edges behind a cap still count as shown. A box inside
  a hole misses the surrounding sketch region unless it touches the rim.
- The release selects what the box takes and replaces the selection. With
  Shift held it adds.
- A box needs travel. A mouse press released within the slop is a click
  however long it was held, so a slow click on empty space clears the
  selection and one on a sketch region a field picks picks it. A finger
  held for the hold and lifted within the slop selects nothing and keeps
  the selection.
- The box takes what the pick mode takes: in sketch mode points and curves
  (never the origin or the axes) and only with Select armed, in a Part
  faces and edges, in an Assembly whole parts (`selected_parts`). While a
  field picks, the box always adds its picks to that field, the picks of a
  field taking several (edges, faces, regions, curves, sketch points, whole
  parts, for Profiles planar faces and regions), and the sketch pattern dialog's
  Curves field passes over what it can't copy. No box takes anything while
  Plane, Axis, Snaps, Measure or Calibrate pick.
- Cmd drag (Ctrl off macOS) from empty space draws a box without the hold.
  While a field taking several picks picks, it draws one from anywhere but
  a handle or the view cube, so a Cmd drag starting on a face boxes there
  while a plain press on it picks. A field taking one pick
  (`PickField::takes_one`, `single_pick`) draws no box.
- The Select button's menu has `Box select` (`AnalysisMessage::BoxSelect`,
  `msg boxselect`, `Inbox::box_next`). Like Select it
  disarms the armed tool. Once chosen, the next drag draws a box from
  wherever it starts, also on a curve, a handle or a part, and Select
  returns after it. Arming a sketch tool or opening Measure, Section, the
  Insert picker or a dialog drops it.
- Esc or a second finger cancels a box. Two fingers then take over as for
  any drag. A box counts as a drag (`dragging`).
- A drawing tool armed in sketch mode draws no box.

## 2. Handles on the selection

### 2.1 When they show

Handles show on the selection (`viewport/selection_handle.rs`) while no
dialog, sketch, Measure, Section or comment is open, and only when the matching
tool's fit is `Complete` with nothing dropped. The fit
already knows whether the selection fills the tool, so the handle and the
suggestion bar can never disagree with the toolbar.

| Selection | Handle | Tool it opens |
|---|---|---|
| One or more flat faces | Extrude arrow on the last picked face | Extrude |
| One or more sketch regions (outside sketch mode) | Extrude arrow on the last picked region | Extrude |
| One or more edges | Edge handle on the last picked edge | Fillet or Chamfer |
| An inserted part (assembly) | The placement manipulator (`joint-alignment.md` section 8) | Placement edit, no step |
| A body, curved faces, mixed selections | none | the suggestion bar only |

- One arrow for several faces: the depth applies to all of them, each along
  its own normal, as the Extrude dialog does with several faces.
- A handle hides while its arrow shows shorter than half its length on
  screen (the view looks along it). The suggestion bar still offers the
  tool.
- A handle sits at the face's center, moved onto the face if the center
  falls outside it (an L shaped face), and for a region at its pole of
  inaccessibility (the point inside farthest from the outline), so it never
  sits on a hole.
- Dragging opens the draft on the first value away from zero. The dialog
  stays open after the release until Accept or Cancel, and the drag's
  values are the draft's opening state, so Undo never shows the defaults.
- A drag released at zero drops the draft and keeps the selection. A press
  and release in place is a plain click. A draft's own knob released at
  zero keeps the size it had last.

### 2.2 Extrude arrow

- The arrow starts on the face and points along the outward normal (for a
  sketch region, along the sketch plane's normal), 72 px long on screen with its head.
- Dragging past the threshold creates an Extrude draft holding the
  selection, with the depth following the drag. Pulling out gives a
  positive depth (Add), pushing in a negative one (Subtract), the rule of
  `Extrude::mode` today. The preview draws green and red as every draft
  does.
- The Extrude dialog (or sheet) opens as the drag starts, so the depth also
  shows in its field. Release keeps the draft open with the dialog, and
  Accept takes it. A drag released at 0 cancels the
  draft, so a drag that changed its mind leaves nothing behind.
- After release the draft's own handle takes over (the arrow from
  `ToolPreview::handle`), so the user can keep dragging the same arrow.

### 2.3 Edge handle

- A round knob at the edge's middle with a short arrow pointing into the
  material along the bisector of the two faces' inward normals. At a
  concave edge the arrow points into the empty corner, so along the arrow
  is a fillet everywhere.
- The knob sits on the edge: the middle of an arc is on the arc, not at
  its center, and a closed edge such as a cylinder's rim has it halfway
  along the edge from where the edge starts. The Fillet or Chamfer
  dialog's arrow starts there too, so a size that fails moves it along
  its arrow no farther than that size and keeps it beside the edge.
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
  the value and the unit, `Depth 12 mm`, `Radius 2.5 mm`, `Angle 90°`.
  The snap step is not shown, it shows in how the value moves.
- The box (`crates/part-workspace/src/value_box.rs`) sits 16 px beside the tip, on the side
  away from the arrow's screen direction, and stays inside the viewport,
  clear of the panels, the card of a lesson or goal and the floating buttons
  like the Joint's Offset box (`view_frame::box_covers`). On touch it sits above the finger.
- Clicking or tapping the box makes it a text field holding the number with
  the dialog field's rules (expressions, parameters, units). Enter commits,
  Esc restores the value it had. The box shows the value the preview
  uses, so while the dialog field holds text the number refuses, the box
  reads the value from before the typing.
- The box stays after release while the draft is open, and hides once the
  dialog closes.
- A value the step can't build keeps the handle where the step's last build
  placed it, moving with the value, so the handle and its box stay to drag
  or type the value back while the status block names the failure.
- A value so far out that the arrow points away from the eye hides the
  arrow, and the box moves beside the handle's start, still taking keys.

### 2.4.1 Typing a value

- A step dialog with numbers has one number that takes typing: the
  step's first number (Extrude depth, Fillet radius, Chamfer distance,
  Revolve angle, Shell thickness, Draft angle, Hole diameter, Pattern
  count) when it
  opens (`PartWorkspace::typing_target`). It takes typing while a pick
  field picks, so Extrude opens with
  Profiles picking and its Depth ready. While an Image calibrates no number
  takes typing until both points are clicked, then the calibration's Distance
  does, and Enter waits for it.
- That number shows it: its value box is outlined in the accent color, or
  its dialog field when no box shows for it (no handle on screen yet, like
  before a profile is picked, or a number without a handle).
- A digit, `.`, `-`, a letter, `_`, `(` or `=` typed while no text field has
  the focus (`keys::shortcut`) replaces the
  number with what was typed and keeps typing in the box, or in the dialog
  field when no box shows for it. So `width-40` is that formula and never
  `-40`. This holds for every letter, also those that are shortcuts without a
  dialog, like S, H and U, and for F, which frames the view only while no
  number takes letters. A `=` in front, as a spreadsheet wants it, is left
  out of the kept text. Keys with Cmd, Ctrl or Alt stay shortcuts, and so do
  letters while no number has the outline, like in the Text dialog or in an
  Image that waits for its two points. Keys that follow add to it, also before
  the field has the focus. The preview follows each key. In a step's
  numbers and a sketch pattern's numbers, text the number refuses previews
  the value it had before the typing, so `10+` or `bore/0` never previews
  10. A click on the box or the field still opens it with its
  text selected, for an expression.
- Every field for a length refuses one over 1 km either way from 0 with
  "Enter a length of at most 1 km.": the numbers of steps, dimensions,
  sizes typed while drawing, sketch patterns and fillets, Section, a
  placement or joint, a parameter read as a length and its overrides. A
  longer length a saved project has, or one a changed parameter leads to,
  stays and builds, and its field takes it unchanged.
- Enter keeps what was typed and ends the typing. Enter with nothing
  typed finishes the dialog like Accept, so Enter twice types and
  finishes. The sketch is the exception: Enter with nothing typed stays in it.
  With the keyboard's ring on another control than Cancel Enter does the same
  (`steps.md`, Keyboard).
- Tab keeps what was typed and moves the keyboard's ring to the dialog's
  next control (`steps.md`, Keyboard). Typing goes to the number with the
  ring, else to the next number after it, from the last back to the first.
  The ready outline shows which.
- Esc while typing puts back the value the number had, one rung of the
  Esc ladder before the others, and leaves no undo step, so an unchanged
  dialog still closes on the next Esc. When the draft changed otherwise
  since typing started (a pick), Esc puts back only the number, as its own
  undo step. A click inside the field being typed into keeps the typing.
- Fields show their value rounded, so the shown text stands for the value
  itself: 10 mm shows as 0.3937 in, and a value box or a field opened and
  left, Esc, refused text and the shown text typed again all keep 10 mm.
  The numbers of sketch patterns, offsets and fillets, a dimension and an
  Image's measured distance do the same. A size typed while drawing is the
  text.
- The typing is one undo step of the draft, like a drag.
- A kept value (Enter, Tab or leaving the field, also in the value box)
  moves the view only when what the draft adds or removes
  (`DrawnPoints::changed`) reaches under a panel or out of the view. It
  pans the scene into the free area first, keeping the zoom, else frames
  like an opening dialog (`framing.md`). After a zoom the user chose it
  zooms out only when the change can't fit at that zoom, unless a press in
  the view kept it, so a close-up on a small edge stays while its fillet
  changes.
- While a menu, the pick list or a confirm question (the Delete parameter
  confirm) is open, digits, letters and Enter do nothing to the dialog behind it. The
  open list of a Hole's or Thread's Size takes them itself (`hole.md`).
- While the question before deleting a step, a part or a parameter shows,
  the letters of the tools, S and Space for the tool search, F2, H,
  Delete, the arrow keys, Undo and Redo do nothing either. Enter deletes, unless the
  ring is on `Cancel`, and Esc cancels.
- In sketch mode a digit nothing takes shows what to do
  (`PartWorkspace::drop_sketch_typing`): "Press D to dimension the selection"
  while the selection shows its size, "Pick what to dimension first" with
  Dimension armed, else "Press D, then pick what to dimension". Sketch notices
  like this float above the suggestion bar (`Panels::notice`), so the
  dialog never moves, and a notice past six words shows longer the more
  words it has (`history::notice_time`) and stays while the pointer is on it (6.8).
- The sketch pattern dialog's numbers take typing the same way while no
  field has the focus (`PartWorkspace::pattern_typing_target`): a digit or a
  letter replaces the number and focuses its field, Esc puts it back, Tab moves
  typing to the next number and Enter keeps the typed value, or with
  nothing typed accepts the pattern.

### 2.5 Snap steps

- A length snaps to a round step that follows the distance dragged from
  the value the drag started at: the largest of 0.01, 0.02, 0.05, 0.1,
  0.2, 0.5, 1, 2, 5, 10, 20, 50, 100 mm that is at most a fifth of that
  distance and at most a tenth of the value. A 20 mm extrude dragged a
  little snaps to the zoom's floor (21, 22 mm where 1 mm spans 4 to 8 px),
  dragged 5 mm out 1 mm steps, dragged 10 mm out 2 mm steps (30, 32 ...),
  dragged 30 mm out 5 mm steps (50, 55 ...). Pulling back toward zero gets
  finer steps again, so small values stay reachable. The value is the
  dragged value rounded to a multiple of the step, so snapped values stay
  round and the arrow tip stays under the pointer.
- In a document in inches the steps are 0.001, 0.002, 0.005, 0.01, 0.02 and
  so on up to 10 in, by the same rules, so a drag stops at 0.55 in and not at
  0.551. The finest step of a finger, 1 mm below, is 0.05 in there, and so is
  the step of the move arrows and the center square of a Move or an image.
  Centimeters and meters use the millimeter steps, which are round in them.
- The ground grid has its lines at round inches in a document in inches,
  major ones at 1, 10 or 100 in with ten minor ones between.
- Zoom only sets a floor: a step never spans less than 4 px on screen
  along the handle with a mouse and 8 px with a finger (the floor is the
  smallest of the same steps that does). Near the start of a drag the
  step is that floor, and zoomed out far small values snap coarser, never
  finer than the hand can hit.
- A finger drags a length by its travel along the handle's direction on
  screen, at least at the view's scale and slow enough that a step of a
  tenth of the value, at least 1 mm, spans 8 px. A fillet knob seen nearly
  end on, or a 2 mm fillet on a small part seen whole on a tablet, then
  steps by 1 mm, and the knob lags the finger, which covers it anyway
  (`value_handle::Travel`). The arrows of an exploded view follow the finger
  one to one like the Move arrows, since their parts move far from 0.
- An angle step is 15 degrees while the knob's circle is under 150 px in
  radius on screen, 5 degrees under 600 px and 1 degree above. The angle
  of a Draft is a few degrees, so its knob always steps by 1.
- Shift (mouse, touchpad) drags without snapping. On touch the user zooms
  in or types into the value box.
- With a mouse the floor is computed when the drag starts and kept for
  the drag, so zooming with the other hand doesn't make the value jump.

## 3. Suggestion bar

### 3.1 Place

- The bar (`Panels::bar`, filled by `crates/part-workspace/src/suggestions.rs` and
  `crates/assembly-workspace/src/suggestions.rs`) is a floating panel at the bottom of the view,
  16 px above its bottom edge, centred in the width right of the left
  column and, while one is open, a floating dialog, whatever their heights
  (`view_frame::suggestion_bar_place`). It never follows the cursor.
- Its size is fixed per size class: a label, five tile slots and `More` on
  Wide and Medium, three tile slots and `More` on Compact and Phone, in a sketch on Phone four slots without `More` (5.5)
  (`icara::suggestion_bar::Shape`, `Layout::bar_size`, beside a side sheet
  too). Slots without a tile draw dashed. On Phone the label is a line
  above four equal tiles.
- It is drawn in every document while no dialog (a step's, the sketch
  pattern's, Section, Flat pattern, Insert, Move, Joint) and no Measure is open. It never
  hides for a selection, a drag, a menu or the pick list. During a drag it
  is greyed and takes no presses.
- The label names the selection (`1 face`, `2 points`, `Extrude 1`), or the
  state while nothing is selected (`Empty part`, `Nothing selected`, in
  sketch mode the sketch's name with its free count). Under the name of a
  selected Hole row stands its thread or screw size, if it has one (`hole.md`).
- While a tool is armed (a sketch tool, or Sketch while it picks a plane)
  the label is the tool's name with its prompt under it
  (`sketch_mode::next_click`, `constrain::prompt`), and the first tile is
  `Done`, which does what Esc does, except that it ends a running Line
  chain and the tool at once. A tool that takes several picks shows
  them as numbered chips in pick order in place of the other tiles
  (`constrain::next_picks`): picked ones ticked, the next one outlined in
  `ACCENT`.
- A two-finger undo notice shows above it. The card of a lesson or goal makes
  room for the notices there and for a sketch's prompt on Phone
  (`lessons.md` section 4.1).
- On Wide and Medium every notice and the file banner center like the bar, in
  the width right of the left column and a floating dialog. A dialog that
  leaves them less than 440 px doesn't count.
- A step accepted although it doesn't work, new or edited, says so in a notice
  there (`crates/part-workspace/src/failed_step.rs`), since otherwise only the
  red mark of its row does: "Fillet 1 doesn't work yet." and its error, with
  `Edit`, which opens the step, and `Undo`, which takes the Accept back while
  nothing else changed since. It goes after 20 s, once a dialog opens or the
  step works or is gone. In a narrow window its buttons stand under the text.
- The shell's file banner (file errors, and the notices of `saved-format.md`
  sections 3 and 12) sits above it and the bottom buttons too, where the
  workspace's notices sit, below a notice that shows at the same time, and
  its message wraps before its close button in a narrow window. While a
  sheet is open (5.2) both sit above a bottom sheet and its floating
  buttons or beside a side sheet, and over an open drawer (5.1). On the
  Projects page it sits above the bottom buttons as well.
  The file banner draws over everything else on the page and its close
  button always works, also while a modal dialog or a question like
  `Delete` keeps the rest of the page from taking presses. While the tool
  gallery or such a question shows in a small window, the banner sits at
  the top of the window, clear of the buttons. In a wide window it sits
  left of the open gallery.
- `More` opens the tool gallery (5.3), which starts with a group `For this
  selection` holding every candidate, called `Next` while nothing is
  selected.
- A message of the file banner ends when the user goes to another page (a
  page of the Projects tab, or another document tab), when a later file
  action works or the project it is about is deleted, or with its close
  button. One reported on the way to a page shows on that page. These stay
  on every page instead, until they are solved or closed: a save that
  failed, for as long as any project still waits for its next try, where
  changes that could not be saved are kept, and settings or a user of the
  install that could not be read and start over. When a later message
  takes the place of one of these, it comes back as that message ends.
- Framing counts the bar as covered in every mode.
- When a dialog closes and the bar comes back, the view frames the scene
  again when it was framed beside the dialog, else it pans what it draws out
  from under the bar and the panels (`framing.md`, A dialog closing).

### 3.2 What it shows

The hint follows the last input even when the selection stays the same.
For example, the same empty Part shows “Click a plane” after a mouse move
and “Tap a plane” after a touch.

![The suggestion bar after a mouse move.](../screenshots/suggestions-mouse.png)
![The same suggestion bar after a touch.](../screenshots/suggestions-touch.png)

Each kind of selection has a fixed list of candidates in order. A step
offered for a selection needs a `Complete` fit so it opens with its inputs
filled. With nothing selected, a step can ask for its inputs when opened
and stays out of the bar if it is unavailable. Wide and Medium show the
first five candidates that pass, Compact and Phone the first three. The
rest are in the gallery behind `More`. Non-step actions (Measure, Hide, Ground,
constraints) have their own checks.

| Selection | Candidates in order |
|---|---|
| Nothing, empty part | Sketch (opens the plane picker), Import |
| Nothing, a part with sketches but no body | Sketch, Extrude, Revolve |
| Nothing, a part with bodies | Sketch, Measure, Export |
| An origin plane | Sketch on it, Datum |
| A datum in the view (`picking.md`) | Sketch on it, Datum, Section at it, Measure, Hide, Edit |
| A datum and other picks | Mirror (faces and one datum), Measure (one other pick) |
| One flat face | Sketch on face, Extrude, Hole where the face was clicked, Shell with this face open, Delete face, Measure, Comment, Fillet its edges, Offset face, Move face, Export DXF |
| A flat face that is mostly opening | Lid, Sketch on face, Extrude, Hole where the face was clicked, Delete face, Measure, Comment, Fillet its edges, Offset face, Move face, Export DXF |
| Several flat faces | Measure (two faces), Extrude, Shell with these faces open, Delete faces, Fillet their edges |
| A thread (`thread.md`) | Edit thread, Measure |
| Curved faces, or curved and flat ones | Measure (two faces), Thread (a round one), Fillet their edges, Offset face, Move face, Thicken, Delete face, Shell with these faces open, Comment (one face), Measure (one face) |
| One straight edge | Fillet, Chamfer, Comment, Measure |
| A circular edge | Fillet, Chamfer, Circular pattern around its axis, Hole at its center, Measure, Comment |
| Several edges, or edges and faces | Fillet, Chamfer, Measure (two picks) |
| A body (Parts row) | Move, Pattern, Material and color (`materials.md`), Hide, Flat pattern |
| Sketch regions (outside sketch mode) | Extrude, Revolve (when the sketch has a line), Edit sketch and Export DXF (when all are in one sketch) |
| Sketch curves or points (outside sketch mode) | Hole, Edit sketch and Export DXF (when all are in one sketch) |
| A Datum row | Sketch on it before Edit, otherwise as a step row |
| A step row | Pick again (when a failed input can be picked again), Edit, Pattern (an Extrude, Revolve, Sweep, Loft, Coil, Hole, Fillet, Chamfer or Pattern, greyed while the model has no face of it, left out for a step with a repair), Hide or Show (rows with an eye, greyed while suppressed), Suppress or Unsuppress, Roll back to here (Roll to end on the row rolled back to, greyed on the last row at the end), Delete |
| Sketch mode, an empty sketch | Line, Rect and Circle (not on Phone, whose strip has them), Finish |
| Sketch mode, nothing selected | Finish and extrude (regions shown, greyed with its reason until something is closed, left out while a step uses the sketch), Finish, Show free (Hide free in its place while it shows, left out while nothing is free) |
| Sketch geometry of one polygon, fillet, chamfer, pattern or offset | Edit polygon, Edit fillet, Edit chamfer, Edit pattern or Edit offset, then as below |
| One sketch line | Dimension, Horizontal, Vertical, Construction, Delete |
| One circle or arc | Dimension, Construction, Delete |
| One sketch point | Coincident with the origin, Dimension, Delete. For a point only splines of three or more points use, Remove point comes first in place of Delete |
| Two sketch points | Coincident, Horizontal, Vertical, Distance, Symmetric about the Y axis, about the X axis, Delete |
| Three sketch points | Midpoint (the tile names the point between), Delete |
| Two points and a line | Symmetric, Construction, Delete |
| Two lines and a third line or axis | Symmetric, Equal, Construction, Dimension, Delete |
| Two sketch lines | The constraint that fits best first (Perpendicular near 90°, Parallel near 0°, else Angle), then Equal, then the other of the two, then Construction, Delete. For two lines about in line, unless it would collapse a line between them: Collinear, Equal, Parallel, Delete, Construction |
| A line and a circle or arc | Tangent, Distance (from the line to the center), Construction, Delete |
| Two circles or arcs | Concentric, Equal, Distance (center to center), Construction, Delete |
| A point and a line | Coincident, Midpoint, Distance, Construction, Delete |
| Four or more lines | Equal, Construction, Dimension, Delete |
| One spline | Add point, Construction, Delete |
| A spline or a projected curve with another curve | Tangent, Construction, Delete |
| A point and a spline or projected curve | Coincident, Construction, Delete |
| The end of a spline's arm, alone or with a line, curve or point | Horizontal, Vertical, Parallel, Tangent, Dimension, Delete |
| One sketch text | Edit text, Construction, Delete |
| Any other sketch selection | Construction, Delete |
| Any sketch selection Fix takes, after its own candidates | Fix, or Unfix when all of it is fixed |
| Assembly, nothing selected, no parts | Insert, New part |
| Assembly, nothing selected, parts placed | Insert, New part, Joint |
| Assembly, its parts shown apart | Put together, then the tiles of the selection, or Insert, New part and Joint with nothing selected (`assembly.md` section 12) |
| One part | Joint (greyed with one part placed), Move (Edit joint, with its joint's glyph, for a part a joint places, greyed for a grounded or held one), Pattern (Edit pattern when one copies it, Fill holes when it fits free holes), Edit in place (greyed with its reason, `edit-in-place.md` section 1), Open, Hide or Show, Ground or Unground |
| The part Insert just placed | Insert, then as One part, until something else is selected or a dialog opens |
| Two parts | Joint (both snaps filled, not for two copies of patterns), Measure, Pattern |
| More than two parts | Pattern |
| A pattern's copy | Joint, Move (greyed, its tip says what holds it), Edit pattern, Leave out, Take out, Open, Hide or Show |
| A pattern row | Edit pattern, Hide copies or Show copies, Delete |
| A joint or motion link row | Edit, Delete |
| A part inside a placed Assembly (`assembly.md` section 16) | Edit in place (greyed with its reason), Open, Open the Assembly it is in, Hide or Show |
| A joint's motion plays | Stop |

- The tiles of a sketch keep their places once something is drawn, so a
  learned place never holds another button: what can't run yet is greyed,
  and what doesn't apply is only ever missing at the end of the row. An
  empty sketch has tiles of its own.
- With nothing selected in a part with a body, the label's second line says
  `Click a face or an edge`, which is how the rest of the bar is reached.
- Fillet its edges shows only while one of the faces has a sharp edge, so
  a face whose edges are all rounded doesn't offer it, and for flat faces
  it comes last.
- A greyed tile that has a reason gives it as its tip, as the row menu
  does (`Edit in place` on a placed assembly).
- A line already held horizontal or vertical gets neither Horizontal nor
  Vertical. Dimension shows while more picks can still complete it, so one
  point offers it.
- Two selected parts open Joint (also from the toolbar or J) with both
  snaps on the parts' origins, Flip on so the parts keep their turn, and a
  grounded part as Snap 2 (`new_joint` in `assembly-module`). Measure
  takes selected parts as picks and measures their minimum distance.
- Some candidates send picks to a field the preselection wouldn't choose on
  its own (the circular edge goes into Pattern's Axis field, not its
  Steps field). A candidate is a tool plus a preset: the pattern type
  and which picks go into which field. The fit is judged with the preset,
  and such a candidate also shows when its fit is `Partial` with nothing
  dropped.
- Sketch constraint candidates come from `constrain::evaluate`, which
  already rates every constraint for the picks, plus the angle between the
  lines for the order.
- "Finish and extrude" finishes the sketch and opens Extrude with its
  closed regions picked, those inside an odd number of hole loops left out.
  When the drawn curves alone close a region (pattern copies count as
  drawn), it picks only the regions inside the filled regions of the drawn
  curves alone: ribs drawn on a projected edge or a circle drawn in a
  projected face extrude alone, and a rectangle drawn around a projected
  face extrudes whole. A projected edge an Offset copies counts as drawn
  too. An Offset copy draws a wall beside its source,
  also for a tool opened by hand, judged per region by a point inside
  it: a region inside an outward copy's closed loop of an outline and
  outside that outline is filled when it lies inside an even number of
  the other closed loops of the curves without such copies, any other
  region when those curves fill it, and never one inside an inward
  copy's closed loop of an outline. An outline is a closed loop of
  sources those curves fill just inside. So outward offsets of an
  outline add every ring to the plate, an inward one leaves only its
  wall, holes stay holes wherever they lie, an offset of a hole changes
  nothing. Copies of an open chain bound regions like any other curve, so
  a bent sheet drawn as a chain, its offset and a line across each end
  extrudes whole. A sketch whose drawn curves close nothing picks every
  filled region. When the last region went just before the press, the
  sketch stays open and the notice "The sketch encloses no region to
  extrude" says why.
- A constraint or dimension shows only when it takes freedom, as today.
- No candidate is specific to one drawn shape. A rectangle gets what its
  four lines get.
- In an empty part the origin planes show and pick without a tool
  (`origin_planes`): a picked one is the selection, offers Sketch on it and
  Datum, seeds the Plane of Sketch, Datum and Image, and drops on Esc or a
  click on nothing (`ViewRequest::PlaneMissed`). The planes stay in view
  after both, as long as the part has no step.
- Lists are static, never learned from use.

### 3.3 Relation to the toolbar and tool fits

One `tool_fits` answer drives four things, so they never disagree:

| Fit | Toolbar (wide) | Toolbar (small screens) | Handle | Suggestion bar |
|---|---|---|---|---|
| `Invalid` | Greyed, tip says why | Greyed, tip says why | none | never |
| `Partial` | Enabled, tip names dropped picks | Enabled, in the row or its group's menu (5.3) | none | in the gallery behind `More` |
| `Complete` | Enabled, tip names dropped picks | Enabled, in the row or its group's menu | when listed in 2.1 | candidate |

- On every size a press on a greyed tool shows its reason in a callout
  under the button for 3 seconds or until the next press anywhere or another
  tip, so one tip shows at a time, the same text the tool gallery writes under
  it (today the press does nothing and only hover shows the tip). On touch
  a long press shows the same callout for an enabled tool.
- The tip of every tool, in a Part, a sketch, an Assembly and a Drawing,
  first names the tool with its key, or says why it is greyed. Once the
  pointer rested on the button for 0.8 s the tip grows: the reason, the
  tool's name, drawings of what it takes and what it makes, and two or
  three short sentences on what it does and what to pick first
  (`Tool::help`), in words that fit a mouse and a finger: pick or press, not click. A press closes it until the pointer comes back. Undo and
  Redo only name what they change.
- A drawing tool shows one drawing with its clicks as numbered dots, a
  constraint the curves before and after it. Tools that make the same body
  from a flat face each name the case only they are for: Offset face a hole
  that grows, Move face a hole that shifts, Thicken a layer of even
  thickness, Extrude a shape pulled straight.
- A tool without that text fails the test
  `every_tool_of_every_workspace_explains_itself`.
- In the tool gallery a tile shows no name while hovered, since the tile
  has it, and grows the same tip. In a menu of the toolbar the grown tip
  opens beside the menu, so the entries below stay in sight. A long press
  opens the grown tip at once, in the toolbar, on the strip, in the gallery
  and in these menus, also right after a tap on a greyed tool. Once the finger lifts a greyed tool shows its reason
  for 3 seconds as after a tap. Without room below, a tip opens above.
- A press of the mouse closes the tip of what it hits, a tool, a row, a
  field or an option of a dialog, until the pointer has left that place in
  the window. So no tip covers the dialog a press opened, also where the
  press greys the tool or moves another row under the pointer. Only the
  reason of a tool that was greyed before the press shows.
- `ToolFit` stays as it is. The suggestion bar adds a `Suggestion` list to
  the workspace boundary: `Panels::bar: Option<SuggestionBar<M>>`, whose
  suggestions have a label, a glyph and the message to send. The
  shell draws the bar, the workspace decides its content.
- `icara::Tool` has `fit: Fit { Invalid, Partial, Complete }`, so the
  shell's tool gallery can mark the tools the selection completes without
  knowing the workspace.

## 4. View cube and its menu

- The cube stays in the top right corner below the header, with hover
  highlights on a face, edge or corner, clicks on them that animate the
  camera to them and frame the scene, and drags that orbit, in sketch mode
  too. Only the cube's own shape takes the mouse, the rest of its square
  passes to the view. Clicking a face (or `msg view:` with a face) ends
  orthographic, and the first orbit afterwards returns to the chosen
  projection. Edge and corner clicks end in the chosen projection.
- The cube, its labels and its axes have smooth edges at every scale
  factor, like the grid and axis lines, the outlines of planes and previews
  and the handles in the view. Straight ones that run along the pixels, as
  in the straight views, are sharp. The letters of its axes show whole.
- One small button under it (`View ▾`, a toolbar group of one) opens a
  menu of six rows, which fits a phone held upright without scrolling:
  - Home view, Look at sketch in its place in sketch mode
  - Fit (F)
  - Look from, a submenu of the standard views Top, Bottom, Front, Back,
    Left and Right, for touch and for the sides the cube hides
  - Orthographic (O), checked while it is on
  - Ray traced, checked while it is on, then with Studio floor, Edges and
    grid and the submenu Preview finish below it (see
    [the live view](ray-traced-view.md))
  - Save view, greyed in sketch mode and left out in an inline part's tab
    ([named views](named-views.md) section 1)
- The menu holds what changes the picture. The directions are on the cube
  and in Look from, the named views in the Views panel (5.1), and the
  settings of the app in a box of their own (`settings.md`).
- A submenu opens to the right of its menu, to the left where the right
  has no room, and moves to stay inside the window.
- Home view animates back to the iso view.
- Orthographic (or `O`) switches the projection, saved with the document's
  camera (`saved-format.md` section 6), also in a view that was not moved.
  Its check follows the projection on screen, so after a face click it is
  checked and a press goes back to perspective. Sketch mode always views its
  plane orthographically, leaves it out of the menu and restores the choice
  when it ends.
- On touch the cube takes taps on its faces, edges and corners like clicks,
  and one finger dragging on the cube orbits. On phones it is 64 px wide
  instead of 96 px. A finger's tap in the cube's square beside the cube
  (100 px wide on phones) takes the face nearest to it of those the camera
  sees, so a face takes a finger over more than it draws. In sketch mode
  such a tap reaches the sketch.
- F still fits while no number takes letters (2.4.1), O still toggles the
  projection, a double tap on empty space fits.

## 5. Screen sizes

Sizes (`layout::SizeClass`, `layout::Page`) use the window's logical
width, divided by the `Size of the interface` (`settings.md` section 5). A window shorter than 560 px counts
as one class smaller, so a phone held sideways (844 x 390) is Phone, not
Compact. On Compact and Phone the orientation also counts: a window wider
than tall is landscape.

| Class | Width | Devices |
|---|---|---|
| Wide | 1280 px and more | desktop, laptop |
| Medium | 900 to 1279 px | tablet landscape (1024), small laptop windows |
| Compact | 600 to 899 px | tablet portrait (768) |
| Phone | under 600 px, or a short window | phones (390), phones held sideways |

What changes per class:

| Part | Wide | Medium | Compact | Phone | Phone landscape |
|---|---|---|---|---|---|
| Design, Parts, Views, Parameters | Left column as today, the panel button hides it | Drawer, open by default, floats over the viewport | Drawer, closed by default | Drawer, 85 % wide, closed by default | Drawer, at most 340 px, closed by default |
| Panel button | In the title box, at the view's top left while the panels are hidden | same | Floating at the bottom left of the view | same | same |
| Step dialogs | Float next to the panels, else right of the panel button | Float next to the open drawer, else right of the panel button | Bottom sheet, side sheet in landscape | Bottom sheet | Side sheet on the left |
| Toolbar | `Invalid` tools greyed, those that don't fit in a menu of their group | same, then `All tools` | same | None, `More` in the suggestion bar, a tool strip in a sketch (5.5) | same |
| Document tabs | Tabs | Tabs, scroll sideways | Document switcher floating next to the panel button | same | same |
| Share | Right end of the tabs | same | Round button floating at the bottom right | same, left of Undo | same |
| History group | Undo, Redo, Export, 3D print | same | Undo, Redo | Undo and Redo floating at the bottom right, in History `Tools` | same |
| Header | Tab strip and toolbar | same | Toolbar only | None | None |
| Suggestion bar | Bottom center | same | Bottom, right of the floating buttons | Right above the floating buttons | Between the floating buttons |
| View cube | 96 px, `View ▾` under it | same | same | 64 px, `View ▾` under it | same |
| Touch targets | 28 px | 28 px, 44 px after a touch | 44 px | 44 px | 44 px |

Export is in the document menu (5.4) on every size and in the tool
gallery's Document group (5.3) on Compact and Phone. There is no `⋯` menu.
While the document has nothing to export (no body and no selected sketch, no
placed part or none with a body) Export is greyed with what to do as its
tip. Hidden parts count, since its dialog offers them (`export.md`). 3D print
(`print.md`) stands beside Export in all these places and is greyed while
there is no body. While a dialog is open in an Assembly both stay in their
place, greyed with "Press Accept or Cancel in the open dialog first", so no
button of the toolbar moves when a dialog opens or closes.

A window moving between Wide or Medium and Compact or Phone shows the
panels by its default. The shell places the workspace's dialog
(`Panels::dialog`): floating on Wide and Medium, else a bottom sheet in
portrait and a side sheet on the left in landscape, with the floating
buttons and the suggestion bar on its edge. A floating dialog taller than the
window scrolls its inputs between its title and its status block and
footer, which stay.

Navigation follows two patterns. Wide and Medium keep the tab strip and
the header. Compact and Phone have no tab strip and float the document
switcher next to the panel button, on the Projects page too (5.6).

### 5.1 Panels and drawer

- The side panels scroll as one list: the title box, then Design, Parts,
  Comments, Views and Parameters in a Part, Parts, Joints, Comments, Views
  and Parameters in an Assembly. On Wide they are today's column, on the
  smaller sizes a drawer
  over the view. Neither has a close button.
- Views lists an Assembly's exploded views (`assembly.md` section 12), then
  the user's sections (`section-measure.md`), then the document's named
  views (`named-views.md`), each row with its own icon, eye and menu. It
  shows once there is one of them.
- Parameters without a row is only its title with `+ Parameter`, the one
  way to the first parameter, also where the panels don't fit.
- One panel button shows and hides them on every size: a sidebar glyph (a
  frame with a left column), not `☰`, since it hides a panel rather than
  opening a menu. It shows pressed while the panels are shown.
- On Wide and Medium the button sits at the left of the title box while
  the panels are shown, and stays in that same spot at the view's top left,
  floating with a shadow, while they are hidden. So a second press is
  always where the first one was. Wide and Medium show the panels by
  default, and an open dialog moves left beside the button while they are
  hidden. The camera frames the wider free area then.
- On Compact and Phone the button floats at the bottom left of the view,
  in reach of the thumb. While the drawer is open it moves to the drawer's
  right edge, so the button that opened it stays under the thumb. On a
  phone held upright the switcher and Undo and Redo hide while the drawer
  is open, the dimmed view takes the rest.
- On Compact and Phone the open drawer dims the view behind it. A tap on
  the dimmed view, a swipe toward the edge, Esc (with the title menu and a
  title rename in it) and opening a dialog close it. So does every change of
  what the view shows: another tab or document, a new one, editing a part in
  place and going back from it. Esc closes a row
  menu open in the drawer first, on its own. The tap only
  closes, it never picks, and the selection stays as it was, a row
  selected in the drawer included.
- On Compact and Phone every notice shows above the open drawer, the one
  of a long build with its Stop included, so a refusal of one of its rows
  (a step move, `design-panel.md`) is seen. A tap on a notice there
  reaches the row under it, only Stop takes its own.
- Selecting a row in the drawer selects in the view as on desktop. On
  Compact and Phone the drawer closes over what a tap in it opens: a step
  or joint to edit, any other dialog and the Insert picker, a part opened
  in its tab or edited in place, `‹ Back to ...`, `Show assembly`, `Show in
  project` and History. What only changes a row (the eye, a fold, ground,
  suppress, a rename, a parameter) leaves it open.
- When the panels don't fit the left column or the drawer, Parameters
  folds to its title row, which then shows its count, and Views too when
  that is not enough, before any panel gives up height
  (`ShareColumn::folding`, `workspace_kit::look_up`). While they fit,
  nothing folds by itself.
- A press on a folded title opens that panel and lets the other of the two
  fold, for the session and every tab of the workspace. Adding or editing
  a parameter opens Parameters the same way, saving or renaming a view
  or an exploded view opens Views. A panel folded with its chevron stays folded until it is
  opened.
- When they still don't fit, the first panel (Design, an Assembly's Parts)
  keeps at least the lower of its content and 40 % of the column, and the
  others give up height in proportion to their content down to three rows
  each (`icara::share_column`, `icara::panel::height_of_rows`). When that
  doesn't fit either, the first gives up its 40 % down to three rows, no
  panel goes below the lower of its content and three rows, and a column
  still too short scrolls like the drawer. A panel that gives up height
  scrolls inside itself.

### 5.2 Sheets

- On Compact and Phone a step dialog becomes a sheet. In a portrait window
  it lies across the bottom, in a landscape window down the left side, so
  the view keeps a square working area. A long title wraps in the space
  beside the sheet's button, so its label and arrow stay visible.
- Where the inputs of a sheet or a dialog scroll, the scrollbar lies beside
  them, outside the margin they keep on both sides.
- A bottom sheet has two heights: short (title, the inputs down to the
  first number field, else the first pick field or checkbox, the status
  block and the footer, `icara::first_input`, `icara::short_end`) and full
  (every input). Both take at most 60 % of the window unless the sheet
  needs more room for one input row above the keyboard. It opens short,
  so the preview stays visible. A labelled button in its header
  (`All inputs ⌃`, `Fewer ⌄`) switches, and so does a tap on the title.
  A grab bar above the title drags between the two heights and snaps to
  the nearer one, a tap on it switches. A drag down past half the short
  height collapses it to its title row, status block and footer, and a
  tap on the title, `Inputs` or the grab bar opens it short again, as does
  typing into a dialog number. The draft stays open, since it closes only with Cancel or
  Accept.
- Inputs a dialog pins (`icara::Dialog::pinned`, the Material dialog's Bodies,
  search field and buttons) stay under the title of a sheet while the rest
  scrolls. If less than one field fits below them, they scroll with the
  other inputs. Such a bottom sheet has only its full height.
- A side sheet runs from under the header (the window's top on Phone) to
  the bottom and is at most 320 px or 42 % of the width wide. It shows
  every input and scrolls, so it needs no heights. It collapses from
  `Hide` in its title row to a box at the top left and opens from
  `Inputs`. Collapsing, opening, growing or shrinking a sheet frames the
  scene like a dialog moving place.
- The footer (Cancel, Accept) stays at the bottom of the sheet and runs to
  its outline like a floating dialog's, square where the sheet meets the
  window edge, also while a button is hovered or pressed. The status
  block, then what the step still needs before Accept, sit right above the
  footer, in the dialog and the sheet (also in an Assembly's Insert, Move
  and Joint dialogs), so a press on an option never moves
  the rows above it in a dialog or a side sheet (a bottom sheet grows upward by that line). Options that drop
  an input keep its row in place (Extrude's All shows a greyed Depth
  reading "Through all" and its To next one reading "To next").
  Extrude opens through Operation. Hole opens through the numbers under
  Extent, with End face in place of Depth for To face. A short sheet of a
  Midway Datum, which has no number, ends at
  its Second plane, and that of a Split at its "Split with" field.
- The camera frames the free area beside or above the sheet
  (the sheet counts as covering that side), and
  above the floating buttons riding on it, again when a bottom sheet grows
  or shrinks between its short and full height. Of the area beside the view
  cube and the area below it and its `View` button, framing takes the one
  where the scene, by the shape of its box seen from the camera's
  direction, shows largest next to the open dialog, also
  beside or below a floating dialog. A window moving between floating
  dialogs and sheets while no dialog shows pans the scene out from under
  the panels and the suggestion bar at the zoom it has.
- The Joint sheet opens short down to Motion, so both snap fields and the
  choice that follows them show.
  Once both snaps are picked, the view moves only when the moved part
  reaches under a panel or out of the view: it pans the scene into the
  free area when it fits there, frames it at a zoom framing chose, else
  pans the moved part in, and keeps a close-up the moved part doesn't fit.
- The sketch dialog and the sketch pattern dialog become sheets too.
  Workspace dialogs that aren't steps (Export, Section, Insert) become full
  height bottom sheets in portrait and side sheets in landscape. A Delete
  confirmation stays an opaque box in the middle at every size and closes
  the drawer like opening a dialog.
- On Phone a sketch has no sheet. A chip at the top left names it
  (`Sketch 1 on XY`, `workspace::Layout::chip`), shows the pick prompt
  under it and opens a popover with Plane, Offset, the three checkboxes,
  the status block and `Cancel sketch` across its bottom from edge to edge
  (`icara::Dialog::chipped`). The
  chip carries a warning mark while the status block holds an error or a
  warning or the Offset holds no value. A press outside the popover, Esc or
  the Plane field picking closes it, and framing counts only the chip.
- To make this possible, `Panels` gets `dialog: Option<Element>` as its own
  slot beside `overlays`, so the shell decides where the dialog goes.

### 5.3 Hidden tools

- Wide, Medium and Compact show the tools in toolbar order and grey the
  ones that can't run with their reason. Nothing in the toolbar scrolls.
  The history group stays put at the left and `All tools`, a button
  of its own, at the right, since it opens every group, not more of one.
  It shows on Medium and Compact even when every tool fits, and Wide has
  Search there alone. Phone shows no toolbar.
- In History the toolbar and the gallery hold only the tools that work there,
  without `All tools` (`history.md` section 6).
- When the tools don't all fit, some leave the row, and their group ends in
  a `more` button that opens a menu of them (`icara::fitting_toolbar`). It
  reads `4 more`, or `3 tools` for a group that shows none, and its tip
  names the group. A group doesn't hide a single tool, whose button needs no
  more room than the `more` button, unless that button is there anyway for
  the kinds of its tools.
- Which tools leave is a fixed list for each toolbar (`TOOL_PLACES` in
  `crates/cadara/src/tool_places.rs`), so the row changes with the width
  and once with touch density (5.5), whose buttons are larger, but never
  with the selection, the tool that runs or what was used before. A test
  fails for a tool that is in no list.
  In a Part, Sketch, Extrude, Hole, Fillet and Chamfer follow Select in
  that order. They stay in the row longest after Select, even when greyed.
  Measure stays longest in Inspect. The constraints of a sketch leave early,
  as the suggestion bar offers those that fit the selection, and Dimension
  stays longest after Select.
- The menu lists the tools in toolbar order, those of a Part's Create group
  under the headings of the gallery (below), each with its icon and key, a
  greyed one with its reason below its name. In every menu such a reason
  shows whole, on as many lines as it takes, and a press on the entry leaves
  the menu open. A tool with other kinds opens them in a submenu. A
  long menu scrolls and stays below its group's frame. A resize to another width
  closes the menu.
- A tool picked in the menu, by its key, the gallery or the suggestion bar
  stays in the menu. While it runs, the `more` button of its group draws
  armed with the tool's icon, and a press there ends the tool like a press
  on its own button. Right after the pick a press there locks the tool,
  like a double press on its button.
- Under touch density the toolbar has no `▾`, which is too narrow for a
  finger. The other kinds of a tool in the row are in the group's menu
  (`Kinds of Rect`, greyed with the reason of a greyed tool), whose button
  reads `More` where no tool left the row.
- `All tools` in the toolbar and the suggestion bar's `More` open the
  tool gallery: a search field (5.3.1), then every toolbar group with every tool in toolbar order, starting with the Document group
  (Undo, Redo, Export, 3D print), so a desktop user finds Export where the toolbar
  has it. `History` (`history.md`) and `App settings` (`settings.md`) end that group,
  in the gallery and the search only. Every tile has one size. The many tools of a Part's Create group
  stand under headings instead, which keep alike tools side by side: Shapes,
  Holes and edges, Faces, Bodies, Sheet metal and Helpers (`CREATE_SECTIONS`),
  after Select under Create itself. A test fails for a Create tool under no heading. The row of the toolbar keeps its own order.
  `Invalid` tools are greyed with their reason under them, on up to two
  lines, and the whole reason on a press, the armed tool's tile draws armed
  and a pressed one pressed (Select while no tool is armed), a tap on the
  armed one disarms the tool like its toolbar button, and
  `Complete` ones are marked with a dot. An Assembly's `Delete`, the last
  tool of its Assemble group, is in the gallery and the search only
  (`Tool::gallery_only`): it deletes what the Delete key would, like the
  row menu, asking first when joints go with a part, and is greyed with
  "Select a part or a joint to delete it" while neither is selected. On Compact and Phone the gallery
  is a bottom sheet of one height, also while its field lists tools, on
  Wide and Medium a panel under `All tools` or above the suggestion bar.
- Sketch mode follows the same rule with the sketch tools and the
  constraint tools greyed by `constrain::evaluate` as today.

### 5.3.1 Finding a tool by name

- Space on a document tab opens a search field over the view, at the
  top in the middle of the window under the header, with the focus in
  the field. A plain S opens it too (like Fusion's S) while no dialog has a
  number with the blue outline, which takes the S as the start of a name
  (2.4.1). Tips and hints name only Space. No workspace binds Space or a plain S, Cmd+S
  still saves, and a space or an S typed into a text or number field
  types into it. Space or S typed right after a digit that starts typing
  a number (2.4.1) opens no search, also before that number's field has
  the focus. Keys typed right after them go into the search field, also
  before it has the focus. The Projects page keeps both keys for its own
  search fields. While the keyboard's ring shows in a dialog, Space presses
  its control instead (`steps.md`, Keyboard). While the Export dialog lets only Undo, Redo and the
  view's F through (export.md), neither opens a search, so no tool starts
  beside it.
- A Search button with a magnifier opens it too: on Medium and Compact
  right before `All tools`, on Wide at the right end of the toolbar,
  where `All tools` would be. Its tip says `Find a tool or a how-to (Space)`. Phone
  has no header, so its search is the gallery's field.
- The tool gallery (5.3) has a search field at its top on every size,
  `Find a tool or guide`, which stays under the title while the tools scroll, so
  touch reaches the search through `All tools` and `More`, also on
  Phone. The field takes the focus only on a press or a
  typed key, so the system keyboard stays down while the gallery opens.
  While the gallery is open every key goes to its field as to the search
  over the view, so no key acts on the document behind it, and Space or
  a press on Search moves into the field. Typing there
  shows the search's list in place of the tiles, with the same rows,
  highlight, keys and presses as the search over the view, and an empty
  field shows the tiles again. The `Guides` button beside the empty field
  opens the list of goals over the view (`goals.md`). Esc and a left press or a touch outside
  close the gallery with its field, a right or middle press leaves it
  open.
- It searches what the tool gallery lists, in the same order: the
  history group (Undo, Redo and, outside a sketch, Export and 3D print) and every
  toolbar group of the workspace on screen, so the Part's tools in a
  Part, the sketch tools in a sketch and the Assembly's tools in an
  Assembly. A tool with variants
  is found by each variant's name, as the gallery shows a tile per
  variant. A tool added to the toolbar is found without more work.
- It matches the name the gallery shows and the tool's search names
  (`Tool::search_names`), the words a Fusion, Onshape or SolidWorks user
  types, ignoring case. A name that starts with the text comes first, then
  one with a later word starting with it, then a search name doing the
  same, then a name and last a search name holding it inside a word, each
  in gallery order. A text names a tool when the tool's name has a word
  starting with it, or a search name starts with it and holds no further
  whole word, so "rou" and "round" name Fillet and "text" doesn't name App
  settings by its "text size". Of two tools found alike, one the text names
  comes first. Guides called like the text come right after the tools it
  names (`goals.md` 2). The search names are:
  - Part: Extrude by extrusion, pad, boss. Revolve by lathe, revolution.
    Sweep by swept. Hole by drill, counterbore, countersink, clearance,
    tap, screw, thread, nut, insert, heat-set insert, hexagon, D shaft,
    shaft, wood screw, potentiometer. Thread by screw, bolt, nut, tap,
    helix, modeled thread, jar, lid, bottle. Fillet by round. Chamfer by bevel.
    Shell by hollow, faces to remove. Draft by taper, tilt, slope. Lid by cover, cap, box, enclosure,
    snap fit. Coil by spring, helix, spiral. Gear by cog, spur, pinion,
    involute, cogwheel, rack, ring gear, planetary. Rib by web, gusset,
    stiffener. Combine by boolean, union, subtract, intersect,
    join, cut, target body, tool body. Split by split body,
    divide, slice, cut in two. Pattern by array, linear pattern, rectangular
    pattern, feature pattern. Move by transform, translate, rotate, and Align opens it as an
    Align (`align.md`). Scale by resize,
    enlarge, shrink. Datum by plane, work plane, construction plane,
    reference plane, and by axis and point with the same three words. Image by canvas, picture, photo, reference
    image. Import by step file, stp, stl, insert file. Delete face by remove face, heal, defeature, fill hole.
    Offset face by press pull, push pull, resize hole. Move face by move
    hole, rotate face, tilt face, draft angle.
    Thicken by thick, offset surface, cover, liner, grip. Flange by sheet
    metal, edge flange, bend, tab, hem. Convert to sheet by sheet metal,
    unfold, rip, bend, box. Contour flange by sheet metal, bent sheet, bend,
    bracket. Flat pattern by sheet metal, unfold, unbend, k factor,
    development.
  - Sketch: Rect by square. Polygon by hexagon. Slot by obround, oblong.
    Spline by curve, bezier, fit point. Text by label, letters, engrave,
    font. Move by transform, translate, rotate, scale, resize, copy,
    duplicate. Import DXF by insert DXF, drawing, AutoCAD.
    Offset by inset. Construction by centerline. Project by include,
    convert entities, use. Fillet by round. Chamfer by bevel. Mirror by
    pattern. Linear by linear pattern, rectangular pattern, array.
    Circular by circular pattern, polar pattern, array. Dimension by
    distance, length, radius, diameter, angle. Midpoint by middle.
    Symmetric by symmetry. Collinear by align, in line. Fix by unfix, lock,
    anchor, ground.
  - Assembly: New part by new component, create part. Insert by insert
    component, place, add part, instance. Joint by mate, constraint,
    connect. Motion link by gear, rack and pinion, belt, screw, relation,
    couple. Move by transform, translate, rotate. Ground by fix, anchor,
    lock. Pattern by replicate, array, duplicate, copies, fasteners. Explode
    by exploded view, take apart. Delete by remove.
  - Part and Assembly: Section by cross section, clipping. Measure by
    distance, ruler. Interference by collision, clash, overlap, gap,
    clearance, fit. Comment by note, annotation, remark, review. Export by
    step, stl, 3mf, obj, save as, download. 3D print by printer, slicer, 3mf,
    plate. History by timeline, version, branch, earlier, changes.
  - App settings by settings, preferences, options, default units, inches,
    mouse, touchpad, scroll, slicer, display name.
- Rows only the search lists (`Tool::search_entries`) open a tool another
  way, found by their own names and search names, here those of the tool,
  each right after the tool: `Offset datum` (offset plane, parallel plane),
  `Angle datum` (plane at angle, angle plane), `Midway datum` (midplane,
  mid plane), `Three point datum` (plane through three points, 3 point
  plane), `Edge and point datum` (plane through an edge and a point, line
  and point plane), `Tangent datum` (tangent plane), `Datum axis` (axis
  through edge, axis through cylinder, axis of a cylinder, center line),
  `Two point axis` (axis through two points, 2 point axis), `Two plane axis`
  (axis through two planes, plane intersection), `Datum point` (point at
  vertex, point at center of circle), `Two edge point` (point through two
  edges, line intersection) and `Axis and plane point` (point at edge and
  plane, line and plane intersection) open Datum with that Method, which the
  selection doesn't change (`steps.md`, Datum planes, axes and points),
  `Import DXF` right after Sketch starts a drawing import (`dxf-import.md`),
  `Circular pattern` opens Pattern as a circular one, and `Pipe or tube`
  opens Sweep with a round profile (`sweep-loft.md`). Such a row is greyed
  with the tool's reason while the tool can't run. `Material and
  color`, after Measure in a Part, opens the Material dialog (`materials.md`), which no toolbar
  button does. It has search names of its own, color, appearance, density,
  mass and weight, and is greyed while the part has no body.
- Field and list are one panel. Over the view the empty field lists all
  guides, except in History. Typing lists at most eight matches, tools
  before the goals of `goals.md`. A tool is a row with the tool's glyph,
  its name and its group, or, for a tool that can't run, greyed with its
  reason in place of the group. A tool that can run and has a key shows it
  at the right edge of its row (`FoundTool::key`), of a tool with variants
  the variant the key runs.
  Nothing found says `No tool or goal like this`.
- The first tool that can run is highlighted, so Space, a few letters
  and Enter run it. Up and Down move the highlight over every row, greyed ones
  included.
- Enter or a click on a row runs that tool exactly like a press on its
  button, so the selection made before seeds it, and closes the search
  and the gallery holding it. A
  highlighted greyed tool does nothing on Enter, a click on a greyed row
  does nothing, and the search stays open with the focus in its field.
- Esc closes the search as the first rung of the Esc ladder, and only the
  search. A press outside it closes it too, and still does what it does
  there.
- The search is view state, never saved, and belongs to its tab: it
  closes when another tab or the Projects page comes on screen or its tab
  closes.
- While it is open every key goes to it, so a letter never arms a tool
  behind it. Cmd and Ctrl shortcuts don't act on the document: the
  field's own editing keys (select all, copy, cut, paste, moving by word)
  work in the field, and the rest (Undo, Redo, Cmd+S, closing and
  switching tabs) do nothing. Quitting the app still works.
- Left out: recent tools on an empty field.

### 5.3.2 Keys that open a step

- Outside a sketch E opens Extrude, R Revolve, M Move, Shift+F Fillet and
  Shift+S Sketch (`toolbar::step_key`), also while a part is edited in place
  in its Assembly. A key does what a press on the button does, so the
  selection made before fills `Profiles`, `Edges` or the sketch's plane.
- F alone stays Fit (section 4) and S alone the tool search (5.3.1), so
  Fillet and Sketch take Shift. Hole has no key, since H hides the selected
  step (`design-panel.md`).
- In a sketch E is the Extend and R the Rectangle tool (`sketch.md`, section
  2), and the other three do nothing.
- The button's tip names the key (`Fillet (Shift+F)`), and so does its row in
  the tool search (5.3.1).
- While the document lacks what the step needs, the key says so in the
  notice above the suggestion bar (`Draw a sketch first`), the reason the
  greyed button gives.
- The key does nothing while a dialog, a confirm question, a menu or the
  pick list is open. In History it says that the tab only shows an earlier
  state (`history.md`). In a text or number field it types.

### 5.4 Document menu and switcher

- The title box keeps its document menu on every size (Rename, the
  workspace's entries, Show in project, App settings) and gets Export, 3D print and History
  (`history.md`). In History the timeline takes the suggestion bar's place,
  which hides, floating at the bottom on Wide and Medium and as a bottom
  sheet carrying the floating buttons on Compact and Phone, collapsed to
  its top row above a dialog's bottom sheet and, on a Phone held sideways,
  beside its side sheet. On Phone `Tools` floats in the place of Undo and
  Redo and opens the gallery with only the tools History allows. On small screens
  the title box sits at the top of the drawer, so the menu is where a
  desktop user finds it, above Design.
- On Compact and Phone the tab strip gives way to one button with the
  current document's name and kind glyph (`P Bracket ▾`), floating next to
  the panel button, while a part is edited in place that part's
  (`edit-in-place.md` section 6). It opens a list of open
  documents (with the draft pencil mark), each with a close button, plus
  Projects at the top and `Reopen closed document` at the end
  (`projects.md`, Document tabs). The list opens right above the floating
  buttons wherever they ride (5.5), on the edge of a dialog's sheet of any
  height too, or below them where the window has more room there. A press
  beside it only closes it.
- A swipe sideways on the switcher switches to the neighbour document.

### 5.5 Floating buttons

- Compact and Phone have no tab strip. The panel button and the document switcher float
  at the bottom left of the view, each a separate button with a shadow.
  The switcher's list names a document that shares its name with another
  open tab with its project and folder below in grey, the collection
  first where two projects share the name too, cut in the middle where it
  doesn't fit.
  Compact keeps its toolbar header.
- Phone has no bar at all, held upright or sideways. Undo and Redo float at
  the bottom right, the view cube stays at the top right.
- Share is where people and AI assistants get into a project
  (`crates/cadara/src/share.rs`). It is at the right end of the tabs, on
  Compact and Phone a round button at the bottom right, on every page.
  - Its menu names the project and says that it is shared with all its
    documents, not only the one on screen. It has `Invite people`, which is `Live session` while the project is
    in one and greyed on a page without a project, and `Connect an AI
    assistant` (`mcp.md`). Esc, Tab, a press beside it or another page closes
    the menu. `Invite…` stays in the menus of a project (`sessions.md`).
  - While an assistant asks, the button is blue and says so. After `Decline` a
    press on it opens the request instead of the menu. While one works
    it carries its name and a dot, with several their number, and the menu has
    a line for each with `Stop`. Once one is done it is blue again
    (`mcp.md`). The round button shows this by its icon, its color and a dot,
    and keeps its size.
  - In a browser no assistant connects, so Share opens the Invite box right
    away and shows only where a project is on screen (`web.md`).
  - A phone has no room for it beside `Finish`, `‹ Table` and in History,
    where it is left out.
- In sketch mode a tool strip sits above the suggestion bar: one row that
  stands still, with Select, Line, Rect, Circle, Dimension and `More`
  (`Panels::strip`, `icara::tool_strip`). `More` opens the tool gallery with
  every other tool and the other kinds of a shape. The strip has no `▾`.
  Select draws pressed while no tool is armed, the armed tool draws armed,
  and a press on it or on Select disarms it. While a tool from the gallery
  runs, `More` draws armed with its icon, and a press there ends it. Each
  tool locks by a double tap like its toolbar button, and framing counts the
  strip with the bar (`Layout::with_strip`). The suggestion bar has no `More`
  beside the strip, which leaves room for a fourth action.
- Controls of what the view shows, like the slider of an exploded view, sit
  above the suggestion bar at every screen size (`Panels::controls`), and
  framing counts them with the bar (`Layout::with_controls`).
- In sketch mode the bottom row holds `Finish` between the document
  switcher and Undo (`History::finish`, filled in ink), the switcher's name
  cut short with an ellipsis to make room. A page narrower than 360 px, like
  a phone at a larger size of the interface, leaves the switcher out there.
  Outside a sketch the name gives way too, and Undo and Redo stay round.
- While a part is edited in place, `‹ Table` sits right of the switcher, which
  then shows no name, since both would name the assembly. A phone held upright
  leaves the switcher out while `Finish` shows. Undo and Redo keep their size
  and place, and a long name in `‹ Table` ends in an ellipsis.
- Phone has no `All tools` button. `More` in the suggestion bar, in a sketch in the tool strip, opens the
  tool gallery, whose field finds a tool by name (5.3.1).
- The suggestion bar sits between the floating buttons when it fits there
  (sideways), else right above them across the width.
- While a bottom sheet is open the floating buttons ride on its top edge,
  while a side sheet or the drawer is open they move to its right edge,
  and with the drawer open over a sheet they show once, beside the drawer.

### 5.6 Projects page

- Cards: three columns on Wide, two on Medium and Compact, one on Phone.
  Card text wraps and ends with an ellipsis after three lines, titles after
  two.
- The left panel (Collection or Project, Filter) becomes a drawer on
  Compact and Phone, opened by the floating panel button as in a document.
- On Compact and Phone the document switcher floats at the bottom left as
  in a document. Phone has no top bar: the wordmark
  heads the home page, the breadcrumb, collapsed to the
  parent (`‹ Personal`), heads the content, `Join with a code`, `Import` and `Settings`
  sit under Recent projects, and Search is a round button at the bottom right, beside Share, that opens its
  field above the keyboard.
- Document rows in the explorer get 44 px height on touch, drag to move
  starts after a long press (a plain drag scrolls).

### 5.7 Relayout on resize

- Every class decision reads the window size from the latest `Resized`
  event. The web build listens to the browser's resize (and
  `visualViewport` resize, for the on-screen keyboard) and resizes the
  canvas and the iced window, fixing the stale layout on phones.
- A class change keeps state: an open dialog becomes a sheet with the same
  draft, an open drawer stays open if the new class allows it. Turning a
  phone moves an open sheet between the bottom and the side with the same
  draft.

## 6. Touch in custom widgets and the keyboard

### 6.1 Pointer events in `icara`

- `icara` gets `pointer.rs`: one `Pointer` event (Press, Move, Release,
  Cancel, with position, pointer kind and finger id) made from
  `mouse::Event` and `touch::Event`. Every custom widget matches on it in
  place of mouse events.
- A tap is a press and release within 10 px and 500 ms. Rows act on tap,
  never on press, so a finger that starts a scroll on a row doesn't select
  it.
- Every scrolled list, panel, drawer and sheet is an `icara::scrollable`,
  which a finger scrolls from anywhere on it: a row, a button, a row of
  buttons, a checkbox or the document title. Once the finger moves past 10 px the list scrolls
  and what it pressed lets go, so only a tap presses. Until then the list
  holds still. A control that takes the finger's moves itself, like a value
  being dragged or a row picked up by a long press, keeps the finger. A row
  of buttons that scrolls sideways (`icara::side_scroll`) does the same, also
  at its end.
- A submenu opens when the mouse moves over its entry, and with a tap on it. A
  pointer that leaves it is on none of its entries, so letting go of a held
  press there runs nothing. A finger that scrolls the menu opens none.
- A list with nothing more to show the way the finger moves leaves it to the
  list around it, so a short list in a sheet scrolls the sheet.
- A tap on the error or warning badge of a row (Design, Parts of an Assembly,
  Joints) shows its text below the row for 3 seconds or until the next press,
  and does not select the row.
- Long press on a row opens its menu (today a right click). Reordering the
  timeline marker and moving explorer rows starts with a long press, then
  a drag. A mouse drag of a row or the marker held near the top or bottom
  of the visible rows scrolls them (`Timeline::on_edge_scroll`). The mouse
  keeps acting on press.
- Once every finger lifts the widgets show no hover (`icara::touch_hover`).
- Document tabs and value pills act on a tap too, and a finger drag past
  the slop moves them until it lifts.
- A long press on a toolbar button with a tip shows the tip, grown if it
  grows (section 3.3), until the finger lifts, without running the tool.
- Every text says click after a mouse and tap after a finger, by the last
  pointer event, and changes word as soon as the other device moves. Before
  the first event a window at touch density speaks to a finger, such as a
  phone that just opened the app. A text is written for the mouse and goes
  through `icara::pointer::tap_word`, or says pick, place or select, which
  fits both. Only where a finger does something else, such as two taps in a
  list, a text has words of its own for it.
- After a finger no text names a key. "Press Enter" reads "tap Done on the
  keyboard", as the key of a keyboard on screen is labeled, and tips and menu
  rows leave out their shortcuts. `crates/cadara/tests/words_on_a_phone.rs`
  runs every tool on a phone and looks for a mouse word or a key.
- Hover-only parts (the eye on a Design row appears on hover today, tips)
  are always shown on touch density.

### 6.2 Touch density

- Touch density (`icara::density`) turns on once the first finger of the
  session lifts, so that tap lands where it pressed, and stays on. It also
  turns on for Compact and Phone windows, and the `Touch-sized controls`
  setting of the app (`settings.md`), saved in the library state, forces it.
- It raises rows, buttons, menu rows and pick chips to 44 px both ways, the
  edge pick radius to 20 px and the handle grab radius to 22 px. Eye toggles,
  tabs, value boxes and the open size field of a shape being drawn take
  fingers within 44 px (`icara::hit_area`) while they draw smaller, so a tap
  right beside a value box opens it and never changes what is picked. Where the
  reaches of two boxes, or of a box and a handle, overlap, the nearer one gets
  the finger, and a panel keeps every press on it. The `View` menu then opens
  below its taller button and scrolls when the window is short.
- A small control right beside others, like the `▾` of a tool, a checkbox, the
  ✕ of a pick chip or a tab, or a value in the Parameters panel, takes its
  44 px in the layout (`icara::touch_target`, `density::padding`), so a near
  miss never reaches its neighbor. A checkbox takes only the height there and
  reaches its 44 px over the label beside it, so the label stays in place when
  a limit is checked. The Extent choices of an Extrude take a second line
  where the dialog is too narrow for them.
- Toolbar buttons draw at 48 x 52 px with 11 px labels, and the tool
  strip's 54 px high and at least 44 px wide, 41 px on a phone 320 px wide,
  so that six fit.

### 6.3 Keyboard on the web

- While an iced text field has focus, the web build focuses a hidden HTML
  `<input>` placed over the field (transparent, font size 16 px so iOS
  doesn't zoom), so the browser opens its keyboard.
- Scrolling from the field or beside it keeps the focus, selection and
  draft. A tap beside it leaves the field on lift. When two fingers
  overlap, lifting either one cannot finish the edit. A second finger
  stops a list from scrolling so it cannot jump between fingers, even
  when the first finger has already moved the list. The next tap can
  start once all fingers have lifted. A mouse press still leaves the
  field at once.
- Each `input` event replaces the iced field's text and caret with the
  hidden input's value and selection. That carries autocorrect, IME
  composition and backspace without translating key events. Enter and Esc
  arrive as key events and work as today, and Up and Down too while the
  tool search (5.3.1) is open. When the iced field loses focus
  the hidden input blurs, and a blur from the browser (the keyboard's
  dismiss key) unfocuses the iced field.
- Number fields use the system keyboard with `inputmode="text"`, since
  they take expressions and parameter names. An own keypad with digits,
  operators and units may come after 0.1. `enterkeyhint="done"` labels the
  return key.
- A field of several lines (`icara::text_area`) uses a hidden `<textarea>`
  in the same way. Its return key starts a new line.
- When the keyboard opens, `visualViewport` shrinks, and the shell moves an
  open sheet above the keyboard. The window behind the keyboard still
  determines the size class and orientation. A bottom sheet keeps its
  focused field even if the remaining space is wider than it is tall.
  A dialog, side panel or drawer that gets shorter scrolls the field with
  the caret into view. If space is tight, the list reduces the margin
  around the field so the text stays visible.
  Opening Connection settings with the keyboard up
  shows the first field even if the previous dialog was scrolled down.
  On the Projects page this leaves room for the floating buttons
  at the bottom, so they don't cover the caret.
- The bridge works around the framework (iced has no on-screen keyboard
  support on the web), which is fine inside the app. It lives in the
  `cadara` wasm entry, behind one function the text fields call through
  `icara`.

### 6.4 Text on one line

Every text field holds one line. The characters that end a paragraph (line
breaks, U+001C to U+001E, U+0085 and U+2029) are spaces in the text a field
shows, in what an input method commits and in what the on-screen keyboard
of a browser sends. A paste takes U+2029 as a space and drops control
characters, so the line break after a copied number goes. `icara::one_line`
does it for every field, since the text layout panics on such a character
between a left to right and a right to left text.

### 6.5 The page with the keyboard

What Tab does in a dialog and what the ring looks like is in `steps.md`,
Keyboard.

- Without a dialog Tab enters the page. Each part of it is one stop, in this
  order: the toolbar, the title box, the side panels from the top (their rows
  are in `design-panel.md`, Keyboard), the controls of an exploded view, the
  suggestion bar, the card of a lesson, the buttons over the view with the
  notices, the document tabs, and Share beside them (`icara::focus::Part`). A part without a button is
  passed over. After the last comes the first, and Shift+Tab goes back.
- F6 and Shift+F6 go from part to part at any time, also out of an open step
  dialog and back into it. Without a ring F6 goes to the part used last, like
  the tool that opened the dialog. A dialog that covers the page and an open
  menu keep the ring.
- In a part Left and Right move the ring from button to button, Up and Down to
  the row above or below, Home and End to the first and last. The ends don't go
  around. The tabs scroll along.
- Every part remembers its place. The toolbar starts on the armed tool, on
  `Select` when none is, and the tabs always on the one on screen.
- Space and Enter press the button. Down on a tool with variants opens its `▾`.
  A `more` button (5.3) is a stop of its own, and each of the three keys opens
  its menu with the ring in it. While a tool of the menu runs, Space and Enter
  end that tool like a press does.
- A greyed tool gets the ring too, so its tip can say why. The tip of a button
  shows under it while it has the ring, above it at the bottom of the window.
  The one of a tool shows grown.
- In the title box Space opens the document menu and F2 renames. On a document
  tab Space and Enter show the document, Delete and Backspace close the tab.
- In the tool gallery Down or Tab goes from the empty field into the tiles,
  where all four arrows move. A letter typed there goes on into the field.
- A step dialog that opens or closes takes the ring from the page, so letters,
  digits, Space and Enter work as without it, and Enter after Accept starts
  nothing again. Another tab or the Projects page takes it too. Esc takes it
  away and does nothing else.
- Letters start their tool and S opens the search also with a ring in the page.
  In a dialog they type into its number (2.4.1).
- On Compact and Phone the floating buttons and the document switcher belong to
  the buttons over the view, and the tool strip to the toolbar. While the drawer
  is open (5.1), Tab and F6 stay in it and the buttons beside it. The header, an
  open dialog and the buttons under the dimmed view are out of reach, and Esc
  closes the drawer.

### 6.6 Screen readers

On Linux a screen reader like Orca reads the page and presses its controls. On
macOS, on Windows and in the browser it finds nothing yet.

- It is told the areas on screen in the order they are drawn (toolbar, title
  box, panels, suggestions, the buttons over the view, tabs, dialog, menu), and
  in each its controls and texts. A dialog or a menu that covers the page is
  all it is told.
- The button Share is told with its news, like "Share, Studio works". The card
  of an assistant that asks for access or is done is said by itself, like a
  notice.
- A control has the name the keyboard's ring goes by, its kind and its state:
  greyed, checked, chosen, selected or in use. A field adds what it holds with
  its unit, like Depth, 10 mm, and a row or a button the texts beside its name,
  like the volume of an overlap. A greyed control adds the tip that says why it
  is greyed, and a folded panel says so.
- A row says in words what only its look shows: failed, warning, suppressed,
  hidden, rolled back, and in an Assembly grounded, open draft and not placed.
  Its tip, like why a step failed, follows. While a row is renamed it is the
  field Name with the typed text.
- What only the mouse reaches is told where the keyboard has no other way to
  show it is there, like the cross of a tab, Close Part 1. The arrow and the
  eye in a row are left out, since keys on the row do the same.
- The control with the ring or the caret has the focus. Without either it is
  the dialog or the menu on top, else the window.
- Pressing a control from the screen reader does what its press does and gives
  it the ring. A number opens with its text selected. The key and typing habits
  of the page stay as they are.
- A notice at the edge of the page, like "Press Cancel to discard the changes",
  and an error in the status block of a dialog are said by themselves, politely
  and once while they stay. One that comes during a drag or while text is typed
  into a field is said after the drag, or once a key such as Tab, Enter or Esc
  ends the typing, if it still stands. The notice of a long build counts its
  seconds, so it is only there to be read.
- What is scrolled out of its list is told without a place on screen.
- What the 3D view shows is not told, nor where in the text of a field the caret
  is, nor that a submenu is open. On X11 the places on screen are those in the
  window, without the position of the window.
- The app looks at the page for this only while an assistive tool like a screen
  reader asks for it.

### 6.7 Contrast

- Text on a panel, a row or a button has a contrast of at least 4.5:1 with
  what it lies on, in every state of the row or button, and an icon, the
  outline of a field and the ring of the keyboard at least 3:1 (WCAG 2.2 AA).
- Secondary text (hints, units, shortcuts, placeholders, rows set back like
  rolled back ones) is `DIMMED_INK`. The lighter `DISABLED_INK` is only for a
  control that takes no press, never for something to read, like why it takes
  none.
- White text lies on `ACCENT_FILL`, blue text is `ACCENT_INK`. `ACCENT` itself
  is for outlines and marks. A button without an outline that stands among
  text (`icara::link_button`) is lettered in `ACCENT_INK`, so it reads as one.
- The glyph of an automatic constraint is paler, `AUTOMATIC_INK` at 1.9:1 on the
  canvas and 2.6:1 on a panel. No grey has 3:1 there and stands apart from the
  ink of a kept one as well as it does, and the tip of the glyph says the same.
- The frame of a drawing's view is `WARNING_FRAME` or `FAILED_FRAME`, both at
  least 3:1 on the paper and 2:1 from each other, also to somebody who sees no
  red or no green.
- `crates/icara/tests/contrast.rs` measures the pairs of the palette. It fails on
  a new color of the palette it does not know, and on a color made anywhere else
  in the code of the interface that is not in its list with a reason.
- `crates/cadara/tests/drawn_contrast.rs` measures what the main pages draw at a
  desktop and at a phone size, each text and icon against the panels and buttons
  under it, at rest and with the mouse on it: the Projects page, a project, the
  settings, a Part with a step dialog, a sketch, the tool search and History, an
  Assembly with a joint and a Drawing.
- Not measured: outlines, like the one of a tab that takes a drop, what a canvas
  draws, like the marks of the timeline beyond their color, and a panel over a
  dark model it lets shine through.
- Curves and marks in the 3D view lie on a model of any color and are not
  measured.

### 6.8 Time and motion

- A notice that goes by itself (Undo, a deleted document, a finished export, a
  sketch's hint, a step that doesn't work yet) stays while the pointer, a finger
  held down or the ring is on it or on another notice beside it. After they
  leave it stays 1 s at least, and its own time counts too
  (`icara::rested_on`, `App::hold_notices`). It still goes at once when what it
  offers is no longer possible, and nothing keeps it once its tab or page is no
  longer on screen.
- A user who asked their system for less motion gets a camera that jumps where
  it would fly: views of the cube, Fit, a sketch opening, a dialog that frames
  the model, a recalled view. The app asks `prefers-reduced-motion` in a browser
  and Reduce motion on macOS, again every second at most, so a change counts
  without a restart (`crates/cadara/src/motion.rs`). There is no setting in the
  app, and on Linux and Windows nothing is asked.
- What the user starts to watch it move still moves: the play of a joint and of
  an exploded view.

## 7. Debug driver

- New commands listed in 1.6, plus a `layout` line in `dump`: the size class,
  the orientation, touch density, whether the drawer is open and whether
  the dialog shows as a dialog, a bottom sheet or a side sheet.
- `dump` lists the suggestions on screen and the handle on the selection
  (kind, anchor, value, step).
- `msg suggest:<n>` presses the n-th suggestion, `msg drawer` shows or
  hides the panels on every size, `msg sheet:full` and `msg sheet:short` set the height of a
  bottom sheet. `dump` also names the pivot of the last orbit and whether
  it lay on the model or in the air.
- The tool search (5.3.1): `msg toolsearch` opens it like Space,
  `msg toolsearch:type:TEXT` sets its text (`_` types a space), in the
  gallery's field while the gallery is open,
  `msg toolsearch:run` runs the highlighted tool like Enter and
  `msg toolsearch:close` closes it. `key Space` presses Space,
  `key ArrowUp` and `key ArrowDown` move the highlight. `dump` lists its text and rows with the
  highlighted one and the greyed ones marked.

## Acceptance criteria

Each step in its own command file with a short sleep, as the other specs.

1. Box from a 40 x 30 rectangle extruded 20 mm. Click the top face: `dump`
   shows an extrude arrow on it and the suggestions Sketch on face,
   Extrude, Hole. Drag the arrow 60 px up: an Extrude draft opens with a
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
5. Drag the arrow to about 7 mm: the depth is 7 mm and the step `dump`
   logs (`debug dump value handle: ... step=`) is 0.5 mm, or the zoom's
   floor when that is coarser. On to about 34 mm: the depth is 34 mm, the
   step 2 mm. Back to about 4 mm: the step is the zoom's floor. Zoom out until the box is 30 px wide and drag again: the step
   near 0 is coarser than 1 mm.
6. Click the value box during a draft, type `12.5`, Enter: the depth field
   shows 12.5 mm. Open Extrude on a region and type `12` without a click:
   the depth is 12 mm, Enter keeps it, Enter again finishes. With Hole or a
   linear Pattern, Tab moves the outline to the second number.
7. Select an edge: the Shell tip names the dropped edge, and Shell is not
   in the suggestions.
8. Empty part: the suggestion bar shows Sketch, and a click on an origin
   plane shows Sketch on it and Datum. Extrude is greyed with "Draw a
   sketch first".
9. `touch 1 down`, `touch 2 down`, both moved 80 px right: the camera
   orbits around the point under the midpoint, `shot` shows the pivot dot.
   Moving them apart zooms at the midpoint.
10. `touch 1 down` then up after 600 ms on a face: the pick list opens.
11. After `pixelscroll 4 2` (the touchpad signature Automatic waits for),
    `pixelscroll 0 40` pans, `pixelscroll 0 40 shift` orbits,
    `pixelscroll 0 40 ctrl` zooms.
12. `resize 1024 768`: the drawer is open over the viewport with the panel
    button in its title box, Invalid tools are greyed. `resize 768 1024`: the
    drawer is closed, no tab strip, the panel button and the switcher at the bottom
    left, Create ends in a `more` button, then `All tools`. A press on
    the `more` button opens a menu of the tools that left the row. Opening
    Extrude shows a bottom sheet with Operation in sight. Open Hole
    on a body. Dragging the grab bar up 100 px shows More options,
    down again the short height.
13. `resize 390 844`: no header, the panel button and the switcher at the bottom left,
    Undo and Redo at the bottom right, the suggestion bar above them. Tap the Design tree row of
    a step in the drawer (touch commands): it selects. Long press on it:
    its menu opens. A tap on the dimmed view closes the drawer and selects
    nothing.
14. Web build in a phone browser: tapping the depth field opens the
    keyboard, typing 15 changes the preview.
15. Web build: rotating the phone relayouts without a reload.
16. `resize 844 390`: no header, the panel button and the switcher at the bottom left,
    Undo and Redo at the bottom right. Opening Extrude shows a side sheet
    on the left with every input, and the view left of it is at least as
    wide as tall.
17. Right drag starting on empty space beside the box: `dump` names the
    box's center as the pivot, `shot` shows no mark. Starting on the top
    face: a pivot on the face and a filled dot.
18. Empty part on Wide: clicking the greyed Fillet shows "Make a body
    first" under the button.
19. On every size Export is in the title box menu, on Compact and Phone
    also in the tool gallery's Document group. No `⋯` button exists.
20. Wide, top face selected: the suggestions are tiles ending in `More`,
    which opens the tool gallery above them with dots on the tools the face
    fills.
21. `resize 390 844` on the Projects page: no top bar, the switcher at the
    bottom left and Search at the bottom right.
22. Wide: the panel button in the title box hides the panels and stays at
    the same spot, a second press shows them. With the panels hidden an
    Extrude dialog opens right of the button.
23. Box with an edge selected: `key Space`, then `key f`, `key i`, `key l`:
    the search lists Fillet highlighted. `key Enter` opens Fillet with
    the edge picked. In an empty part `fil` shows Fillet greyed with
    "Make a body first", and Enter or a click on it leaves the search
    open with the focus in its field. In a sketch `rec` lists 2-point
    rectangle first, Enter arms Rectangle. In an Assembly `ins` finds
    Insert. Esc closes only the search, an open dialog stays.
24. Typing `s` into a dimension field types an s and opens no search.
    With a Rectangle's first corner placed, `key 3` and `key s` in one
    command file leave 3 typed in its size and open no search. `key s`,
    `key l`, `key i` and `key n` in one command file in a sketch show
    `lin` in the search and leave Select armed.
25. With the search open, `key z cmd` undoes nothing, `key 1 cmd` and
    `key w cmd` leave the tab on screen, and `msg home` or closing its
    tab closes the search.
26. `key s` opens the search like Space. `key Space` in the title rename
    field types a space and opens no search. With Export open, `key Space`
    and `key s` open no search.
27. Medium and Compact: Search sits right before `All tools`, on Wide at
    the right end of the toolbar, and a press opens the search. Its tip
    says `Find a tool or a how-to (Space)`.
28. Phone, box with an edge selected: `More`, a press on the gallery's
    field and `fil` show Fillet highlighted in place of the tiles, a tap
    on it opens Fillet with the edge picked and closes the gallery. In an
    empty part Fillet shows greyed with "Make a body first" there too.
    Emptying the field shows the tiles again, Esc closes the gallery.
    Scrolling the tiles leaves the field under the title.
29. Compact, box, `All tools`: `key h` and `key o` show `ho` in the
    gallery's field and leave the projection as it was. `key Space` or a
    press on Search puts the focus in the field and keeps the gallery
    open, and the sheet's top stays where it was while the field lists
    tools. A press on the sheet below the rows keeps the focus in the
    field.

## Decisions from the review

The first round of questions was answered as follows. The
numbers stay so older notes still match.

1. A handle drag leaves the dialog open, Accept takes it.
2. Left drag on empty space pans. Box selection is in 1.7.
3. A touchpad two-finger swipe pans, Shift swipe orbits. No swap setting.
4. In a sketch on touch one finger draws, two fingers pan and pinch.
5. Pens are out of 0.1 (section 1.5).
6. A double click or double tap on a face opens the step that made it.
7. A two-finger tap undoes, with a notice naming what was undone.
8. At a concave edge the arrow points into the empty corner, along the
   arrow is a fillet everywhere.
9. Touch density turns on with the first touch, on Compact and Phone, and
   by a setting.
10. Suggestions come from static lists.
11. Phones use the system keyboard first.
12. Left to the spec: a window under 560 px tall counts one class smaller,
    and a phone held sideways gets its own layout (5.5).
13. No missing dimensions are added automatically. An under defined sketch
    shows its free count and highlights what is free.
14. Tablet landscape opens the drawer by default, the recommendation, read
    from the answer "I think I answered it".

The second round:

15. An orbit turns around the grabbed point when it is not deeper than the
    middle, else around the middle (1.1). Only a grabbed pivot shows its
    dot.
16. Export is in the title box menu on every size and in the tool
    gallery's Document group on Compact and Phone.
17. The bottom sheet keeps a grab bar that drags between its heights,
    beside the `All inputs` button.
18. The side sheet on a phone held sideways sits on the left.
19. `All tools` stays at the end of the toolbar on Medium and Compact, also
    when every tool fits.
20. Angle steps stay 15, 5 or 1 degree by the knob's size on screen.

The third round:

21. A number takes typing right after its tool opens (2.4.1): digits, `.`,
    `-`, letters, `(` and `=` start typing it, so `width-40` typed into a new
    Datum gives that formula. Tab moves on through the
    dialog and typing with it to the next number, Enter applies and Enter again finishes, Esc drops the typing.
22. The value box shows no snap step.

## Open questions

None. The answers to the second round are under Decisions.

## Changes to older specs

- `docs/debug-driver.md`: the new commands.
