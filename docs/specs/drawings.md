# Drawings

Scope: Drawing documents, sheets of paper with views of the parts and
assemblies of a project (#224). Built are the data
(`crates/drawing-module`), a workspace that shows a sheet, lays out base
views and side views and fills in the title block
(`crates/drawing-workspace`), and PDF and DXF files of the sheet. "Not built
yet" lists the rest.

## Making a drawing

- `New drawing` in the title menu of a Part or an Assembly makes a Drawing
  named "Bracket drawing" beside its document, in the same folder, and opens
  it in a tab. A name that is taken gets the next number ("Bracket
  drawing 2"). One undo entry holds the sheet and its first view.
- The sheet is A4, landscape, in first angle, with one Front view in the
  middle of the room above the title block. Its scale is the largest of 10:1,
  5:1, 2:1, 1:1, 1:2, 1:5, 1:10, 1:20, 1:50 and 1:100 at which this view, with
  one beside it and one below it, fills at most 80 % of the width and height of
  that room.
- The entry is greyed with its reason while the model is being built, also
  again after a change, when it could not be built, when nothing is modeled
  yet, and for an inline part. A failed step that leaves a shape doesn't grey
  it. A Drawing has no such entry.
- `Drawing` in the `+ New document` menu makes a drawing without a sheet. It
  says "Add a view of a part or an assembly." and offers `Base view`. The
  first view adds the sheet by the same rule, in the same undo entry.
- A row of a drawing on the Projects page shows the icon of the kind in
  place of a thumbnail. An Assembly doesn't offer drawings in its Insert
  picker.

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
- A long title takes smaller letters, then two lines. Any other text that is too
  long gets smaller down to 1.8 mm and is then cut off with "…".
- Text is in Fira Sans, 1.8 mm high for the names of the fields, 2.5 mm for their
  texts and 5 mm for the title. A letter the font lacks shows as an empty box.
- It opens fitted into the free part of the window, beside the panels and
  above the suggestion bar, at every window size. The View dialog moves it
  only where the dialog takes an edge of the window (a phone).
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
- When the exploded view is gone, the view shows the parts together with an
  amber frame and "Front showed an exploded view that is gone, so its parts
  stand together. Edit it and choose another one or Assembled." on the sheet, as
  the tip of its row and in the Export dialog. Its side views leave that to it,
  and one written alone says "Edit Front and choose".
  The View dialog says so too, with `Gone` under `Exploded view`, until another
  one or `Assembled` is chosen, and an Undo in the Assembly brings it back. A
  deleted Part or Assembly leaves no lines, since there is nothing left to draw.
- When a step of what a view shows failed, the view keeps the lines of the
  rest in a red frame, and its row turns red with "Hole 1 of Bracket failed,
  so the view may miss something. Open Bracket to see why." as its tip. The
  View dialog says the same. In an Assembly that counts for every part in it,
  also in assemblies it places, and for a part that could not be placed. A
  part with nothing modeled yet has not failed.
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
| Double click a view | Opens its dialog |
| Double click the title block | Opens its dialog |
| Double click paper, F | Fits the sheet |
| B, S | Base view, Side view |
| Delete, Backspace | Deletes the selected view |
| Esc | Drops a drag, closes the menu or the dialog, clears the selection |
| Tap with two fingers | Undo, with a notice naming what it undid or "Nothing to undo" |

- `Scroll input` in the View menu of a Part or an Assembly counts for drawings
  too, and so does a touchpad seen anywhere in the app (`ux-core.md`).
- Esc during the drag of a view puts it back, and the rest of the drag moves
  nothing. A pan stops when the middle of the window reaches the edge of the
  paper.
- The middle of a view stays on the sheet, also of one whose model grew or
  moved, and a drop is rounded to 0.01 mm. Moving a view asks for no lines and is
  one undo entry.
- A view the sheet has no room for has an amber frame and a warning on its row in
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
  warning when that has none. While a view is dragged and while a dialog is open,
  which says it itself, the sheet doesn't.
- The Sheets panel lists the sheets with paper and scale and under each its
  views with what they show, a side view under the one it belongs to. A double
  click on a sheet opens its dialog. A right press on a row opens `Edit`,
  `Open what it shows` and `Delete`. The suggestion bar offers `Edit`,
  `Side view`, `Open` and `Delete` for the selected view and `Base view` when
  nothing is selected.
- Deleting a Part or Assembly that a drawing shows, directly or in an
  assembly, asks first and names the drawing. The view stays and can show
  something else.
- At an earlier point of History the sheet shows as it was, with the models of
  that point, and nothing on it moves (`history.md`).

## The View dialog

- `Base view` opens it for a new view, `Edit` for one on the sheet. `Shows`
  opens the list of the Parts and Assemblies of the project by name, and
  `Direction` offers Front, Back, Top, Bottom, Left, Right and Iso.
- A new view starts from the front of what the last view shows, or of the only
  Part or Assembly there is. Otherwise the list is open.
- `Exploded view` is there for an Assembly that has exploded views
  (`assembly.md` section 12). It offers `Assembled`, which a new view starts
  with, and each of them by name. Side views show the same one. Picking
  something else under `Shows` goes back to `Assembled`.
- `Scale` offers the scale of the sheet and the ones above, or one typed as
  `3:4`, with whole numbers up to 1000. A decimal is taken as the same scale in
  whole numbers, `1:2.5` as 2:5.
- The view follows each key typed there. While the text is no scale it shows at
  the one it had before the typing, the field says why, and Enter and `Accept`
  wait. Esc goes back to that scale too. The typing is one step to undo
  (`ux-core.md` 2.4.1).
- `Hidden lines` and `Tangent edges` start off.
  Tangent edges are those between faces that run into each other smoothly, drawn
  thin and never behind material.
- `Iso` is off for a view that has side views.
- The view is previewed on the sheet and can be dragged while the dialog is
  open. The other views stay where they are.
- A new view that wasn't dragged goes right of the last one. When it doesn't
  fit there it goes below it, then to the nearest free place, and with none
  left to the middle of the room above the title block. It keeps 10 mm from the
  other views and 5 mm from the border and the title block.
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
  in the words of "The sheet on screen". Else it says when the view passes the
  border of the sheet or lies on the title block, and names its first side view
  that does.
- `Accept` is greyed with its reason while nothing is picked, when what the
  view showed was deleted, and for the first view of a drawing until its model
  is built, since the scale of the sheet comes from it.

### Side views

- `Side view` adds a side of the selected view, or of the first one that isn't
  Iso when none is selected. An Iso view has no sides, so the tool is greyed for
  it, and says to add a base view while there is none.
- `Side of` names that view and can pick another one until Accept. The new view
  then takes a free side of that one, and its hidden lines and tangent edges
  unless they were changed in the dialog. The dialog closes when someone deletes
  that view or turns it to Iso.
- `Seen from` is Right, Above, Left or Below, as the view it belongs to lies on
  the sheet. A new one takes the first of them that is free and, 20 mm from
  its view, lies inside the border and on no other view nor the title block, with
  the hidden lines
  and tangent edges of its view. After Accept that view is selected, so
  `Side view` again adds the next side.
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
- Deleting a view deletes its side views, and one undo brings them all back.

## The Sheet dialog

- `Sheet` in the toolbar opens it. `Paper` offers A4 to A0, ANSI A to E and
  `Custom`, and `Orientation` landscape or portrait.
- `Custom` starts from the size the sheet has and takes a width and a height from
  50 to 5000 mm, 5080 being the most a PDF page can have. While a side is refused
  the sheet keeps the one before, the field says why and `Accept` waits. The
  typing of one side is one step to undo.
- On other paper each view keeps its share of the room above the title block, and
  a side view keeps its gap. The scale stays.
- `Scale` sets the scale of every view without
  one of its own, as in the View dialog.
- `Side views` picks first or third angle for the whole drawing and says on
  which side the view from the right lies. Other paper leaves it as it is, also
  between A and ANSI. Neither asks for any lines.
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

- `Export` in the toolbar opens the dialog for the sheet on screen. It is greyed
  with its reason without a view and while another dialog is open. It works at an
  earlier point of History too, whose date and time then end the file name.
- `PDF` is the sheet at its paper size with everything as on screen, except that
  hidden lines are black, since their gray on screen only keeps dashes apart from
  afar. Lines are curves of the exact pen width, and text can be searched and
  copied. The file holds only the letters it uses, and is named after the
  document, also in its title.
- `DXF` has `Contents`: the sheet in millimeters of paper, or one of its views at
  full size, whatever its scale, for a laser cutter or another CAD tool.
- A sheet has the layers `VISIBLE`, `HIDDEN`, `TANGENT`, `TRAIL`, `BORDER`,
  `TITLE` and `TEXT` with their pen widths, each only when something lies on it. `Text` is written `As text`, which the program
  opening the file draws in a font of its own, or `As lines`, the outlines of its
  letters.
- A view has `VISIBLE`, `HIDDEN` when it shows hidden lines, and `TRAIL` for
  the trails of an exploded view. Tangent edges
  are left out, since a cutter would follow them.
- The dialog says what it writes ("Bracket drawing.pdf, A4, 297 x 210 mm.") and
  above that what to know first: a failed step in what a view shows, every view
  the sheet has no room for, which the file cuts off at the edge of the paper, else
  a view on the border or the title block, and letters the font lacks.
- Esc closes the open list of `Contents` first, then the dialog.
- While lines are worked out `Export` waits. A view that shows no lines, for one
  whose part was deleted, keeps the sheet from being written, and the dialog names
  it and says why, a failed step by its name as in the Sheets panel. A drawing that misses a view without saying so would be worse.

## The data

- A Drawing is a document whose primary data is of the Drawing module
  (`65d8d4bf-c362-4518-a7c9-44698e272c99`), at version 2. It holds sheets,
  the projection angle and the unit its lengths are written in, all shared
  by everyone and undone like any change. It has no user, session or shared
  data.
- It stores what each view shows and where it lies, never a line of it, so
  a view always follows its part.
- A sheet has a name, a paper, a scale, the texts of its title block and
  its views. The paper is A4 to A0, ANSI A to E, or a width and a height.
  A named paper lies upright or landscape, a typed one as its sizes say.
- Places on a sheet are millimeters of paper from its lower left corner, X
  to the right and Y up, also when lengths are written in inches.
- A scale is two whole numbers above zero, paper to model: `1:2` draws at
  half size.
- An empty title is the name of the document, any other empty text stays
  blank.

### Views

- A view shows a model, the primary data of a Part or Assembly document,
  from the front, back, top, bottom, left, right or the Iso corner
  between front, right and top. Z is up and the front faces -Y, as on the
  view cube. It stores the place of its middle on the sheet, and the exploded
  view it shows as `explosion`, which is left out for none. Setting another
  source ends it.
- The middle of a view is the middle of the box around its visible lines, as
  they lie on the paper, trails too. Hidden lines don't count, so showing them moves
  nothing, and neither do the edges between smooth faces, which never reach
  past the others. The gap to a side view lies between two such boxes.
- Or it shows a side of another view of its sheet: left, right, above or
  below. The view on the right shows what someone standing right of the first
  view sees, whatever that view shows. It stores the gap between the two in
  millimeters of paper, and no place. The sheet can show a smaller gap than the
  stored one ("Side views").
- An Iso view has no side views. Adding one to it does nothing, nor does
  turning a view that has sides to Iso.
- The projection angle says where a side view lies. In third angle the right
  side lies on the right and the one above lies above, in first angle each
  lies across. The angle is one setting of the drawing, so changing it
  changes no view.
- A view without a scale of its own takes that of the view it is a side of,
  then that of its sheet.
- Each view says whether it draws hidden lines and the edges between faces
  that run into each other smoothly. Both start off.

### Changes

`DrawingTransaction` sets the angle or the unit, and adds, edits and removes
sheets and views. An edit sets one field, so two people who edit different
fields of one view both keep what they set, and of two edits of one field the
later one counts.

- Removing a view removes its sides and theirs. Removing a sheet removes its
  views.
- Adding a sheet or a view under an id the drawing holds does nothing, nor
  does adding a side of a view its sheet does not hold. So a side added while
  someone else deleted its view goes with it.
- A change to a missing sheet or view does nothing, nor does a place for a
  side view, an exploded view for one, a gap for a view of a model or a paper without a size.
- No number is written unless it is finite, which `Finite` makes sure of.

A drawing names the models of its views as its references
(`project::DataReferences`), so deleting a part can name the drawings that
show it.

    {"AddSheet":{"id":"S1","name":"Sheet 1","paper":"A4","landscape":false,"scale":{"paper":1,"model":2},"title":{"title":"","number":"","author":"","date":"","material":""},"views":[]}}
    {"EditSheet":{"id":"S1","change":{"SetTitle":{"field":"Number","text":"BR-01"}}}}
    {"AddView":{"sheet":"S1","view":{"id":"V1","shows":{"Model":{"source":"E1","direction":"Front","at":[70.5,180.0]}},"scale":null,"hidden":false,"smooth":false}}}
    {"AddView":{"sheet":"S1","view":{"id":"V2","shows":{"Side":{"of":"V1","side":"Right","gap":20.0}},"scale":null,"hidden":false,"smooth":false}}}
    {"EditView":{"id":"V1","change":{"SetPlace":[90.25,140.0]}}}
    {"EditView":{"id":"V1","change":{"SetExplosion":"X1"}}}
    {"RemoveView":"V1"}

The log of `crates/cadara/tests/every_change.rs` holds every kind of change as
it is stored, and the baseline project `drawing` holds drawings the app made
(`saved-format.md` section 11). A build without the Drawing module refuses a
project with a drawing, and opens every other one.

## Not built yet

- More than one sheet, and renaming one.
- Lengths in inches. The title block always says mm.

Some of the approved form of the data waits for what uses it, each added
later without a migration:

- Dimensions and notes, as version 3 of the module.
- A view from any direction, `Direction::Free`.
- The parts a view of an Assembly leaves out, `left_out`.
- The user data, which sheet is open with its pan and zoom, and the session
  data, the draft of an open dialog.
