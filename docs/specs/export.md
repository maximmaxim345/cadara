# Export

Scope: exporting a Part or an Assembly as STEP, STL, 3MF or OBJ, and a flat
face, a sketch or a view as DXF, from the
document's Export dialog (`crates/workspace-kit/src/export.rs`). Where Export sits
on each screen size is in `ux-core.md` section 5, the `.hinagata` project
export in `attachments-and-step-import.md`. Laying parts flat for a 3D
printer and opening them in a slicer is `3D print`, `print.md`.

## The dialog and its notices

- The web exports STEP, STL, 3MF, OBJ and DXF like the desktop, and the
  dialog opens on the format chosen for the last export, also after a
  restart, and on STEP before any. A format a cancelled dialog chose, and
  the DXF that `Export DXF` and a model without a body open on, are not
  remembered.
- The shell places it like every workspace dialog (`ux-core.md` section
  5): floating beside the panels on Wide and Medium, else a bottom sheet in
  portrait and a side sheet in landscape. Opening it closes the drawer. A
  bottom sheet opens showing every input, so it has no `All inputs`, and
  the view moves the model clear of the dialog like beside a step's
  (`framing.md`).
- Its rows are laid out like a step's, the label left and the value right,
  all values of one width, and only the rows that apply show:

  | Row | Values | Shows |
  |---|---|---|
  | `Parts` | the picked parts | with more than one part |
  | `Format` | a list, each format with what it is for ("3MF 3D printing, keeps every part"), and below it what the chosen one is for and keeps | always |
  | `Quality` | `Low`, `Medium`, `High` | with 3MF, STL and OBJ, which are meshes |
  | `Contents` | `Selection`, `View` | with DXF and a body |
  | `Face` or `Sketch` | what DXF writes, with notes | with DXF and `Selection` |
  | `View from` | a list of the six sides | with DXF and `View` |
  | `Hidden lines` | a checkbox | with DXF and `View` |
  | `Files` | `One file`, `One per part` | with more than one picked part, not with DXF |

  An option of one format has its row right below `Format`, as `Quality`
  has, so a format added later brings a line in the list and at most a row.
- An STL file can't say its unit, so the dialog does while STL is chosen:
  "STL has no unit. The numbers are millimeters." Every format is written in
  millimeters, whatever unit the document shows, and STEP and 3MF files say
  so themselves.
- With the keyboard's ring on `Format` Up and Down take the format before or
  after it, without opening the list.
- The line over the footer says what Export writes with the current choices
  and stays in view at every size: "Writes Lamp.stl, its 3 parts in one
  mesh.", "Writes Lamp.step with 3 separate parts.", "Writes 3 files into a
  folder, such as Base.stl." The button counts them: `Export 1 file`,
  `Export 3 files`.
- Esc closes an open list, else the dialog, and a press beside
  the list closes only the list.
- It takes the place of an open step (in a Part), Section or Measure
  dialog, which shows again as it was when Export closes, with its picks.
- A file holds every step as last accepted. While a step is open in a Part
  the view shows another state, so the line over the footer says what to do:
  "Accept Shell 1 first to export it too." for a new step, "Accept Extrude 1
  first to export its changes." for a changed one, and "Accept Extrude 1
  first to see the whole model and export its changes." while the view
  hides steps after it.
- Beside the dialog the view, its `View` menu and the Parts panel stay in
  use, and Undo and Redo, in the header or floating on Phone, also as a tap
  of two fingers. The tools, the title box and the other panels, on Phone
  the document's button, are faded and take no press, and of the keys only
  those of Undo and Redo act on the document, so Enter or H never edits or
  hides the selection behind it. The suggestion bar and the handles of the
  selection hide. F still fits the view.
- The dialog follows the model: a part an Undo removes leaves its picks, and
  an Undo that leaves no body to export, shown or hidden, closes it,
  unless it was opened with a sketch to write as DXF.
- On Compact and Phone the button of the panels opens them over the dialog,
  with the rows of the Parts panel picking as beside it. That reaches a
  part inside another, which no click in the view does.
- Closing the system's file or folder picker without a choice leaves the
  dialog open with every choice as it was. The new format is remembered
  only once a destination is chosen. An export that made no
  file also leaves the dialog open. The line above the footer says why in red ("Export failed. Writing
  the file failed: …") until a choice changes or the next export.
- A notice at the bottom names what an export made ("Exported
  Untitled 1.stl", "Downloading Untitled 1.stl" on the web) and takes the
  place of an error banner.
- The file name offered has a dash for each character Windows, macOS or
  Linux refuses in one (`/ \ : * ? " < > |` and control characters):
  `M8/M10` offers `M8-M10.step`. A project's export does the same.
- In History an export writes the shown point's model. Every file, also
  each of `One per part` and the zip, has the point's date and time
  after its name ("Bracket 2026-12-16 10-38.step"), at `Present` the name
  alone (`history.md`).
- Both show only on the tab that made them, except for an export that left
  its dialog (below). Errors of the project (a failed autosave) show on
  every page. A tab's error ends with its next
  notice or its closing, a failed autosave's once a write succeeds.
- While the rollback marker leaves steps out of a Part, every format writes
  the model up to the marker, without an open step, and the dialog lists
  only the parts of it. A line at the top of the dialog says "The model is
  rolled back. Steps below the marker are not in the file."
- When a step of a Part fails, lines at the top of the dialog name it before
  anything is written: "Extrude 2 fails, so what it does will be missing from
  the file." with why, at most three and then "And 2 more, see the marked steps
  in Design." This holds for every format, also for a DXF of a face and for the
  Flat pattern dialog. Sketches, datums and images are not named, as no file
  holds them, and a DXF of a sketch lacks nothing.
- Damaged parts of an imported STEP file (`attachments-and-step-import.md`, "A
  damaged file") are named there too, unless the file holds only a face or a
  sketch: "Damaged in gearbox.step, so missing from the exported file: Wheel,
  Housing (1 of 3 bodies). Replace gearbox.step with a repaired file to get them." Parts that may
  lie in the wrong place and parts in other files that did not come in get a
  line each. An Assembly says it of every part it writes, also inside placed
  assemblies, and a Drawing of what its views show, without the parts a view
  leaves out.
- A step that built with a warning is named when the shape may differ from what
  was asked for (`steps.md`): "Hole 1 may not be as meant in the file. See the
  marked steps in Design.", one line for all such steps of a Part. An Assembly
  says it of each part it writes, "Hole 1 and Fillet 2 of Bracket may not be as
  meant. Open Bracket to check."
- An Assembly names each of its joints, motion links, patterns and formulas that
  fails, with why: "Revolute 1 fails, so parts may stand in the wrong place in
  the file. ...", "Pattern 1 fails, so its copies will be missing from the file.
  ...". A joint or pattern that found its snap or axis by position is named too.
  For those of an assembly it places the line says where to look: "Revolute 1 of
  Table failed, so parts may stand in the wrong place. Open Table to see why."
  One about parts the file leaves out is not named, and none in a DXF of a face.
- The lines are about the parts checked in the dialog and what shows inside them.
  A hidden part checked there counts, one hidden inside a placed assembly doesn't.
  A copy of a pattern counts like the part it copies, also when it is exported
  alone. A doubtful axis of a pattern is named with its copies, not with the part
  they copy.
  At most three lines show, then "And 2 more, see the marked rows in Parts and
  Joints."
- All of this comes from one place, `wrong_with` (`crates/workspace-kit/src/wrongs.rs`),
  which Drawings, the Parts rows of an outer Assembly and the exports of
  assistants (`mcp.md`) ask too.
- A model not built yet is refused ("The model is still building. Export
  again once it shows.", `background-rebuild.md`).
- A file name typed in the save dialog without the ending of the format
  gets it ("lamp" saves "lamp.stl"), also where the system's dialog leaves
  it out, as on Linux. When "lamp.stl" exists the file is saved as typed,
  since the dialog did not ask to replace the other one. The export of a
  project does the same with `.hinagata`.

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
- A 3MF, STL or OBJ file follows the surface within 0.1 mm at `Low`, 0.01 mm
  at `Medium` and 0.002 mm at `High`. The kernel keeps to that loosely: on
  round faces of two arcs, like a ring, some triangles lie a third further
  away, on a cone cut by planes half as far again, and on strongly curved
  splines a few times as far. An export never gets coarser than the chosen
  quality. Where the kernel would take more than about a gigabyte for the round
  faces of a body it meshes at the same time, like a ball with more than
  280,000 triangles, the largest get rows of points instead, further apart where the
  surface curves less, which takes fewer triangles and far less memory
  (`Shape::triangulate_exact`, `crates/occara/cpp/bounded_mesh.cpp`). A body
  below that keeps the triangles it had.
- Before any triangle is made the export counts about how many it takes and
  how much memory. The memory goes to large faces while they are made, and the
  kernel makes several at the same time. More than about 1.3 GB for the 16
  largest faces of a body, or 10 million triangles in one file, would take
  more memory than many computers have. A part of many small round faces may
  have more than 2 million. An export above either makes no file and says so in the
  dialog, with every choice kept: "Export failed. High quality would take
  about 3.1 million triangles, too many to export. Choose Medium quality in
  Export, where it takes about 0.6 million." Where the outlines of the faces
  alone count as too much, as on a disc wider than 58 m at `High`, it says
  "High quality is too fine for a part this large." It also says that, and
  names no number, when the outline of a narrow curved strip takes the
  memory, like of a slice cut across a large tube at an angle, and when most
  triangles lie on such strips, like a thin hoop cut from a ball, where the
  count is a guess. When no lower quality helps it says "Export fewer parts
  at once or choose STEP.", for a single part "Choose STEP." (`size.rs`).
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
  still take presses, and beside a floating dialog so does Stop of the
  notice.
- Closing the window or quitting while an export runs asks first: "Lamp.stl
  is still being exported. Closing Hinagata now stops the export. It writes
  no file, and a file it would replace stays as it is." `Keep open` and Esc
  go back to the open page or box. `Close now` and Enter close, and so does closing the window a
  second time. Once the files take their places, which only takes long for
  a file written in place on a slow disk (below), it says "Lamp.stl is
  being written right now. Closing Hinagata before it is done can leave it
  incomplete." The page behind the question takes no key and no press. The
  question goes away when the export ends. A logout or shutdown on macOS
  ends the app without asking. What the browser does is in `web.md`.
- An export goes on when its tab closes, its project is deleted, History
  ends or editing in place ends, also when that happens in its first half
  second. Only one whose folder is still being looked through stops then,
  since nobody is left to ask.
- On the desktop every exported file, also a project, a drawing and a list of
  parts, is written under a temporary name in the folder of
  its place and takes the place once it is whole. So an export that fails
  or is stopped leaves no part of a file, and a file it would have replaced
  stays as it was, also when the disk or network drive only says at the end
  that it is full. A replaced file keeps its permissions where the disk has
  them, a read only one is refused, and a link keeps pointing to the file,
  which is the one replaced or, when it is gone, made.
- Where only the chosen file may be written, as in a sandbox or a folder of
  somebody else, it is written into directly once all of it is made, and so is
  a pipe or a device. An older file there can end up incomplete when writing
  it fails, a new one is removed again.
- An app that is killed or crashes while it writes can leave its temporary
  file, `.cadara-export-` and a code, beside the place. An export of one
  file per part can leave the files it finished so far. Nothing removes them
  later. An app that is closed as usual removes them before it ends.
- Where a browser starts no worker the page makes the files itself and
  stands still until the download starts. A DXF file the page always makes
  itself, since that takes no time once the dialog shows its outline or has
  the lines of its view.

## Choosing parts

- `Parts` is a pick field that always picks: a click on a part in the view
  or on its row in the Parts panel adds it, and a click on a picked one
  removes it. A click on nothing changes nothing, a drag moves the camera
  as ever, a double click counts as one, and the selection from before is there again when the dialog
  closes. An Assembly picks its instances, a placed sub-assembly as one, and
  leaves out those without a body. Selecting a part inside a placed assembly
  or clicking its row in the dialog picks the whole placed assembly.
  The row of a pattern picks all its copies at once.
- Picked parts are outlined in the view like the selection and their rows
  show selected. The part under the pointer, or under it in the Parts panel
  of a Part, lights up.
- The field reads the name of the one picked part, "2 of 3 parts" or "All 3
  parts". Its cross removes all, and it reads "Pick parts" then, Export is
  greyed and the line above it says "Pick at least one part to export."
- The parts selected before the dialog opened start picked: every part
  whose row shows selected, also through a face or edge picked in the view.
  With nothing selected the shown parts start picked. Losing the last
  selected part to Undo does not pick the others while the field is open.
  Picks of an open step or of Measure pick no part for an export.
- `Export…` in the menu of a Parts row opens the dialog with only that part
  picked, the short way to one part.
- A hidden part starts left out unless it is selected. No click in the view
  reaches it, so a link under the field adds all of them, "Add 1 hidden
  part", and its row in the Parts panel adds it alone. It exports and stays
  hidden in the view. With every part hidden the dialog opens with none
  picked. With none picked and parts showing the link adds those ("Add all
  3").
- A document with one part shows no `Parts` and no `Files`, and exports that
  part also while it is hidden.

## One file or one file per part

- `Files` offers `One file`, which it opens on, and `One per part`, for
  every format.
- One STL file holds the triangles of every picked part and nothing that
  tells them apart. STEP, 3MF and OBJ keep the parts apart and named in one
  file, so one file is enough for most programs there, and a file per part
  is for those that open one part at a time. Which parts a slicer moves
  together is under "What a 3MF keeps together".
- One file is named after the document, after the part when it holds one of
  several. With one part picked the export is that one file,
  whatever `Files` was. A STEP file of one instance out of several is named after it
  inside too, not after the Assembly.
- Each file of `One per part` is named after its part. A name Windows
  keeps for a device gets a `_` in front, a name past 180 bytes is cut, and
  a second part of one name is numbered ("Lid.stl", "Lid (2).stl") in the
  order of the list. Names count as one when some file system takes them for
  one file: in other capitals ("Straße" and "STRASSE" too), or with an
  accent encoded in another way.
- Every file keeps its part where the document has it, an instance where the
  Assembly places it, so the files opened together line up.
- A part that would take too many triangles, which the error names, is
  refused before the first file is made.

On the desktop:

- Export asks once for a folder and writes every file into it. The notice
  names up to three ("Exported Base.stl, Arm.stl and Lid.stl to Prints"),
  past that two and how many more ("Exported Base.stl, Arm.stl and 58 more
  files to Prints").
- When the folder has files of these names nothing is written yet: the
  dialog says which ("The folder Prints already has Base.stl. Replace
  it?") and its footer offers `Back` and `Replace`. `Back`, Esc and any
  changed choice go back to Export, which asks for a folder again. A link
  counts as a file, also when what it points to is gone. If two names
  point to the same file, Export names both and writes nothing. The folder's other
  files are never touched: when one of these names turns up while the export
  is made, that file stays and the part gets the next free number.
- Every file is made and written under a temporary name before the first
  takes its place, and what is there is replaced as a single file is. Each is
  written before the next is made, so only one at a time takes memory. A part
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
- The browser holds the whole zip in memory. Once it is larger than 750 MB
  the export ends with "All files together are too large for the browser.
  Export fewer parts at once or choose a lower quality."

## What a 3MF keeps together

A slicer drops each object of a 3MF onto the plate and may arrange them, so
a pin in an object of its own falls out of its hinge.

- The bodies of one Part whose boxes reach into each other are one object
  that holds each body with its name, like a hinge and its pin. The others
  are objects of their own. Three bodies where only neighbours reach into
  each other are one object.
- The boxes are those of the Part's own axes, so an instance keeps the same
  bodies together wherever an Assembly places it. The boxes are measured
  before rounding the mesh for the file. Boxes that only touch, or overlap
  by up to 0.01 mm, stay apart.
- Only picked bodies count. In a Part a body that is not picked joins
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

## Mesh accuracy

The numbers in STL, 3MF and OBJ files get coarser the farther a body lies from
the origin, so a thin part far out can lose its thickness. STL, 3MF, OBJ and 3D
print compare the volume of each body before and after that rounding. A change
above 5% stops the export before it replaces a file, and the message names the
body when there are several. A body that touches itself along an edge, a flat
triangle or a small gap does not stop it, since slicers take those. Assistants
are held to more: a closed mesh without flat triangles, off by at most 0.1%.

## OBJ

- OBJ is for renderers, game engines and the slicers that take it. Each body
  is one object (`o`), its triangles sharing the vertices they have in
  common, so a closed body reads as a closed mesh. It writes no materials.
- Every corner has the normal of its surface (`vn`), so a cylinder shades
  smooth and the edges between faces stay sharp in a program that reads
  normals, whatever the `Quality`.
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

A DXF file holds flat lines at full size, for a laser cutter, a router, a
drawing or another CAD tool. Reading one into a sketch is in
`dxf-import.md`. A part
bent from sheet is laid flat first with its own tool (`flat-pattern.md`).
The PDF and DXF files of a drawing's sheet are in `drawings.md`.

With DXF chosen `Contents` says what the file holds: `Selection`, what was
selected before the dialog opened, or `View`, parts seen from a side. It
starts on `Selection` when a flat face or a sketch was selected, else on
`View`. A Part without a body has no `Contents` and writes the selection.

### Selection

- One flat face, or one sketch by its row in the Design tree or by its
  regions, curves or points in the view. In an Assembly one flat face of a
  placed part.
- The dialog has no `Parts`, `Quality` and `Files`. Below `Contents` it
  shows the face with its size and holes ("120 x 80 mm, 4
  holes") or the sketch with its name and size, in the unit of the document,
  then its notes, and the line over the footer says "Writes Plate.dxf in
  millimeters at full size."
- What was selected stays outlined in the view, and a click there or in the
  Parts panel changes nothing. The picked parts are back with `View` and the
  next other format.
- Without a face or sketch `Selection` can still be chosen. `Export` is
  greyed and the line above it says what to do: "Select a flat face or a sketch,
  then open Export again." A curved face and a selection of several say so
  in the same place. In an Assembly it says "Select a part, then a flat face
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

What the file of a face or sketch holds:

- Lines, circles and arcs as such, one after another around each closed
  outline. Any other curve, like an ellipse or a spline, becomes short lines
  at most 0.01 mm off, and a note counts them ("1 curve is written as short
  lines, at most 0.01 mm off.", in inches "0.0004 in"). There is no choice
  for it. A spline of a face is split at its knots. If the short lines
  cannot follow it closely enough, Export refuses the face.
- DXF R2000, the oldest version that says its unit, which is always
  millimeters.
- A face as seen from outside the part, with up where the part has it. The
  file's origin is the part's, moved straight onto the face, so an edit
  elsewhere in the part doesn't move the outline. A face of a placed part is
  written as its own part has it, however the Assembly turns it, so both
  files are the same.
- A sketch in its own coordinates, without construction geometry. A curve
  drawn twice is written once, also an ellipse or a spline traced in reverse.
  Two lines that lie on each other only in part
  are both written, so a machine runs along that stretch twice.
- A text of a sketch is written as the outlines of its letters.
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
| Another hole through the part that the face doesn't show, as beyond a groove, or one in a pocket that can't be followed to the other side | Nothing | Warning: "1 hole through the part is not in the file. Check the part before cutting." |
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
- Holes in the floor of a pocket that lead into one recess of the other side are
  each cut, also from floors of different depths.
- An opening of the face is cut only when it leads to the other side itself. A
  blind pocket stays on `POCKET` also when a bore from its wall meets a recess
  of the other side that another opening leads to. Such a recess is left out
  with the note.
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

### View

- `View from` offers `Top`, `Bottom`, `Front`, `Back`, `Left` and `Right`,
  the sides the view cube names, in a list like `Format`'s, and starts on
  `Top`. `Hidden lines` is a
  checkbox and starts off.
- The view shows the picked parts, picked as for the other formats
  ("Choosing parts" above), instances where the Assembly places them, also
  while an exploded view shows them apart. All go into one file, so there is
  no `Files`.
- The view of a rolled back Part shows the model up to the rollback marker.
- The lines are worked out while the dialog stays usable. It says "Working
  out the lines…" with Export greyed, mostly for less than a second, then
  what Export writes: "Writes Lamp Top.dxf, 120 x 80 mm at full size."
  Another side, format or part, Cancel and Esc stop the work.
- The file is named like one file of the picked parts ("One file or one file
  per part" above) and after the side ("Lamp Top.dxf").
- The layer `VISIBLE` holds the edges in sight and the outlines of round
  faces, such as the sides of a cylinder. With hidden lines on, the gray
  layer `HIDDEN` holds those behind material, dashed. A line on top of
  another is written once, the visible one first.
- An edge where two faces run into each other smoothly, as beside a fillet,
  is left out unless it is the outline.
- Straight lines, circles and arcs are written as such. Ellipses and the
  outlines of other surfaces become short lines about 0.01 mm off, without a
  note.
- Right on the sheet is +X seen from the front, the top and below, -X from
  behind, -Y from the left and +Y from the right. Up is +Z, +Y from the top
  and -Y from below. The origin is that of the model.
- A hidden line can end up to 1.4 mm early where a rim runs behind its own
  part.
- When the web worker fails while it works on a view the dialog says "Working
  out the lines of the view was cut off. Choose the view again." Pressing any
  choice of the view, also the active one, starts over.
- A line whose position the kernel could not give fails the export with "A
  line of the drawing has no valid position." and makes no file.

## Materials

- STEP and 3MF files carry the color of each body's material
  (`materials.md`, "Exports"). 3MF also names the material of each body.
- A body without a material carries the color of the file it was imported
  from, which 3MF names by its code. Without that it has no color, and the
  program opening the file picks one. Metalness, roughness and density are in no file.
- STL, OBJ and DXF have no color.

## Assemblies

For quantities, choose [Parts list](assembly.md#parts-list) in the Parts
panel, then `Export CSV`. It counts every placed part, including hidden ones,
independently of the selection in the geometry export dialog.

- An Assembly exports its picked instances where they are placed, each
  instance's solids separate and sub-assemblies flattened in STL, 3MF
  and OBJ, nested in STEP.
- A picked part that fails, or a shown one that can't be picked because it
  fails, is not in the file, or in it without what its
  failing step makes. The dialog says so before it writes, naming each such
  part, also inside placed assemblies, and why ("Base will be missing from
  the file. Base doesn't build, Extrude 1 fails. ... Open Base to fix
  it."), at most three and then how many more. With no part that builds,
  Export is greyed.
- Parts shown apart in an exploded view export where they are placed
  (`assembly.md` section 12), without closing the view.
- A placed sub-assembly exports as it shows, without the parts hidden inside
  it here (`assembly.md`, section 16). What its own tab hides stays in that
  tab. If every body is hidden inside placed assemblies, Export is greyed
  and asks to show a part inside one of them.
- The copies of a pattern (`assembly.md`, section 13) export like
  instances, named "Leg #2" after the part they copy.
- Exports carry the names the Parts panel shows
  (`export::assembly_product`): in STEP every body and instance is a
  product of its own named after it, the assembly, a Part with several
  bodies and the body of a one-body Part a product named after the
  document, an instance of a Part with several bodies one holding them.
  STEP keeps a literal backslash even in a name that looks like a character code.
  OBJ objects take the same names, spelled as OBJ above says.
