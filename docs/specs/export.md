# Export

Scope: exporting a Part or an Assembly as STEP, STL, 3MF or OBJ, and a flat
face or a sketch as DXF, from the
document's Export dialog (`crates/workspace-kit/src/export.rs`). Where Export sits
on each screen size is in `ux-core.md` section 5, the `.cadara` project
export in `attachments-and-step-import.md`. Laying parts flat for a 3D
printer and opening them in a slicer is Print, `print.md`.

## The dialog and its notices

- The web exports STEP, STL, 3MF, OBJ and DXF like the desktop, and the
  dialog opens on STEP.
- The shell places it like every workspace dialog (`ux-core.md` section
  5): floating beside the panels on Wide and Medium, else a bottom sheet in
  portrait and a side sheet in landscape. Opening it closes the drawer, and
  Esc closes it first.
- It takes the place of an open step (in a Part), Section or Measure
  dialog, which shows again as it was when Export closes.
- While the dialog is open only Undo and Redo take presses outside it, in
  the header or floating on Phone, and of the keys only theirs act on the
  document, so Enter or H never edits or hides the selection behind it.
  The dialog follows the model: a part an Undo removes leaves its list, and
  an Undo that leaves no body to export, shown or hidden, closes it, unless
  it was opened with a sketch to write as DXF.
- Closing the system's file or folder picker without a choice leaves the
  dialog open with every choice as it was. So does an export that made no
  file: the line above the footer says why in red ("Export failed. Writing
  the file failed: …") until a choice changes or the next export.
- A notice at the bottom names what an export made ("Exported
  Untitled 1.stl", "Downloading Untitled 1.stl" on the web) and takes the
  place of an error banner.
- In History an export writes the shown point's model. Every file, also
  each of `One file per part` and the zip, has the point's date and time
  after its name ("Bracket 2026-12-16 10-38.step"), at `Present` the name
  alone (`history.md`).
- Both show only on the tab that made them, except for an export that left
  its dialog (below). Errors of the project (a failed autosave) show on
  every page. A tab's error ends with its next
  notice or its closing, a failed autosave's once a write succeeds.
- A model not built yet is refused ("The model is still building. Export
  again once it shows.", `background-rebuild.md`).

## While an export runs

- The files are made on a thread of their own, on the web in a worker of
  their own, so the window keeps drawing. The worker is not the one that
  builds models, so a rebuild on the web doesn't wait for the export either.
- The dialog stays for the first half second, so a short export ends in it
  as if it took no time, and one that fails early, like onto a read only
  file, says so there with every choice kept. Cancel and Esc stop the export
  and give the dialog back.
- An export that takes longer than half a second closes the dialog and goes
  on in a notice at the bottom, which names what it makes, how far it is
  and for how long, with `Stop` ("Exporting Lamp.stl, body 2 of 3, 12 s",
  "Exporting 3 files to Prints, file 2 of 3, 12 s"). A file name the window
  has no room for is cut in the middle and keeps its ending, so `Stop`
  always has its place. A STEP file counts no bodies, since the kernel
  writes it in one go, and neither does the web. Several STEP files count
  the files. The dialog only stays longer while a slow folder is looked
  through for files of the same names, since it may have to ask about them.
- The page is free again then: the user edits, switches tabs and closes
  them, and the export goes on. The notice shows on every tab and on the
  Projects page, and there it says how the export ended ("Exported
  Lamp.stl"). When it made no file the red banner says why until it is
  closed ("Export failed. Writing the file failed: …"). The dialog does not
  come back for that, since it would cover other work.
- The files hold the model as it was when Export was pressed, whatever is
  edited, undone or deleted meanwhile.
- `Stop` ends the export and says "The export of Lamp.stl stopped. No file
  was written." ("Nothing was downloaded." on the web). On the desktop the
  body being meshed or the STEP file being written ends in the background,
  since the kernel can't be interrupted, and what it made is dropped. Once
  the files take their places Stop comes too late, and the export ends. On
  the web the worker ends at once.
- One export runs at a time in the whole app, since each can take as much
  memory as the model. Until it ended Export is greyed in every dialog, and
  the line above it says "Lamp.stl is still being exported. Export again
  once it is done." ("3 files are still being exported to Prints. Export
  again once they are done."). An export that found files of its names and
  waits for an answer in a tab not on screen holds up no other. The choices
  still take presses. While that dialog is open Stop of the notice is
  greyed, since nothing beside the dialog takes a press.
- Closing the window or quitting while an export runs asks first: "Lamp.stl
  is still being exported. Closing CADara now stops the export. It writes
  no file, and a file it would replace stays as it is." `Keep open` and Esc
  go back, `Close now` and Enter close, and so does closing the window a
  second time. Once the files take their places, which only takes long for
  a file written in place on a slow disk (below), it says "Lamp.stl is
  being written right now. Closing CADara before it is done can leave it
  incomplete." The page behind the question takes no key and no press. The
  question goes away when the export ends. A logout or shutdown on macOS
  ends the app without asking. What the browser does is in `web.md`.
- An export goes on when its tab closes, its project is deleted, History
  ends or editing in place ends, also when that happens in its first half
  second. Only one whose folder is still being looked through stops then,
  since nobody is left to ask.
- On the desktop a file is written under a temporary name in the folder of
  its place and takes the place once it is whole. So an export that fails
  or is stopped leaves no part of a file, and a file it would have replaced
  stays as it was, also when the disk or network drive only says at the end
  that it is full. A replaced file keeps its permissions where the disk has
  them, a read only one is refused, and a link keeps pointing to the file,
  which is the one replaced or, when it is gone, made.
- A file in a folder that takes no new files is written into directly, and so
  is a pipe or a device. Such a file can end up incomplete when writing it
  fails.
- An app that is killed or crashes while it writes can leave its temporary
  file, `.cadara-export-` and numbers, beside the place. Nothing removes it
  later.
- Where a browser starts no worker the page makes the files itself and
  stands still until the download starts. A DXF file the page always makes
  itself, since that takes no time once the dialog shows its outline.

## Choosing parts

- With more than one part the dialog lists them by the names the Parts
  panel shows, each with a checkbox, and the export writes the checked
  ones. An Assembly lists its instances, a placed sub-assembly as one, and
  leaves out those without a body. A document with one part shows no list
  and no `Save as`, and exports that part also while it is hidden.
- The parts selected before the dialog opened start checked: every part
  whose row shows selected, also through a face or edge picked in the view.
  With nothing selected the shown parts start checked. Picks of an open
  step or of Measure select no part for an export.
- `Export…` in the menu of a Parts row opens the dialog with only that part
  checked, the short way to one part.
- A hidden part is in the list, marked "hidden" and unchecked unless it is
  selected. Checking it exports it and leaves it hidden in the view. With
  every part hidden the dialog opens with none checked.
- `All` and `None` check and uncheck every part, and the caption counts
  ("Parts, 2 of 3"). With no part checked Export is greyed and the line
  above it says "Check at least one part to export."
- Resting the pointer on a row highlights the part in the view like its row
  in the Parts panel, which tells parts of one name apart, in a Part not
  while a step is open. An Assembly outlines the instance.
- A floating dialog shows up to ten rows, fewer in a low window, and
  scrolls the rest. In a window too low for three of them it scrolls all
  its inputs. A sheet scrolls as a whole and opens at its full height, with
  `Save as` above the list, so it is in reach with 60 instances on a phone.
- The line saying what Export writes stays in view over the footer at every
  size.

## One file or one file per part

- `Save as` offers `One file`, which it opens on, and `One file per part`,
  for every format. A line above the footer says what Export writes with
  the current choices: "Writes Lamp.stl, its 3 parts in one mesh.", "Writes
  Lamp.step with 3 separate parts.", "Writes 3 files into a folder, such as
  Base.stl."
- One STL file holds the triangles of every checked part and nothing that
  tells them apart. STEP, 3MF and OBJ keep the parts apart and named in one
  file, so one file is enough for most programs there, and a file per part
  is for those that open one part at a time. Which parts a slicer moves
  together is under "What a 3MF keeps together".
- One file is named after the document, after the part when it holds one of
  several. In `One file per part` with one part checked the export is that
  one file. A STEP file of one instance out of several is named after it
  inside too, not after the Assembly.
- Each file of `One file per part` is named after its part. A character a
  file system refuses (`/ \ : * ? " < > |`) becomes `_`, a name Windows
  keeps for a device gets a `_` in front, a name past 180 bytes is cut, and
  a second part of one name is numbered ("Lid.stl", "Lid (2).stl") in the
  order of the list. Names count as one when some file system takes them for
  one file: in other capitals ("Straße" and "STRASSE" too), or with an
  accent encoded in another way.
- Every file keeps its part where the document has it, an instance where the
  Assembly places it, so the files opened together line up.

On the desktop:

- Export asks once for a folder and writes every file into it. The notice
  names up to three ("Exported Base.stl, Arm.stl and Lid.stl to Prints"),
  past that two and how many more ("Exported Base.stl, Arm.stl and 58 more
  files to Prints").
- When the folder has files of these names nothing is written yet: the
  dialog says which ("The folder Prints already has Base.stl. Replace
  it?") and its footer offers `Back` and `Replace`. `Back`, Esc and any
  changed choice go back to Export, which asks for a folder again. A link
  counts as a file, also when what it points to is gone. The folder's other
  files are never touched: when one of these names turns up while the export
  is made, that file stays and the part gets the next free number.
- Every file is made and written under a temporary name before the first
  takes its place, and what is there is replaced as a single file is. A part
  that can't be meshed or a file that may not be written, which the error
  names, a full disk or Cancel leaves the folder as it was. When a file can't take
  its place after others did, such as one another program holds open, the
  error says how many were written and which one stopped it ("Only 2 of 3
  files were written, Lid.stl could not be: …").

On the web:

- The files come as one zip named after the document ("Downloading Lamp.zip
  with 3 STL files"). A page starting several downloads makes the browser
  ask for permission, some keep only the first without a word, and phones
  open a zip in their file app.

## What a 3MF keeps together

A slicer drops each object of a 3MF onto the plate and may arrange them, so
a pin in an object of its own falls out of its hinge.

- The bodies of one Part whose boxes reach into each other are one object
  that holds each body with its name, like a hinge and its pin. The others
  are objects of their own. Three bodies where only neighbours reach into
  each other are one object.
- The boxes are those of the Part's own axes, so an instance keeps the same
  bodies together wherever an Assembly places it. Boxes that only touch, or
  overlap by up to 0.01 mm, stay apart.
- Only checked bodies count. In a Part a body that is not checked joins
  nothing and is not in the file.
- Bodies of different instances are never joined, also when the instances
  overlap. An Assembly places parts that are printed one by one, and every
  part of a mechanism would otherwise be one lump.
- An object with every exported body of a Part is named after the document
  or the instance. An object with some of them is named after its bodies
  ("Pin, Leaf", past four "Pin, Leaf, Lid and 2 more"), in an Assembly with
  the instance in front ("Hinge 2, Pin").
- `One file per part` writes each part of the list into its own file. In a
  Part these are its bodies, so nothing is joined there.

What slicers make of it, read from their sources and not tried:

- PrusaSlicer 3.0 beta, OrcaSlicer and Bambu Studio show one object with
  parts, Cura a group. OrcaSlicer and Bambu Studio may number the parts
  instead of naming them.
- PrusaSlicer 2.9 splits the object into one per body, as if nothing was
  joined. The bodies keep their names and the object's name is lost. Where
  they overlap, 2.9.6 and later ask whether to load the file as a single
  object with several parts. `Yes` keeps the bodies in place, but joins
  everything in the file.

**Why boxes, and why joining too much is fine.** A box and its lid modeled
in place overlap by their boxes too, although they could be printed apart.
Splitting an object into its parts is one command in a slicer and the user
sees the need for it. Bodies wrongly taken apart have lost where they
belong, and nothing in the slicer brings that back.

## OBJ

- OBJ is for renderers, game engines and the slicers that take it. Each body
  is one object (`o`), its triangles sharing the vertices they have in
  common, so a closed body reads as a closed mesh. It writes no materials.
- Every corner has the normal of its surface (`vn`), so a cylinder shades
  smooth and the edges between faces stay sharp in a program that reads
  normals, whatever the Refinement.
- The file can't say its unit or which way is up. The dialog does while OBJ
  is chosen: "OBJ has no unit. The numbers are millimeters, with Z up." A
  comment on the file's first line says the same.
- Z is up, as in the other formats. Programs disagree here: slicers read a
  mesh with Z up, while Blender's OBJ import and game engines such as Unity
  and Godot expect Y up. With Z up an OBJ lines up with an STL or 3MF of the
  same model and stands on the print bed. In Blender, set Up to Z and
  Forward to Y in the import dialog, else the model lies on its back.
- Some programs end an object's name at the first space and read "Part 1"
  and "Part 2" as one object "Part". So `_` takes the place of a space, and
  of `#` and `\`, which mean something else in the format ("Bolt #4" becomes
  "Bolt__4"). A second object of one name is numbered ("Lid", "Lid_2").

## DXF

A DXF file holds flat outlines at full size, for a laser cutter, a router or
another CAD tool. CADara writes these files and does not read them.

What it writes is what was selected before the dialog opened:

- One flat face, or one sketch by its row in the Design tree or by its
  regions, curves or points in the view. In an Assembly one flat face of a
  placed part.
- With DXF chosen the dialog lists no parts and has no `Save as` and no
  Refinement. It shows the face with its size and holes ("120 x 80 mm, 4
  holes") or the sketch with its name and size, then its notes, and says
  "Writes Plate.dxf in millimeters at full size."
- Without a face or sketch the format can still be chosen. Export is greyed
  and the line above it says what to do: "Select a flat face or a sketch,
  then open Export again." A curved face and a selection of several say so
  in the same place. In an Assembly it says "Click a part, then a flat face
  of it, and open Export again.", since the first click selects the part.
- `Export DXF` in the suggestion bar of a flat face or a sketch
  (`ux-core.md` section 3.2) and `Export DXF…` in the menu of a sketch's row
  open the dialog on it.
- A Part without a body can export a selected sketch: the dialog then opens
  on DXF, and the other formats say "Make a body first to export it as STL."
- Picks of an open step or of Measure count as no selection.
- While the model builds, as after an Undo, Export is greyed and the line
  above it says "The model is still building." It shows the newest outline
  once the build lands and never writes an older one.
- A suppressed sketch says "This sketch is suppressed. Unsuppress it to
  export it."
- The file is named after the document, after the part when the document has
  several, after the instance in an Assembly, and after the document and the
  sketch for a sketch ("Lamp Sketch 1.dxf").

What the file holds:

- Lines, circles and arcs as such, one after another around each closed
  outline. Any other curve, like an ellipse or a spline, becomes short lines
  at most 0.01 mm off, and a note counts them ("1 curve is written as short
  lines, at most 0.01 mm off."). There is no choice for it.
- DXF R2000, the oldest version that says its unit, which is always
  millimeters.
- A face as seen from outside the part, with up where the part has it. The
  file's origin is the part's, moved straight onto the face, so an edit
  elsewhere in the part doesn't move the outline. A face of a placed part is
  written as its own part has it, however the Assembly turns it, so both
  files are the same.
- A sketch in its own coordinates, without construction geometry. A curve
  drawn twice is written once. Two lines that lie on each other only in part
  are both written, so a machine runs along that stretch twice.
- Open curves of a sketch are written too, with a warning ("1 line or outline
  is open. It is cut as drawn.").
- Projected model edges of a sketch are written like drawn curves, since they
  bound its regions. A note counts them ("2 projected edges are in the
  file."), as a click on a model edge projects it (`sketch.md` section 7).

A face is read as one side of a sheet. Flat faces at the same height that share
an edge with it belong to that side too, as in many STEP files. The flat faces
behind it say what goes through (`crates/model-io/src/flat.rs`):

| On the face | In the file | Note |
|---|---|---|
| Its outline | Layer `CUT` | |
| A hole through to the other side | Layer `CUT` | |
| A countersink, counterbore or chamfer on either side of a hole or on both | Layer `CUT`, its narrowest size | "1 hole is wider in places. The file has the narrowest size." |
| A pocket or blind hole | Layer `POCKET`, every hole in its floor on `CUT` | "1 pocket is on the layer POCKET." |
| An island in a pocket, as high as the face | Layer `POCKET` | |
| A step, a blind hole or a lower island in a pocket | Nothing | "1 pocket has more than one depth. The file has only the rim." |
| A pocket or blind hole of the other side, also a recess around a hole that is not round, like a nut trap | Nothing | "1 pocket on the other side left out." |
| A chamfered or rounded rim, also on both sides | The largest outline of the sheet | "The part is larger below this face. The file has its full outline." |
| A boss or rib on it | Nothing | "1 raised part on the face left out." |
| A hole through a boss and the sheet | Nothing | Warning: "1 hole through a raised part left out." |
| Another hole through the part that the face doesn't show, as beyond a groove | Nothing | Warning: "1 hole through the part is not in the file. Check the part before cutting." |
| A window with a flat bar in it | Layer `POCKET`, the gaps beside a bar flush with the other side on `CUT` | Warning when the bar lies between the two sides: "1 hole is not clear all the way. Check it before cutting." |
| A hole with a round bar, a key or other material in it | Layer `CUT` | The same warning |
| A step, channel, boss or flange of the other side | Nothing | "The other side is not flat. What is on it is left out." |
| A slanted hole | Its shape on this face | Warning: "1 hole does not go straight through. The file has the shape on this face." |
| Places the kernel can't look through | As above | Warning: "Some places of the part could not be checked. Check every hole before cutting." |
| Part beside the face, as past a bend | The face alone | Warning: "The part goes on past this face. Only the face is in the file." |
| Holes with no flat side behind, as in a wedge | Layer `CUT` | Warning: "No flat side lies behind this face. Check that every hole goes through." |

- A flat step in a hole is a counterbore when its edges are circles around one
  center, with any number of steps. Any other flat step is the floor of a
  pocket.
- A hole ends at the nearest flat face behind that looks the other way, unless
  that is a counterbore of the other side, which it is followed through.
- A hole is followed along its own walls only, not into a bore that meets it
  from the side, like that of a set screw. Where such a bore is wider than the
  hole and an opening would come out twice, only the narrowest is written, with
  the warning that it is not clear all the way.
- The back of the sheet is the flat face met first behind most of the face. So
  in a box, a lid or a channel the wall is the sheet, and a hole into the hollow
  goes through. A plate with a slot from its side stays as thick as it is, and a
  hole that ends in the slot stays on `CUT` with the warning that it is not
  clear all the way, as a laser would cut on through the rest of the plate.
- At the end the file is compared with the part. It is looked through from the
  face to the other side just inside and outside the outline and just inside
  every opening, at up to 128 places along each, on every edge of the part and
  at a grid of 24 by 24 points over the whole face. The warnings about
  material in a hole and beside the outline come from this, and so does the
  note about the other side. The export stays possible. Something small that no
  such point meets is not found. A small chamfer around the other side and a
  drilled pocket beyond a groove that splits the face are not said.

## Assemblies

- An Assembly exports its checked instances where they are placed, each
  instance's solids separate and sub-assemblies flattened in STL, 3MF
  and OBJ, nested in STEP.
- A placed sub-assembly exports as it shows, with every instance, since
  what its own tab hides stays in that tab.
- Exports carry the names the Parts panel shows
  (`export::assembly_product`): in STEP every body and instance is a
  product of its own named after it, the assembly, a Part with several
  bodies and the body of a one-body Part a product named after the
  document, an instance of a Part with several bodies one holding them.
  OBJ objects take the same names, spelled as OBJ above says.
