# 3D print

Scope: the `3D print` dialog of a Part and an Assembly, called Print here,
which lays the parts flat on the plate of a 3D printer and hands them to a
slicer. How its file is
made, stopped and announced is `export.md`, "While an export runs". Laying
and arranging is `crates/model-io/src/print.rs`, the dialog
`crates/workspace-kit/src/export/print.rs`, which bodies stay together
`crates/model-io/src/interlock.rs`.

## What the user does

1. `3D print` stands beside `Export`: in the toolbar's Document group, in
   the document menu on every size and in the tool gallery. The tool search
   also finds it by "printer", "slicer", "3mf" and "plate". Its tip says how
   the two differ: "Lays parts flat for a 3D printer and hands them to your
   slicer. Export saves files as modeled.", in a browser "downloads them for
   your slicer". It is greyed while there is no
   body ("Make a body first", in an Assembly "Insert a part first" or "Model
   a placed part first"), which its tip says then. If every body is hidden
   inside placed assemblies, the tip says "Show a part inside a placed assembly first".
2. The dialog starts with what it does, "Lays parts flat on the plate of
   your 3D printer.", and shows the plate with the picked parts on it, each
   already on a flat side. A click or tap on a face puts that face down
   instead.
3. `Open in slicer` makes a 3MF file and opens it in the slicer. In a
   browser the button is `Download 3MF`.

Nothing in the document changes. The parts turn only in the dialog's
picture and in the file, the view behind it stays as it was, and Undo has
nothing to take back. The dialog has no Accept, as there is nothing to
accept.

It is placed, closed and answers Undo, Redo, Esc and an open step like
Export (`export.md`, "The dialog and its notices"). One of the two shows at
a time.

Its rows are Export's: the label left and the value right, and only the
ones that apply. Under the picture come

| Row | Values | Shows |
|---|---|---|
| `Printer` | a list of common sizes, each with printers that have it, and `Custom size` | always |
| `Width`, `Depth`, `Height` | the printer's size in mm | with `Custom size` |
| `Slicer` | a list of `System default`, the chosen program and `Choose…` | on the desktop |

The line over the footer says what the button does with these choices
("Opens Lamp.3mf in PrusaSlicer.").

## The parts

- With more than one part the dialog has the `Parts` field of Export, with
  the same rules for which start picked ("Choosing parts" there). Clicks in
  the view and the Parts panel add and remove parts there too. What the file
  will lack or have wrong because a step, a part, a joint or a pattern fails, a
  step warns, an imported file was damaged or the model is rolled back is said
  over it as in Export.
- Every body lies on its own and is one object in the file, except the ones
  under "Bodies that stay together". A placed part with three bodies, or a
  placed sub-assembly, comes out as its bodies side by side: printed as
  placed they would fuse where they touch.
- A placed part prints with the overrides of its placement.
- The bodies are laid while the dialog already shows, on the web too, and the
  window goes on drawing.
- While a changed model builds, the last parts stay in the picture and the
  button is greyed: "The model is still building." The picture keeps where
  it is seen from when the new ones take their place.
- A body the kernel can't mesh is left out and the others print. The dialog
  says "Lid can't be meshed, so it is left out of the print." and, when no
  picked one is left, "None of the picked parts can be printed." Only
  picked parts are looked at.

## Bodies that stay together

- Bodies of one part that no straight pull takes apart are one piece: a hinge
  with its captive pin, a ball in its socket, a chain. The piece is laid
  down, turned and moved as a whole. Any of its faces can go down, and the
  last one clicked counts for all of it.
- A box and its lid, a bolt in a hole, a hinge whose pin slides out and a
  frame of legs and rails come apart and lie side by side, also when several
  bodies have to leave together.
- A line under the picture names each piece ("Kept together: Pin, Leaf") with
  `Lay apart` beside it, which lays its bodies side by side. The line then
  says "Laid apart: Pin, Leaf" and has `Keep together`. With more than three
  pieces one line speaks for all ("Kept together: 12 pieces").
- The choice belongs to the bodies: it lasts while the dialog is open, also
  while one of them is not picked. The last choice made for any body of a piece
  counts for all of it, so a body picked later changes nothing. A body whose
  shape an Undo or Redo changes loses its choice.
- A lid with `Snap fit` (`lid.md`) and its box lie side by side. The step that
  made both tells which faces lock them together, also in a placed part, and only
  those are left out of the look. So a box and its lid with a hinge printed in
  place between them stay one piece.
- `Lay apart` is the way out where the shape can't tell what was meant:
  - A lid that snaps in lies closed on its box when other steps modeled its
    snap, like any part held for good. So does a pattern's copy of a box with
    its snap lid.
  - A button or a bolt put in from the inside takes two moves to come out, so
    it counts as held.
  - Bodies modeled into each other are one piece, since nothing comes out of
    what it is inside of.
- A screw and its nut lie apart, although no pull takes them out of each
  other. Two bodies that hold each other where one of them has a face that is
  neither flat nor round, like the flank of a thread, may turn out of each
  other, so they are not taken for one piece. What holds other bodies of the
  same part stays together.
- Only picked bodies count. Without the pin of a hinge its leaves may
  come apart.
- Bodies of different placed parts never stay together.
- When it would take too long to tell, the pieces found by then stay, the
  other bodies lie apart, and the dialog says "Some bodies of Lamp could not
  be checked for holding each other, so they lie apart." In a Part it says
  "Some parts".
- In the file a piece is one object that holds its bodies with their names,
  as an export writes it (`export.md`, "What a 3MF keeps together"). It is
  named after its bodies, in an Assembly after the placed part.

How it is found:

- Only bodies whose boxes reach into each other are looked at. They are pulled
  along the part's own axes, the axes of the round faces where two bodies meet
  and the directions the largest flat faces there look at, 12 directions at
  most. When the bodies together have more round axes than that, every two of
  them are pulled along their own first, so a chain along an arc is one piece.
  What stays unsure then counts as not checked.
- In each direction a body is blocked by the ones over it. Bodies that block
  each other in a circle can only move as one, and everything else comes away
  from them. What is left together is looked at again in every direction,
  until none takes it apart.
- Less than 0.05 mm in the way does not block. Something in the way that is
  smaller than about a hundredth of the area two bodies share may be missed,
  so those come apart.
- A way out in any other direction is not found, so those bodies stay
  together.
- The limit is one for all bodies of a part and about 0.2 s. It counts work
  and not time, so a part prints the same everywhere.

## Which side goes down

- A side can go down when it is flat and nothing of the part lies past it.
  Several faces at one height that look the same way are one side, like the
  feet of a table.
- The part starts on the largest side it can stand on: its center of mass
  lies over the area the side spans, the feet of a table with the space
  between them. A smaller side takes its place when clearly less hangs over
  on it, so a hook does not lie on its back, where its lip would hang in the
  air, and a cup stands with its opening up.
  - Hanging over is what looks down more than about 45 degrees and does not
    touch the plate. It is measured on the triangles the view shows. Free
    faces do not count, neither flat nor round, cone or ring. The flanks of a
    printable thread are such faces, so a nut lies flat with its thread
    upright, but a loft or a sweep may hang over unseen.
  - The smaller side has to save at least 3 % of the part's surface from
    hanging over. The lip of a hook is about 4 %, the lower half of the
    rounded edges of a flat box about 2 %, which is not worth a turn.
  - On the smaller side the part is at most twice as tall as its footprint is
    wide where that is narrowest. A plate with pockets in both sides and a
    shaft with a flat so stay lying, since on an edge or an end they are
    easily knocked over and break between the layers.
  - The smaller side has at least a tenth of the area of the largest.
  - Of several smaller sides the one that leaves the least hanging over
    counts, then the larger.
  - Of sides equal within 0.1 % it takes the one that turns the part least,
    so a cube stays as it is, then the one at the back, so the front looks
    up.
- A part without such a side, like a ball, keeps the way the document has it
  and touches the plate at its lowest point. The dialog says "Ball has no
  flat side to stand on."
- A click on a flat face turns it to the plate, whatever its size. When the
  part would tip over it says "Arm may tip over on this side.", when
  something of the part lies past the face "Something on Arm reaches past
  this face, so the face does not touch the plate." Both are warnings, a
  slicer can add supports. The line under the picture says "Click a face to
  lay the part on it", after a click on a curved face, which changes nothing,
  "Click a flat face to lay the part on it".
- A choice lasts while the dialog is open, also while the part is not picked,
  and ends when an Undo or Redo changes the shape of that body.
  `Lay flat` at the end of that line takes every choice back and shows
  while there is one. The line is as tall without it, so the rows and buttons
  below stay where they are.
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
- `Printer` starts with 220 x 220 x 250 mm and lists these sizes, each with
  printers that have it:

  | Size in mm | Printers |
  |---|---|
  | 180 x 180 x 180 | Bambu Lab A1 mini |
  | 220 x 220 x 250 | Creality Ender-3 V3 |
  | 250 x 210 x 220 | Prusa MK4 |
  | 250 x 220 x 270 | Prusa CORE One |
  | 256 x 256 x 256 | Bambu Lab A1, P1, X1 |
  | 300 x 300 x 300 | Creality K1 Max |

- `Custom size` at the end of the list shows `Width`, `Depth` and `Height`
  with the size the printer has. A size that is none of the list opens with
  them.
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
  folder." The Flatpak takes its folder of `XDG_RUNTIME_DIR` instead, since
  no program of the system sees the temporary ones of its sandbox. When the last print can't be replaced, as Windows refuses while
  a program has it open, the dialog says "Lamp.3mf could not be written:"
  with the reason, and "Close it in your slicer if it is open there, or use
  Export to save it elsewhere."
- It opens in the program the system opens 3MF files with, `System default`
  in the list of `Slicer`. `Choose…` there asks for another one, which the
  row then names. The list keeps a chosen program until the dialog closes
  with `System default` picked, so trying the other costs nothing. The arrow
  keys go through the programs and never press `Choose…`.
- The notice at the end says "Opened Lamp.3mf in PrusaSlicer." or, in the
  system's program, "Opened Lamp.3mf in your slicer."
- When the system has no program for 3MF files, the dialog stays and says
  "No program for 3MF files was found. A slicer gets the parts ready for your
  3D printer. Install one, then choose it under Slicer." and where the file
  is. It says so only after it tried to open the
  file, since not every program is registered. When a program does not
  start, or ends at once with an error, it says so with the program's name
  and where the file is. On Windows only a chosen slicer can be seen to
  fail, the system tells nothing of its own program.
- The Flatpak has no list `Slicer`, since its sandbox can start no program
  of the system. The desktop opens the file and asks for a program the
  first time.
- On Linux slicers register one of three names for 3MF files. When the file
  itself would open in an archive program or a browser, a slicer registered
  under another name gets it. Without one the dialog says that no program
  was found before it makes a file.
- Hinagata does not wait for the slicer and closing Hinagata leaves it open.
  Once the slicer has the file, closing Hinagata asks nothing.

In a browser nothing can open a program. The line above the footer says
"Downloads Lamp.3mf. Open it in your slicer.", and the notice "Downloading
Lamp.3mf. Open it in your slicer."

## The file

- 3MF, in millimeters as the file says, one object per body with its name,
  or per piece of bodies that stay together.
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
  Assembly and every project use the same, and the settings of the app show
  them too (`settings.md`). When a size typed last can't be
  kept, `Cancel` and Esc first say why and then close.

## Decisions

- **The preview is in the dialog, not in the view.** The view keeps showing
  the document where it is, which is what "the model never moves" means to
  someone who looks. Its selection, camera, sections and hidden parts are
  untouched, so there is nothing to put back. On a phone the picture stays
  beside the choices, where the sheet would cover the view.
- **A side counts by its area unless much hangs over on it.** The largest
  area sticks best and keeps a long part lying, and a little support is
  better than a part on its edge. A lip in the air is different, and a
  beginner trusts the first picture. Whether a part stands depends on where
  its outermost points are.
- **Every body is one object unless others hold it.** The program that slices
  can then move, drop or repeat each. Bodies that hold each other can't be
  put together after printing, so laid apart they are worth nothing.
- **A snap lid lies closed until `Lay apart`, unless the Lid step made it.**
  A bead modeled by hand lies under the ridge of the box as a captive pin lies
  under its head, so the shape can't tell the two apart. The faces of a Lid
  step's snap have names that do. Bodies wrongly laid apart are found out after
  hours of printing, a closed box is seen in the picture.
- **Print pulls, Export only compares boxes.** Export keeps every body where
  it is, so joining a box and its lid costs a click in the slicer. Print
  would leave the lid on the box, printed closed.
- **The folder `prints` rather than a temporary one.** Slicers offer the
  folder of the opened file for the G-code, and some run in a sandbox that
  sees no temporary folder of the system.
- **5 mm between parts.** Room for a brim on both without parts drifting
  over the plate. A slicer's own arrange can pack tighter.
