# Drawings

Scope: Drawing documents, sheets of paper with views of the parts and
assemblies of a project (#224). Built are the data
(`crates/drawing-module`), a workspace that shows a sheet, lays out base
views, side views and sections, adds dimensions, notes and parts lists and fills in the title block
(`crates/drawing-workspace`), and PDF and DXF files of the sheet. "Not built
yet" lists the rest.

## Making a drawing

- `New drawing` in the title menu of a Part or an Assembly makes a Drawing
  named "Bracket drawing" beside its document, in the same folder, and opens
  it in a tab. A part modeled inside an assembly has the entry too, also while
  it is edited in place. Its drawing is named after the part and lies beside
  the assembly. A name that a document or folder beside it has gets the next
  number ("Bracket drawing 2"). One undo entry holds the sheet and its first view.
- The sheet is A4, landscape, in first angle, with one Front view in the
  middle of the room above the title block. Its scale is the largest of 10:1,
  5:1, 2:1, 1:1, 1:2, 1:5, 1:10, 1:20, 1:50 and 1:100 at which this view, with
  one beside it and one below it, fills at most 80 % of the width and height of
  that room.
- The entry is greyed with its reason while the model is being built, also
  again after a change, when it could not be built and when nothing is modeled
  yet. A failed step that leaves a shape doesn't grey
  it. A Drawing has no such entry.
- `Drawing` in the `+ New document` menu makes a drawing without a sheet. It
  says "Add a view of a part or an assembly." and offers `Base view`. The
  first view adds the sheet by the same rule, in the same undo entry.
  It is greyed while the project has no part and no assembly (`projects.md`).
- An Assembly doesn't offer drawings in its Insert picker.

## On the Projects page

- The thumbnail of a drawing is its first sheet: the paper with its border and
  title block, the lines of its views and those of its dimensions, drawn as in
  the tab without words and arrows and without what the tab adds to them, such
  as the frame of a selected view. No line is thinner than a pixel there.
- It is refreshed like the thumbnails of a Part or an Assembly
  (`projects.md`), also after a change to what a view shows, made in its own
  tab or in place, after a part modeled inside an assembly was deleted or came
  back with Undo, and after a change to a parameter of the assembly it reads.
- While a step of what it shows fails, or a model or its lines could not be
  worked out, it keeps its last thumbnail, as a Part does. A view of something
  deleted or not modeled yet is left out.
- A drawing without any lines to show has the icon of its kind. So does every
  drawing where the thumbnail is less than 48 px wide, as in a tab and in
  search results, since the lines of a sheet don't read there.

## The sheet on screen

- The sheet is white paper with the border of ISO 5457, 20 mm from the left
  edge and 10 mm from the others. Visible lines are 0.5 mm wide on A4 and
  A3 and 0.7 mm on larger paper, all others half of that, and none is thinner
  than a pixel on screen. Hidden lines are gray, 3 mm drawn and 1 mm left out.
  ANSI B (431.8 mm wide) counts as A3. On paper less than four times as wide as
  a margin the margin is a quarter of it.
- The title block lies in the lower right corner of the border, 180 mm wide as
  in ISO 7200 and 22 mm high. Where the border is narrower, or less than twice
  as high, the block is smaller as a whole. It holds the title, author, date,
  material and number, the scale of the sheet, which sheet it is of how many
  ("1/1"), the unit of lengths and the sign of ISO 5456-2 for the projection
  angle. The name of a standard paper stands below the border.
- A view with another scale than the title block names has its own written below
  it ("1:2"), 2.5 mm high as ISO 5455 asks, and so do its side views that take
  that scale. The label moves with the view and stands in the PDF and the DXF of
  the sheet too.
- Dimensions and notes are 3.5 mm high, after ISO 3098, with thin lines and
  filled arrows of 3 mm. A center mark is a thin cross in the middle of a circle
  with a line past the circle by 2 mm on each side.
- The line a section is cut along is a thin chain line that ends 8 mm past the view in two
  thick strokes, with an arrow and the letter of the section at each, 5 mm high
  ("Sections"). Cut faces are hatched with thin lines 2.5 mm apart.
- A parts list is as wide as the title block, in rows of 7 mm with texts 3.5 mm high. Its
  numbers on the view stand in circles of 9 mm, each with a thin line and an arrow to its part
  ("Parts list").
- A center line is a thin chain line along the axis of a hole or a round part seen from
  the side, drawn like a trail and 2 mm past it at both ends. It runs over what lies
  before it, so a hole shows its middle also without hidden lines. All round faces of one
  body on one axis share one line, also across a gap between them, and so do those of
  parts in line that reach each other. A shaft with a large flat along it can lose its
  line, since too little of it is round.
- A long title takes smaller letters, then two lines. Any other text that is too
  long gets smaller down to 1.8 mm and is then cut off with "…".
- Text is in Fira Sans, 1.8 mm high for the names of the fields, 2.5 mm for their
  texts and 5 mm for the title. A letter the font lacks shows as an empty box.
- It opens fitted into the free part of the window, beside the panels and
  above the suggestion bar, at every window size. A dialog that takes an edge
  of the window (a phone) moves it. A floating one leaves it where it is, but
  for a view it covers:
- When the View dialog covers its view where the app just placed it, a new
  view or one sent to another side, the sheet moves by as little as brings the
  view beside the dialog, at the zoom it has, like a covered step does
  (`framing.md`). It never does so for a place the user dragged the view to,
  during a drag, or once they moved or zoomed the sheet while the dialog is
  open. When the dialog closes the sheet goes back to where it was, unless the
  user moved or zoomed it.
- Views show the visible lines of what is saved, all bodies of a Part and all
  parts of an Assembly, also those someone hid on screen. A sketch being drawn
  or a part being dragged elsewhere shows once it is accepted.
- The lines are worked out away from the drawing thread (`pending-nodes.md`),
  kept by what is shown and the direction, and asked for again only when the
  model changed. Until new lines land the view keeps the last ones, and a view
  without any says "Working out the lines".
- A view without lines says why on the sheet, and its row in the Sheets panel
  turns red with the full sentence as its tip: what it showed was deleted, has
  no shape yet, could not be built, or its lines could not be worked out.
  The words stay inside the frame of the view, in smaller letters where it is
  small on screen, and are left out where they would be too small to read.
- A view showing an exploded view draws every part where all of its steps leave
  it, whatever the Assembly shows on screen, and follows when its steps change.
  Each part that moves has its trail, from the middle of the part where it stands
  to its middle where it is shown: a thin chain line, 6 mm drawn, 1 mm left out,
  1 mm drawn and 1 mm left out. Trails are never drawn behind or inside a part,
  also with hidden lines on. One in front of a hidden edge leaves the edge in
  place, so both are drawn and both are in the DXF, each on its own layer. A trail
  straight toward the viewer is none, and an exploded view whose trails are off has
  none here either. The row in the Sheets panel names it after the Assembly
  ("Lamp, Exploded 1").
- A part a view leaves out is not drawn, hides nothing and has no trail. The view
  and its side views lie around what is left. Once the Assembly has none of
  the other parts any more the view says "All parts left out", and its row "Every
  part of Lamp is left out of this view. Edit the view and show a part again."
- When the exploded view is gone, the view shows the parts together with an
  amber frame and "Front showed an exploded view that is gone, so its parts
  stand together. Edit it and choose another one or Assembled." on the sheet, as
  the tip of its row and in the Export dialog. Its side views leave that to it,
  and one written alone says "Edit Front and choose".
  The View dialog says so too, with `Gone` under `Exploded view`, until another
  one or `Assembled` is chosen, and an Undo in the Assembly brings it back. A
  deleted Part or Assembly leaves no lines, since there is nothing left to draw.
- When a step of what a view shows failed, the view keeps the lines of the
  rest in a red frame (`FAILED_FRAME`), and its row turns red with "Hole 1 of Bracket failed,
  so the view may miss something. Open Bracket to see why." as its tip. The
  View dialog says the same. In an Assembly that counts for every part in it,
  also in assemblies it places, and for a part that could not be placed. A
  part with nothing modeled yet has not failed.
- A joint, motion link, pattern or formula that fails in an Assembly a view
  shows, also in one it places, marks the view the same way: "Revolute 1 of
  Table failed, so parts may stand in the wrong place. Open Table to see why.",
  "Pattern 1 of Table places no copies, so parts are missing. ..." The view
  stays unmarked when it leaves out every part the failure is about.
- A warning of a step gives no red frame, as the lines are those of the shape
  the step made. The Export dialog names it.
- While a changed model is being built its old lines stay as they are, without
  a new mark.

| Gesture | Does |
|---|---|
| Click or tap a view | Selects it, on empty paper clears the selection |
| Drag a view | Moves it with its side views, a finger moves only the selected view |
| Drag a side view | Moves it toward the view it belongs to or away from it |
| Drag beside the views, or with the middle or right button | Pans |
| Drag with one finger on a view that isn't selected | Pans |
| Wheel, pinch | Zooms at the pointer |
| Swipe with two fingers on a touchpad | Pans |
| Double click a view, a number, a note or a parts list | Opens its dialog |
| Click a number or a note, or a line of a dimension | Selects it |
| Drag a number, a note, a parts list or one of its numbers | Moves it, a finger only the selected one |
| Double click the title block | Opens its dialog |
| Double click paper, F | Fits the sheet |
| B, D, N | Base view, Dimension, Note |
| S, Space | The tool search, as in every document |
| Delete, Backspace | Deletes the selected view, dimension, note or parts list |
| Esc | Drops a drag, closes the menu or the dialog, clears the selection |
| Tap with two fingers | Undo, with a notice naming what it undid or "Nothing to undo" |

- `Scroll input` in the settings of the app (`settings.md`) counts for drawings
  too, and so does a touchpad seen anywhere in the app (`ux-core.md`).
- Esc during the drag of a view puts it back, and the rest of the drag moves
  nothing. A pan stops when the middle of the window reaches the edge of the
  paper.
- The middle of a view stays on the sheet, also of one whose model grew or
  moved, and a drop is rounded to 0.01 mm. Moving a view asks for no lines and is
  one undo entry.
- A view the sheet has no room for has an amber frame (`WARNING_FRAME`) and a warning on its row in
  the Sheets panel, whose tip says why and what helps:
  - "Front is too large for the sheet. Choose a smaller scale or a larger sheet."
  - "Part of Front lies off the sheet. Move it, or choose a smaller scale." A
    side view names the base view to move.
  - "There is no room for Right next to Front. Choose a smaller scale or a larger
    sheet, or move Front." for a side view that lies over its view or off the
    sheet beside it.
    Moving is left out when the views in that row are larger than the sheet
    together.
- The sheet says the same below the selected view, or below the first one with a
  warning when that has none. On a phone and an upright tablet it says so above
  the suggestion bar, clear of the views. While a view is dragged and while a
  dialog is open, which says it itself, the sheet doesn't.
- The Sheets panel lists the sheets with paper and scale and under each its
  views with what they show, a side view or section under the one it belongs to. A click on
  a sheet or on something of it shows that sheet, which the panel then marks when
  there are several. A double click on a sheet opens its dialog. A right press on
  a view opens `Edit`, `Open what it shows` and `Delete`, one on a sheet `Edit`
  and `Delete` ("Several sheets"). The suggestion bar offers `Edit`,
  `Side view`, `Open` and `Delete` for the selected view, `Edit` and `Delete` for a
  dimension, a note or a parts list, and `Base view` and `Dimension` when nothing is selected.
- Deleting a Part or Assembly that a drawing shows, directly or in an
  assembly, asks first and names the drawing. The view stays and can show
  something else. So does deleting a part modeled inside an assembly that a
  drawing shows alone, or its assembly.
- A view of a part modeled inside an assembly shows it with its own values and
  those of the parameters it reads from the assembly, never with the overrides
  of one placement. `Move to own document` keeps its views.
- At an earlier point of History the sheet shows as it was, with the models of
  that point, and nothing on it moves (`history.md`).

### Several sheets

- `+ Sheet` below the list of the Sheets panel adds one once the drawing has a
  sheet. It opens the View dialog as `New sheet`, since a sheet comes with its
  first view, and the sheet shows with it as it will be.
- The new sheet lies last. It has the paper, its orientation and the texts of the
  title block of the one that was last, and its scale fits its view by the rule of
  the first sheet. `Scale` in the dialog says "Fits the sheet". It is called
  "Sheet" with the next free number. Accept shows it and writes one change, and
  `Cancel` goes back to the sheet that was on screen.
- With several sheets a right press on one also offers `Move up` and `Move down`,
  greyed at the ends. The title blocks count the sheets in their order ("2/3").
  Each move is one undo entry.
- An assistant adds up to 32 sheets to a drawing (`mcp.md`). For people there is no limit.
- With several sheets the Sheet dialog has the `Name` of the sheet, up to 100
  letters. An empty name and one that another sheet has are refused below the
  field, and `Accept` waits.
- Deleting a sheet deletes all that is on it, and one undo brings it back. When it
  was on screen the next one shows, or the one before the last.

## The View dialog

- `Base view` opens it for a new view, `Edit` for one on the sheet. `Shows`
  opens the list of the Assemblies and Parts of the project in the order of the
  project page (`projects.md`), below each Assembly the parts modeled inside
  it, and `Direction` offers Front, Back, Top, Bottom, Left, Right and Iso. The
  field shows such a part as "Shelf in Cabinet".
- A new view starts from the front of what the last view shows, or of the only
  Part or Assembly document there is. Otherwise the list is open.
- `Exploded view` is there for an Assembly that has exploded views
  (`assembly.md` section 12). It offers `Assembled`, which a new view starts
  with, and each of them by name. Side views show the same one. Picking
  something else under `Shows` goes back to `Assembled`. A change from an exploded
  view to `Assembled` holds even when someone else picked the same new Assembly
  and an exploded view of it while the dialog was open.
- `Parts` is there for an Assembly and says `All` or how many it leaves out ("1 left
  out"). Opened, it lists the parts and sub-assemblies the Assembly places, each with an
  eye, and a click on a row or on a line of a part in the view leaves that part out.
  The part under the pointer is marked there as a whole. The list stays open for the
  next one, a click on a row left out brings it back, and `Show all` all of them.
  A sub-assembly goes as a whole. Side views leave out the same, and picking something
  else under `Shows` shows all parts again. With every part left out the dialog says
  "Every part is left out. Show at least one." and `Accept` waits.
- `Scale` offers the scale of the sheet and the ones above, or one typed as
  `3:4`, with whole numbers from 1 to 1000. A decimal is taken as the same scale in
  whole numbers, `1:2.5` as 2:5. A field that opens a list, like `Scale`,
  ends in an arrow down.
- The view follows each key typed there. While the text is no scale it shows at
  the one it had before the typing, the field says why, and Enter and `Accept`
  wait. Esc goes back to that scale too. The typing is one step to undo
  (`ux-core.md` 2.4.1).
- `Center marks` is a checkbox that starts on. It marks each whole circle the view draws face on,
  of circles around one middle the largest, and no rounded corner.
- `Center lines` is a checkbox that starts off. It draws the axes of holes, cylinders and
  cones that go all the way round, where the view looks at them exactly from the side, so none
  in an Iso view, and none for a rounded edge or the end of a slot.
- `Hidden lines` and `Tangent edges` are checkboxes and start off.
  Tangent edges are those between faces that run into each other smoothly, drawn
  thin and never behind material.
- `Iso` is off for a view that has side views or sections.
- The view is previewed on the sheet and can be dragged while the dialog is
  open. The other views stay where they are, unless a new side view needs room
  ("Side views").
- A new view that wasn't dragged goes right of the last one, past the notes and
  dimensions there. When it doesn't fit there it goes below it, then to the
  nearest free place, and with none left to the middle of the room above the
  title block. It keeps 10 mm from the other views and 5 mm from the border, the
  title block, notes, dimensions and the scales written below other views. A
  note counts with the gaps between its lines. Without a place clear of these
  marks it lies on them rather than on a view. The place is rounded to 0.01 mm.
- `Accept` or Enter writes one change. Undo and Redo step through the choices
  while the dialog is open, `Cancel` drops them, and Esc closes the dialog only
  while nothing was changed. The recovery file doesn't keep an open dialog, and
  Undo after `Cancel` doesn't open it again.
- Undo and Redo without a choice to step to say to press Accept or Cancel first
  while the drawing has a step for them, else "Nothing to undo" and "Nothing to
  redo".
- On a phone and an upright tablet its short sheet shows the inputs down to
  `Direction`, or to `Seen from` for a side view, so the view is chosen
  without `All inputs`.
- The dialog warns when the sheet has no room for the view or a side view of it,
  in the words of "The sheet on screen", or when the view lies on another one:
  "Iso lies on Front. Choose a smaller scale or drag it." It also warns when the
  view passes the border of the sheet or lies on the title block, and names its
  first side view that does.
- `Accept` is greyed with its reason while nothing is picked, when what the
  view showed was deleted, and for the first view of a drawing until its model
  is built, since the scale of the sheet comes from it.

### Side views

- `Side view` adds a side of the selected view, or of the first one that isn't
  Iso when none is selected. An Iso view has no sides, so the tool is greyed for
  it, and says to add a base view while there is none.
- `Side of` names that view and can pick another one until Accept. The new view
  then takes a free side of that one, and its hidden lines, tangent edges and center lines
  unless they were changed in the dialog. The dialog closes when someone deletes
  that view or turns it to Iso.
- `Seen from` is Right, Above, Left or Below, as the view it belongs to lies on
  the sheet. A new one takes the first of them that is free and, 20 mm from
  its view, lies inside the border and on no other view nor the title block, with
  the hidden lines
  and tangent edges of its view. After Accept that view is selected, so
  `Side view` again adds the next side.
- When the new side view would pass the border or lie on the title block or on
  another view, the views it belongs to move with it by as little as puts all of
  them 5 mm inside the border and clear of the title block, and 10 mm from the
  others. That is previewed, belongs to the choice of the side, and one undo after
  Accept takes it back too. Without room for them nothing moves and the dialog
  warns. When it takes a side on its own, one that needs no move comes first.
- It is always in line with its view and has its scale unless it gets one of its
  own. Dragging it changes only the gap, which ends where the two touch and where
  the side view meets the edge of the paper.
- When the views grow or move, the gap closes before the side view would pass the
  edge of the paper. Without room even where the two touch it stays there, and
  lies over its view only as far as keeps its middle on the sheet. Nothing is
  written for this: with room again, it has its old gap.
- It is called after the direction it shows, "Right" or "Top". A side of a side
  view can show the model turned in a way no direction does, and is then called
  "Right side" or "From above".
- Deleting a view deletes its side views and sections, and one undo brings them all back.

### Sections

A section shows the inside: what a view shows, cut open along a straight line drawn on that
view, with what lies behind the cut drawn as usual.

- `Section` in the toolbar opens the dialog and waits for the line. The first click takes
  the view under the pointer, or the nearest one within 20 mm, and the second one ends the
  line. A line within 5 degrees of level or upright becomes that. Each end snaps to the middle
  of a circle the view draws and to that of the view, and a start also to the height or the
  side of one, so a level line through a hole takes two clicks beside the view. An Iso view and
  a section can't be cut, and the tool is greyed with that reason in a drawing without another
  view.
- The line cuts all of the model along its whole direction, however short it was drawn. It
  belongs to the model, not to the paper: it moves with its view, takes its scale and stays
  where it is in the part when that grows. A view turned to another direction keeps the line where it
  was on it, so it cuts the model elsewhere.
- The arrows point the way the section looks, to the left of the line as it was drawn, so up
  for one drawn to the right. What lies behind the arrows is taken away. `Look the other way`
  turns them around and shows the other half. A section that is on the sheet stays where it lies then,
  and a drag puts it on the other side.
- `Draw the line again` waits for two new clicks on the same view. The section on the sheet
  keeps the old line until the second one. Esc drops the line begun and the wait, then acts as
  in every dialog.
- The first section of a drawing is A, the next one takes the first free letter, without I, O
  and Q as ISO 128 has it, and after Z come AA and AB. Deleting another section changes no
  letter. No two sections have the same one: when two people add one at once, or an undo brings
  back one whose letter is taken, the later one gets the next free letter. Below the section
  stands "A-A", with its scale when the title block names another one ("A-A (2:1)").
- A new section takes the tangent edges, center marks and center lines of the view it cuts, but
  no hidden lines, since a section is there to do without them. In third angle it goes beside
  its view on the side the arrows come from, in first angle on the side they point to, and
  to the nearest free place when there is no room. It can be dragged anywhere and doesn't move
  with its view.
- Each cut face is hatched. In an Assembly the parts take turns at 45, 135, 30, 120, 60 and 150
  degrees and then with narrower and wider lines, so parts that touch look apart.
- `Cut parts` is there for an Assembly and says `All` or how many it leaves whole ("2 stay whole").
  Opened, it lists the parts and sub-assemblies the view shows, each with a checkbox, and a
  click on a line of a part in the section works too. A part that stays whole is drawn as
  drawings show bolts, nuts and shafts, and hides what lies behind it, unless all of it lies in the half
  that is cut away. `Cut all` cuts all of them again. A new section cuts everything.
- Which parts an Assembly shows and its exploded view come from the view that is cut, and are
  changed there.
- `Accept` is greyed while a line is drawn and while the line cuts nothing ("The line cuts no part.
  Draw it across the model."). When the model changes later so that the line passes beside
  it, the sheet says "The line cuts nothing" in place of the section, its row in the Sheets panel
  has a mark with the reason, and an export waits, as for any view without lines. The line stays
  on its view, and it can be drawn again.
- Dimensions work on a section as on any view and stay on their edges and faces when the model
  changes. Hatching can't be picked. The outline of a cut face belongs to the faces the cut runs through:
  - Two clicks on the two lines of a wall read its thickness, also where one is the wall of a hole or
    both are round, as in a tube. The side of the hole that was clicked counts, not its axis.
  - One click on the line of a flat face reads that line. Where a hole or a slot splits the face, it
    reads the piece that was clicked, so the top of the wall beside a hole gives its thickness too.
    The number is the distance of the two ends, also when something is taken out between them later.
    When another hole or a slot takes one of the ends away, the dimension is lost.
  - One click on the line of a round face reads its diameter or radius, as everywhere.
- A dimension on what the section takes away, as after `Look the other way` or a new line, is red with
  its number struck through and says "It is cut away here." It is black again
  once that shows. An edge the cut goes through is measured as long as it is in the part.
- A section has no side views and no section of its own.

## Dimensions

- `Dimension` in the toolbar opens the dialog. It is greyed with "Add a view
  first" on a sheet without one. A click on a line of a view picks the edge or
  the round face it is the outline of. What a click would pick lights up under
  the pointer, only in the view of the first pick once there is one.
- The number then follows the pointer, and a click beside the lines places it.
  That writes the dimension as one undo entry, and the dialog goes on with the
  next one. A second click on a line before that measures between the two, unless
  it is on the same one, as in a double click.
- A second pick that measures nothing with the first, such as a spline, is refused
  with the reason, and the first one stays picked.
- Where a section cuts a face in several pieces and an end of the picked piece cannot
  be followed, the dialog asks for a second edge. The piece alone has no length
  dimension. It never gives the distance across the gaps. A cut line in one piece
  measures its whole length, also where another body covers a part of it.

| Picked | Measures |
|---|---|
| A straight edge | Its length |
| A circle, an arc or a round face | Diameter of a whole one, radius of a part of one |
| Two places, such as the middles of two holes | The distance between them |
| A place and an edge, or two parallel edges | The distance square to the edge |
| Two edges at an angle | The angle the number is placed in |

- A length, a distance or an angle is the one the view shows, as drafting expects,
  so an edge that also runs into the depth reads shorter than it is. The dialog
  then says "Seen at an angle, the edge is 14.14 mm long."
- An angle keeps the side of each edge it was placed on. No other scale, changed
  length or drag of its number turns it into the one beside it, only `Pick again`
  does. Its arc runs on to a number that lies beside it.
- Two edges that run apart by less than 0.01 mm on 1 m are parallel and have a
  distance. An angle that would be written as 0 or 180 degrees is not offered.

- An askew edge or two places askew measure horizontally while the number is above
  or below them, vertically while it is beside them, else the shortest way. `Type`
  picks one for good: Aligned, Horizontal, Vertical, Diameter, Radius or Angle, as
  far as the picks allow.
- `Decimals` is `Auto` or 0 to 4. `Auto` writes up to 2 digits in millimeters, 3
  in inches and 1 for angles. Millimeters and angles leave out zeros at the end,
  and inches keep them, after ASME Y14.5. Rounding is not marked: 12.345 mm reads
  12.35 and 0.004 mm reads 0. With a tolerance `Auto` writes at least as many digits as
  that has, so 12.345 mm reads `12.345 ±0.001`, since a rounded number would shift
  what the tolerance allows. Decimals someone chose stay, and when they round further
  than that the dialog says "Rounded further than its tolerance allows. The model
  gives 12.345 mm. Choose Auto or more decimals."
- `Tolerance and text` below that folds out what most dimensions do without. The rows
  stay while something is set in them, and for the next dimension. Editing the
  text leaves a tolerance someone else changed while the dialog was open, and
  editing the tolerance leaves their text around the number.
  - `Tolerance` is `None`, `±` for as much above as below, `Limits` for an upper and a
    lower one, or `Fit` for a code of ISO 286 such as H7, g6 or H7/g6. The limits are in
    the unit of the number, degrees for an angle. When someone changes the drawing's
    unit, the open fields keep their digits and unit, also through Undo and Redo.
    The sheet writes them in the drawing's current unit behind the
    number on the same line: `20 ±0.1`, `20 +0.2/-0.1`, `20 H7`, each with as many digits
    as it was typed with, up to 4 or in inches up to 6, in inches at least as many as
    the number. More digits are refused. Limits as far above as below read `±` as well.
    If a change of unit would write two different limits alike, the Sheet dialog names
    the dimension and its sheet and asks to keep the unit or edit the limits. A drawing
    already saved that way shows enough extra digits to tell the limits apart.
    A fit is only its code, without the limits it stands for, and goes with a length or
    a diameter. A tolerance belongs to what it was given for: a length or a diameter, a
    radius, or an angle. When the dimension then measures another of the three, the
    tolerance goes, and the dialog says "The tolerance is gone, since this measures
    something else now." So ±0.1 on a diameter never becomes ±0.1 on its radius, which
    would allow twice as much.
  - `Before` and `After` take text around the number, such as "4x " or " typ.", up to 100
    letters each, with the spaces they are to have there. Where a letter or digit of
    them would touch the number, the sheet puts a space between the two, so "4x" before
    `Ø8 H7` reads `4x Ø8 H7`, and "1" before 20 never reads 120. Letters nobody sees,
    some of which turn the text after them around, are refused.
  - `Number` is `Measured`, or `Own text` for a text in place of the number. The dialog
    then says "Not measured. The model gives 20 mm, and this text does not follow
    it.", and the bar of the selected dimension says "Own text, not measured". Such a
    dimension has no tolerance.
  - What can't be read, such as limits the wrong way round, says so in the dialog and
    blocks `Accept`.
- `Accept` or Enter places the number beside the view, wherever the pointer is,
  on the side of what it measures. Where it would lie on the title block it goes
  to the other side of the view, when it lies inside the border there and on no
  other view, dimension, note or scale below a view. An assistant's dimension
  without a place goes there too. Undo and Redo step through the picks while there are any, and
  through the drawing while there are none. Esc drops the picks first, then
  closes the dialog.
- Clicks on a view that shows an Iso corner measure only a radius, a diameter and
  the length of one straight edge, which are true to size there. The others say why
  not.
- A dimension moves along with its view and never changes the part. Lengths are in
  the size of the part, whatever the scale. Dragging the number is one undo entry,
  and the number reads from below or from the right wherever it lies.
- `Edit` opens the same dialog with `Pick again` for what it measures. The number
  stays in its place, also when it measures something else then.

### After the part changed

An edge or face is kept by its name in its part (`naming.md`), so the number
follows the part, and moving the part in its assembly changes nothing.

| Found | On the sheet | In the file |
|---|---|---|
| Surely the same | Black, with the number of now | Printed |
| Maybe another one: only its neighbors or its place tell, or an edit may have given its name to another one | Amber, with the number of now | Printed, Export warns first |
| Not at all | Red where it was last, its old number struck through | Left out, Export says how many |

- Names count the holes of a step, the pieces of a cut and the edges between two
  faces, and an edit can hand such a name on. A dimension therefore knows its hole by
  the axis: when an earlier hole is removed it stays on its own one in black, and when
  its own one is removed it turns amber or red. It also turns amber when none is
  exactly where it was and there are more or fewer pieces or edges of its name than
  when it was picked, or the one before or after it in their order now lies the other
  way, as when a turned wall swaps its two edges. A changed length alone never turns
  one amber.
- If a hole of a step with several holes moves off its axis, the same count can
  mean that an earlier hole was deleted and a new one added. When the old axis
  is gone, the dimension shows the hole of the same number in amber. For example,
  after a row at 10, 20 and 30 mm changes to 21, 31 and 45 mm, the dimension to
  the middle hole reads 31 in amber. Pick again to measure the hole at 21.
- A proportional resize keeps the number black when the hole and its recorded
  neighbors scale alike from the part origin in each coordinate. It needs at
  least one such neighbor, and landing on a neighbor's old axis still turns the
  number amber. A replacement that looks just like a resize can still pass this
  check. The dimension has no record of which sketch point the hole followed.
- A wall turned by more than a right angle in one edit can also hand a dimension from
  one of its edges to another in black.
- A section can cut a part on two sides, such as a pin in its hole. When one of the parts a
  dimension measures between was turned in the Assembly by more than about 60 degrees since,
  nothing says which side is meant. The dimension then is amber with the side that lies where the
  picked one lay, and says "Its part was turned. Check it." A dimension within one part turns with
  it and stays black.
- The row of the view in the Sheets panel shows a warning with how many of its
  dimensions are amber and red as its tip.
- The suggestion bar says why for the selected one. `Looks right` keeps the edge
  that was found and turns the dimension black, in one undo entry, and
  `Pick again` opens the dialog to pick another.
- In an exploded view a dimension moves along with its part and reads the same. One
  between two parts that stand apart there is no length of the assembly, so it is red
  with a `?` until the view shows them together again, and a new one says "These two
  parts stand apart in the exploded view, so no dimension fits between them." Parts that
  moved by the same way still have one. A trail can't be picked.
- A dimension on a part its view leaves out is red with its number struck through, and
  says "Its part is left out here." It is black again once the part is back.
- What it measures can also turn so that its kind no longer fits, or its view can
  be set to Iso. The dimension is then red with a `?`.
- While lines are worked out the dimension keeps its last number.

## Notes

- `Note` in the toolbar opens the dialog with a field for the first line and one
  more after each line typed, up to 8. An empty line between two others keeps its
  room.
- A new note starts on the left above the title block. A click on the sheet or a
  drag puts it elsewhere. `Accept` waits for a text.
- The typing in one line is one step to undo. The dialog names letters the font of
  drawings lacks.
- On other paper a note keeps its share of the room above the title block, like
  the views.

## Parts list

A parts list names the parts of the Assembly a view shows, how many of each it takes and what
they are made of, with a number for each that stands at the part in the view too.

- `Parts list` in the toolbar opens the dialog. It is of the view the selected one belongs to, else
  of the first view of an Assembly on the sheet. Without one the tool is greyed with "Pick a
  view of an assembly with parts.", and with "This view has a parts list already." when each of
  them has one. A drawing can have one list for each view of a model, on the sheet of that view.
- The columns are `No.`, `Qty`, `Name` and `Material`. The rows are the ones the Parts list of the
  Assembly counts (`assembly.md`): every placed part, also in the assemblies it places, one row for all
  that are alike, and a row of its own for a part placed with other parameters ("Post (length =
  60 mm)").
  A part of several materials names each once. Hidden parts count, and so do those the view
  leaves out, since the list is about the Assembly.
- The list stands on the title block with its heads at the bottom and grows up, as ISO 7573 has it.
  Where a new one would cover a view there, it goes to the highest place that covers none, the one
  farthest left, clear of dimensions and notes where it can be. Without such a place it stays on the
  title block and says so. A list that is on the sheet never moves by itself.
  When it reaches the border it goes on in a column to its left. A drag puts it anywhere within
  the border, and `Move above the title block` puts it back. On other paper a moved list keeps its
  share of the room, like a note.
- Rows without room are left out. The dialog and the sheet say how many ("2 parts have no room on the
  sheet. Choose a larger sheet."), and an export warns. The same three say so when the list lies on
  a view ("The parts list lies on Front. Drag it, or choose a larger sheet."), both when both are so.
- A part keeps its number when others come or go, and no other part ever gets it, so the number on
  a printed sheet stays right. For that an export of the sheet saves the numbers it shows, only when
  one isn't saved yet. That is no step of Undo, since the print keeps them, and leaves Redo as it is.
  Someone who can't edit the project exports without saving them, and so does an assistant. When two
  people each export with another new part before their changes meet, both prints show the same number
  for it. The later part then gets the next free one, and its print is wrong. A part whose parameters
  changed keeps the number too. Another model for the view starts the numbers over.
- `Numbers on the view`, on for a new list, puts each number in a circle beside the view with an
  arrow to its part. The circles stand in one row around the view, in several only where one has no
  room for all, clear of views, lists, dimensions, notes and the title block where there is room, and
  no two arrows cross. A drag puts one elsewhere, and
  `Arrange the numbers` lets all of them find their places again. Both buttons are there only
  once something was moved.
- A part with no visible line in the view has no number there, and the dialog says how many.
  A view without lines, like one with all parts left out, has no numbers at all.
  Every part has its row all the same.
- A click selects the list or one of its circles, and a double click on either opens the dialog.
  Deleting the list takes its circles along, and one circle can't be deleted alone. Moving either
  is one undo entry.
- While the Assembly is built after a change, the list keeps its rows. When it can't be counted,
  because a step failed or a part is missing, the list says so in place of its rows, and an export
  waits, as for a view without lines. Deleting the view deletes its list.
- The texts are in the PDF and the DXF as on the sheet. In the DXF the list lies on the layers of the
  border and the title block and the circles on that of the dimensions.

## The Sheet dialog

- `Sheet` in the toolbar opens it. `Paper` offers A4 to A0, ANSI A to E and
  `Custom`, and `Orientation` landscape or portrait.
- `Custom` starts from the size the sheet has and takes a width and a height from
  50 to 5000 mm, 5080 being the most a PDF page can have. While a side is refused
  the sheet keeps the one before, the field says why and `Accept` waits. The
  typing of one side is one step to undo.
- On other paper each view keeps its share of the room above the title block, and
  a side view keeps its gap. The scale stays. When one person changes the paper
  size and another its orientation, the views keep their share on the resulting sheet.
- `Scale` sets the scale of every view without
  one of its own, as in the View dialog.
- `Side views` picks first or third angle for the whole drawing and says on
  which side the view from the right lies. Other paper leaves it as it is, also
  between A and ANSI. Neither asks for any lines.
- `Lengths in` picks millimeters or inches for every dimension of the drawing, and
  the title block names it. Paper stays in millimeters.
- All of it is previewed, and Accept writes it as one change. Views can't be
  dragged while the dialog is open.
- The dialog warns of the first view the sheet has no room for, else it names the
  first that passes the border of the sheet or lies on its title block.

## The Title block dialog

- `Title block` in the toolbar or a double click on the block opens it. It has the
  texts `Title`, `Number`, `Author`, `Date` and `Material`, each free to type.
- An empty title is the name of the document, which the field shows in gray. Any
  other empty text stays blank.
- The sheet follows each key. The typing in one field is one step to undo, and
  `Accept` or Enter writes all of them as one change.
- A text takes up to 100 letters, more than its place shows. The dialog says so
  once one is full.
- The dialog names letters the font of drawings lacks.

## Export

- `Export` in the toolbar opens the dialog. It is greyed
  with its reason in a drawing without a view and while another dialog is open. It works at an
  earlier point of History too, whose date and time then end the file name.
- `PDF` is the sheet at its paper size with everything as on screen, except that
  hidden lines are black, since their gray on screen only keeps dashes apart from
  afar. A drawing with several sheets gives one page for each, in their order and
  each at its own paper size. `Sheets` picks `All` of them, which it starts with, or
  `This one`, the sheet on screen. A sheet without a view is a page too. Lines are
  curves of the exact pen width, and text can be searched and
  copied. The file holds only the letters it uses, and is named after the
  document, also in its title.
- `DXF` has `Contents`: the sheet on screen in millimeters of paper, or one of its views at
  full size, whatever its scale, for a laser cutter or another CAD tool.
- A sheet has the layers `VISIBLE`, `HATCH`, `SECTION`, `SECTION_ENDS`, `HIDDEN`, `TANGENT`,
  `CENTER`, `AXIS`, `TRAIL`,
  `DIMENSIONS`, `BORDER`, `TITLE` and `TEXT` with their pen widths, each only when
  something lies on it. Dimensions and notes are lines, filled arrows and text, no DXF
  dimensions. `Text` is written `As text`, which the program
  opening the file draws in a font of its own, or `As lines`, the outlines of its
  letters. A typed character code such as `\U+00D8` stays as typed in both.
- A view has `VISIBLE`, `HIDDEN` when it shows hidden lines, and `TRAIL` for
  the trails of an exploded view. Tangent edges, center marks, center lines, hatching, the lines of
  sections and dimensions are left out, since a cutter would follow them.
  A hidden edge under a tangent on the sheet remains a hidden edge in the file.
- The dialog says what it writes ("Bracket drawing.pdf, A4, 297 x 210 mm.", for
  several sheets "Bracket drawing.pdf, 3 sheets, A4, 297 x 210 mm.", without the
  size when they differ) and
  above that, as warnings, what to know first: everything that failed in what the
  views show, steps whose shape may not be as meant and damaged parts of an imported
  file (`export.md`), each once and at most three, then "And 2 more in what the views
  show.",
  dimensions that lost what they measured ("1 dimension lost what it measured, so
  the file has no number there.") or may measure something else, own texts with a
  digit in place of the number ("1 dimension has a typed number, which does not follow
  the model. Check it before you export."), every view the sheet
  has no room for, which the file cuts off at the edge of the paper, else a view on
  the border or the title block, and letters the font lacks. In a file of several
  sheets each names its sheet ("Sheet 2: Front is too large for the sheet. ...").
- Enter exports like the `Export` button, and does nothing while that is grey. Esc
  closes the open list of `Contents` first, then the dialog.
- While lines are worked out `Export` waits. A view that shows no lines, for one
  whose part was deleted, keeps the sheet from being written, and the dialog names
  it and says why with the mark of an error (`steps.md`), a failed step by its name
  as in the Sheets panel. A drawing that misses a view without saying so would be
  worse. An export that failed says so the same way.

## The data

- A Drawing is a document whose primary data is of the Drawing module
  (`65d8d4bf-c362-4518-a7c9-44698e272c99`), at version 5 (`saved-format.md`). It holds sheets,
  the projection angle and the unit its lengths are written in, all shared
  by everyone and undone like any change. It has no user, session or shared
  data.
- It stores what each view shows and where it lies, never a line of it, so
  a view always follows its part.
- A sheet has a name, a paper, a scale, the texts of its title block, its
  views, its dimensions, its notes and its parts lists. The paper is A4 to A0, ANSI A to E, or a width and a height.
  A named paper lies upright or landscape, a typed one as its sizes say.
- Places on a sheet are millimeters of paper from its lower left corner, X
  to the right and Y up, also when lengths are written in inches.
- A scale is two whole numbers above zero, paper to model: `1:2` draws at
  half size.
- An empty title is the name of the document, any other empty text stays
  blank.

### Views

- A view shows a model, the primary data of a Part or Assembly document or a
  part modeled inside an assembly, from the front, back, top, bottom, left,
  right or the Iso corner between front, right and top. Z is up and the front
  faces -Y, as on the view cube. It stores the place of its middle on the sheet,
  the exploded view it shows as `explosion`, and the instances of its Assembly it
  shows nothing of as `left_out`, a sorted list. Both are left out when there are none,
  and setting another source ends both. Each instance is left out and shown again by a
  change of its own (`SetPartShown`), so two people who each leave one out keep both,
  and Undo brings back only one's own. An instance the Assembly no longer has changes
  nothing.
- The middle of a view is the middle of the box around its visible lines, as
  they lie on the paper, trails too. Hidden lines don't count, so showing them moves
  nothing, and neither do the edges between smooth faces, which never reach
  past the others, nor center lines. The gap to a side view lies between two such boxes.
- Or it shows a side of another view of its sheet: left, right, above or
  below. The view on the right shows what someone standing right of the first
  view sees, whatever that view shows. It stores the gap between the two in
  millimeters of paper, and no place. The sheet can show a smaller gap than the
  stored one ("Side views").
- Or it is a section of another view of its sheet. It stores its place, its letter and
  as `cut` the line it is cut along, two points in millimeters of the model, right and up from its
  origin as that view shows it. Beside the line stand whether it looks to the right of it
  (`flipped`) and the instances that stay whole (`whole`), a sorted list, both left out when off
  or empty. Each part gets a change of its own (`SetPartWhole`), as for parts left out.
  A letter another section has, an empty one and one of more than 8 letters becomes the next free one
  when the section is added.
- An Iso view has no side views and no sections, and a section has none either. Adding one to
  them does nothing, nor does turning a view that has some to Iso.
- The projection angle says where a side view lies. In third angle the right
  side lies on the right and the one above lies above, in first angle each
  lies across. The angle is one setting of the drawing, so changing it
  changes no view.
- A view without a scale of its own takes that of the view it is a side of,
  then that of its sheet.
- Each view says whether it draws hidden lines, the edges between faces that run
  into each other smoothly, center marks, and as `axes` center lines, which is written
  only when on. Only center marks start on. Version 1 had no center marks and no version
  before 4 center lines, so a view saved by one reads without them and looks as it did.

### Dimensions and notes

- A dimension stores its view, what it measures, the place of its number and how
  many digits it shows, never the number itself. It measures a distance (from
  one item to another or from end to end of one, horizontally, vertically or the
  shortest way), a radius, a diameter or an angle.
- It may store a `tolerance`: `Symmetric` with one number, `Limits` with an `upper` and a
  `lower` one, each in millimeters of the part or in degrees and counted from the
  measured size, or `Fit` with the code. Beside it stands what it was given for (`on`):
  `Size` for a distance or a diameter, `Radius` or `Angle`. While the dimension measures
  something else, as when two people edited it at once, or has a text in place of its
  number, the tolerance is not shown and not read (`Dimension::applied_tolerance`). And
  a `text`: `Around` the number with `before`
  and `after`, or `Instead` of it. Both are left out when there are none, as in every
  drawing before version 4.
- An item is an edge or a face by its name in its part with its last place and
  size there (`naming.md`), and the instances leading to that part in an Assembly.
  The old number of a dimension that lost its item comes from that size.
- An item also stores how many items its name fit but for an order when it was picked
  (`alike`), which way the ones before and after it in that order lay (`beside`, left
  out when there are none), and for each hole its name counts how many the step had and
  the axes of it and the holes before and after it (`holes`, left out when there are
  none).
  `Looks right` stores all of it anew.
- An item picked where a section cuts it stores as `cut` on which side that is: the side of a round
  face, or the end of a line on an edge. `in_part` is the way there from the middle of the circle, at
  length 1 in the part, for another curve from the middle of the two places the plane cuts or
  from the line between its ends, and zero for an edge that does not bend. Between two parts
  `in_model` is the same way in the Assembly, and when the two lead to different sides one of the
  parts was turned. `cut` is left out for all of an edge or a face, as in every drawing before
  version 5.
- An angle stores which way it leaves the corner along each edge (`rays`): toward the
  middle of the edge, away from it, or along an edge that lies on both sides of the
  corner, each with its direction in the part. The middle counts while the edge lies on
  one side of the corner, and the direction once the corner has moved into the edge.
- The place of a number counts from the middle of what it measures, that of an angle
  from its corner, in millimeters of paper, so it goes along when that moves.
- A note stores its text, with a line break between two lines, and where its first
  line starts on the sheet.

### Parts lists

- A parts list stores its view, a view of a model, its lower right corner as `at`, left out while
  it stands on the title block, whether the view shows the numbers (`balloons`), the middle of
  each circle someone moved (`placed`, by number, in millimeters of paper from the middle of the
  view) and the number each part got (`numbers`). Quantities, names and materials come from
  the Assembly.
- A part is the data a placement shows with the parameters that placement sets (`overrides`), as
  far as they change the part. Two placements with the same ones are one part.
- `numbers` holds a part the Assembly lost too, so it gets its number back when it returns. A new
  part has the next number after the highest one ever given, as soon as it shows. The number is
  saved with the next change of the list, and until then it depends only on the order of the parts in the
  Assembly. An export of the sheet saves it as well. When the overrides of a part changed, it takes the
  number of its old self. Once the highest number there can be is taken, a new part has the lowest free one.
- Of two people who give one number to two parts, the later part gets the next free one.
- When two people number two variants of one part at once, the same part with other parameters, the
  later one keeps the number and the first gets the next free one.

### Changes

`DrawingTransaction` sets the angle or the unit, and adds, edits and removes
sheets, views, dimensions, notes and parts lists. An edit sets one field, so two people who edit different
fields of one view both keep what they set, and of two edits of one field the
later one counts.

- Removing a view removes its sides, its sections and theirs, each with its dimensions
  and its parts list.
  Removing a sheet removes everything on it.
- A new sheet lies last. `MoveSheet` puts one right before another one, or last,
  and does nothing when either is gone. So the order comes out the same for
  everyone, whatever else happened to the sheets meanwhile.
- A dimension is added to the sheet of its view, and does nothing without that
  view.
- A parts list is added to the sheet of its view, and does nothing without that view or when the view
  has one already. `GiveNumbers` gives numbers only to parts without one.
- Adding a sheet, view, dimension, note or parts list under an id the drawing holds does nothing, nor
  does adding a side or a section of a view its sheet does not hold. So a side added while
  someone else deleted its view goes with it.
- A change to a missing sheet, view, dimension, note or parts list does nothing, nor does a place for a
  side view, an exploded view or parts to leave out for one, a gap for a view of a model or a paper without a size.
- No number is written unless it is finite, which `Finite` makes sure of.
- Applying a change checks what no dialog or command writes. A section whose line has no length or goes
  farther than 1e9 mm from the origin of the model, or that lies farther than 1e6 mm from the corner of
  the paper, is not added, and a change to such a line or place does nothing. The same bound of the
  paper holds for a parts list and its circles. A list that brings one number twice or one part twice is
  read as if its numbers were given one after the other.

A drawing names the models of its views as its references
(`project::DataReferences`), so deleting a part can name the drawings that
show it.

    {"AddSheet":{"id":"S1","name":"Sheet 1","paper":"A4","landscape":false,"scale":{"paper":1,"model":2},"title":{"title":"","number":"","author":"","date":"","material":""},"views":[]}}
    {"EditSheet":{"id":"S1","change":{"SetTitle":{"field":"Number","text":"BR-01"}}}}
    {"AddView":{"sheet":"S1","view":{"id":"V1","shows":{"Model":{"source":"E1","direction":"Front","at":[70.5,180.0]}},"scale":null,"hidden":false,"smooth":false,"centers":true}}}
    {"AddView":{"sheet":"S1","view":{"id":"V2","shows":{"Side":{"of":"V1","side":"Right","gap":20.0}},"scale":null,"hidden":false,"smooth":false,"centers":true}}}
    {"AddView":{"sheet":"S1","view":{"id":"V3","shows":{"Section":{"of":"V1","letter":"A","cut":{"line":[[10.0,-5.0],[10.0,25.0]]},"at":[120.0,180.0]}},"scale":null,"hidden":false,"smooth":false,"centers":true}}}
    {"EditView":{"id":"V3","change":{"SetPartWhole":{"part":"I2","whole":true}}}}
    {"EditView":{"id":"V1","change":{"SetPlace":[90.25,140.0]}}}
    {"EditView":{"id":"V1","change":{"SetExplosion":"X1"}}}
    {"EditView":{"id":"V1","change":{"SetPartShown":{"part":"I2","shown":false}}}}
    {"AddDimension":{"id":"D1","view":"V1","measures":{"Diameter":{"path":[],"on":{"name":...},"alike":1,"holes":[{"count":2,"axes":[null,[10.0,10.0,0.0],[25.0,10.0,0.0]]}]}},"at":[12.0,8.0],"decimals":null}}
    {"EditDimension":{"id":"D1","change":{"SetDecimals":1}}}
    {"EditDimension":{"id":"D1","change":{"SetTolerance":{"on":"Size","off":{"Limits":{"upper":0.2,"lower":-0.1}}}}}}
    {"EditDimension":{"id":"D1","change":{"SetText":{"Around":{"before":"4x ","after":""}}}}}
    {"AddNote":{"sheet":"S1","note":{"id":"N1","at":[25.0,60.0],"text":"Deburr all edges"}}}
    {"AddPartsTable":{"id":"P1","view":"V1","numbers":[{"part":{"source":"E2"},"number":1},{"part":{"source":"E3"},"number":2}],"balloons":true}}
    {"EditPartsTable":{"id":"P1","change":{"SetPlace":[200.0,120.25]}}}
    {"EditPartsTable":{"id":"P1","change":{"PlaceBalloon":{"number":2,"at":[-42.5,30.0]}}}}
    {"EditPartsTable":{"id":"P1","change":{"GiveNumbers":[{"part":{"source":"E4"},"number":3}]}}}
    {"MoveSheet":{"id":"S2","before":"S1"}}
    {"RemoveView":"V1"}

The log of `crates/cadara/tests/every_change.rs` holds every kind of change as
it is stored, and the baseline project `drawing` holds drawings the app made
(`saved-format.md` section 11). A build without the Drawing module refuses a
project with a drawing, and opens every other one.

## Not built yet

- Geometric tolerances, and the limits a fit stands for.
- Sections along a line with steps, half sections and details, and a section line that follows
  the hole it goes through.
- Other columns of a parts list, like a part number, and own texts in it.

Some of the approved form of the data waits for what uses it, each added
later without a migration:

- A view from any direction, `Direction::Free`.
- The user data, which sheet is open with its pan and zoom, and the session
  data, the draft of an open dialog.
