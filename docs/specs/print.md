# Print

Scope: the Print dialog of a Part and an Assembly, which lays the parts flat
on the plate of a 3D printer and hands them to a slicer. How its file is
made, stopped and announced is `export.md`, "While an export runs". Laying
and arranging is `crates/model-io/src/print.rs`, the dialog
`crates/workspace-kit/src/export/print.rs`.

## What the user does

1. `Print` stands beside `Export`: in the toolbar's Document group, in the
   document menu on every size and in the tool gallery. The tool search
   finds it by "3d print", "printer", "slicer", "3mf" and "plate". It is
   greyed while there is no body ("Make a body first", in an Assembly
   "Insert a part first" or "Model a placed part first").
2. The dialog shows the plate with the picked parts on it, each already on
   a flat side. A click or tap on a face puts that face down instead.
3. `Open in slicer` makes a 3MF file and opens it in the slicer. In a
   browser the button is `Download 3MF`.

Nothing in the document changes. The parts turn only in the dialog's
picture and in the file, the view behind it stays as it was, and Undo has
nothing to take back. The dialog has no Accept, as there is nothing to
accept.

It is placed, closed and answers Undo, Redo, Esc and an open step like
Export (`export.md`, "The dialog and its notices"). One of the two shows at
a time.

## The parts

- With more than one part the dialog has the `Parts` field of Export, with
  the same rules for which start picked ("Choosing parts" there). Clicks in
  the view and the Parts panel add and remove parts there too. What the file
  will lack because a part fails or the model is rolled back is said over it
  as in Export.
- Every body lies on its own and is one object in the file. A placed part
  with three bodies, or a placed sub-assembly, comes out as its bodies side
  by side: printed as placed they would fuse where they touch.
- A placed part prints with the overrides of its placement.
- While a changed model builds, the last parts stay in the picture and the
  button is greyed: "The model is still building." The picture keeps where
  it is seen from when the new ones take their place.
- A body the kernel can't mesh is left out and the others print. The dialog
  says "Lid can't be meshed, so it is left out of the print." and, when no
  picked one is left, "None of the picked parts can be printed." Only
  picked parts are looked at.

## Which side goes down

- A side can go down when it is flat and nothing of the part lies past it.
  Several faces at one height that look the same way are one side, like the
  feet of a table.
- The part starts on the largest side it can stand on: its center of mass
  lies over the area the side spans, the feet of a table with the space
  between them. Of sides equal within 0.1 % it takes the one that turns the
  part least, so a cube stays as it is, then the one at the back, so the
  front looks up.
- A part without such a side, like a ball, keeps the way the document has it
  and touches the plate at its lowest point. The dialog says "Ball has no
  flat side to stand on."
- A click on a flat face turns it to the plate, whatever its size. When the
  part would tip over it says "Arm may tip over on this side.", when
  something of the part lies past the face "Something on Arm reaches past
  this face, so the face does not touch the plate." Both are warnings, a
  slicer can add supports. A click on a curved face says "Click a flat face
  to put it down." and changes nothing.
- A choice lasts while the dialog is open, also while the part is not picked,
  and ends when an Undo or Redo changes the shape of that body.
  `Lay flat` takes every choice back and shows while there is one.
- A part also turns around the vertical so that its footprint lies along the
  plate, when that makes the box around it more than 1 % smaller. A long
  part in a slanted place of an Assembly so lies straight.

## The plate

- The parts lie in rows with 5 mm between them, the deepest first, and the
  group lies in the middle of the plate. A part that only fits turned by 90
  degrees is turned.
- The picture draws the plate with a line every 10 mm. Dragging turns it,
  the wheel or two fingers zoom. It starts framed on the parts, and zooms
  out to the whole plate. Parts past the printer's size draw red.
  While it turns or zooms it draws coarser, so it follows the pointer.
- Whatever is too large is said and never refused, since a slicer can scale,
  cut or move it:
  - "Frame is 260 mm wide, your printer takes 220 mm." (also "deep" and
    "tall", the first that is too much)
  - "These parts need more room than one plate has. Pick fewer, or move
    them in your slicer."
- `Printer` has `Width`, `Depth` and `Height` in mm, 220, 220 and 250 to
  start with. `Common sizes` lists sizes with printers that have them:

  | Size in mm | Printers |
  |---|---|
  | 180 x 180 x 180 | Bambu Lab A1 mini |
  | 220 x 220 x 250 | Creality Ender-3 V3 |
  | 250 x 210 x 220 | Prusa MK4 |
  | 250 x 220 x 270 | Prusa CORE One |
  | 256 x 256 x 256 | Bambu Lab A1, P1, X1 |
  | 300 x 300 x 300 | Creality K1 Max |

- A size takes 10 to 2000 mm. Anything else outlines its field in red, and
  leaving the field brings the last size back.

## Opening the slicer (desktop)

- The file is named as an export of the same parts would be and goes into
  the folder `prints` of the project's folder, replacing the one of the last
  print of that name. The user is not asked for a place: a slicer takes the
  file at once, and a G-code file it saves beside it lies with the project.
- When the project's folder takes no files, the file goes into a folder of
  its own among the system's temporary ones, and the notice ends in "The
  project's folder takes no files, so it lies in the system's temporary
  folder." When the last print can't be replaced, as Windows refuses while
  a program has it open, the dialog says "Lamp.3mf could not be written:"
  with the reason, and "Close it in your slicer if it is open there, or use
  Export to save it elsewhere."
- It opens in the program the system opens 3MF files with. The dialog's
  `Slicer` row says "The system's program" and has `Choose…`, which asks for
  a program. A chosen one is named there and has `Forget`, which goes back
  to the system's.
- The notice at the end says "Opened Lamp.3mf in PrusaSlicer." or, in the
  system's program, "Opened Lamp.3mf in your slicer."
- When the system has no program for 3MF files, the dialog stays and says
  "No program for 3MF files was found. Choose your slicer in the Print
  dialog." and where the file is. It says so only after it tried to open the
  file, since not every program is registered. When a program does not
  start, or ends at once with an error, it says so with the program's name
  and where the file is. On Windows only a chosen slicer can be seen to
  fail, the system tells nothing of its own program.
- On Linux slicers register one of three names for 3MF files. When the file
  itself would open in an archive program or a browser, a slicer registered
  under another name gets it. Without one the dialog says that no program
  was found before it makes a file.
- CADara does not wait for the slicer and closing CADara leaves it open.
  Once the slicer has the file, closing CADara asks nothing.

In a browser nothing can open a program. The line above the footer says
"Downloads Lamp.3mf. Open it in your slicer.", and the notice "Downloading
Lamp.3mf. Open it in your slicer."

## The file

- 3MF, in millimeters as the file says, one object per body with its name.
  Two bodies of one name keep it. Refinement is Medium, as Export starts
  with. No colors.
- Its origin is the front left corner of the plate, as 3MF asks, and the
  parts stand on height 0.
- It is made from the shapes, not from the picture's triangles, and holds
  the document as it was when the button was pressed.

## What is saved

- Nothing in a project.
- The printer's size and the slicer are settings of the user, in
  `.library/state.json` of the projects folder (`print`). A Part, an
  Assembly and every project use the same. When a size typed last can't be
  kept, `Cancel` and Esc first say why and then close.

## Decisions

- **The preview is in the dialog, not in the view.** The view keeps showing
  the document where it is, which is what "the model never moves" means to
  someone who looks. Its selection, camera, sections and hidden parts are
  untouched, so there is nothing to put back. On a phone the picture stays
  beside the choices, where the sheet would cover the view.
- **A side counts by its area, a stand by what it spans.** The largest area
  sticks best and prints without supports. Whether it stands depends on
  where its outermost points are.
- **Every body is one object.** The program that slices can then move, drop
  or repeat each.
- **The folder `prints` rather than a temporary one.** Slicers offer the
  folder of the opened file for the G-code, and some run in a sandbox that
  sees no temporary folder of the system.
- **5 mm between parts.** Room for a brim on both without parts drifting
  over the plate. A slicer's own arrange can pack tighter.
