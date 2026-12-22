# Export

Scope: exporting a Part or an Assembly as STEP, STL, 3MF or OBJ from the
document's Export dialog (`crates/workspace-kit/src/export.rs`). Where Export sits
on each screen size is in `ux-core.md` section 5, the `.cadara` project
export in `attachments-and-step-import.md`.

## The dialog and its notices

- The web exports STEP, STL, 3MF and OBJ like the desktop, and the dialog
  opens on STEP.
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
  an Undo that leaves no body to export, shown or hidden, closes it.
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
- Both show only on the tab that made them, while errors of the project (a
  failed autosave) show on every page. A tab's error ends with its next
  notice or its closing, a failed autosave's once a write succeeds.
- A model not built yet is refused ("The model is still building. Export
  again once it shows.", `background-rebuild.md`).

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
  is for those that open one part at a time.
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
  takes its place. A part that can't be meshed, which the error names, or a
  full disk leaves the folder as it was. When a file can't take its place
  after others did, such as one another program holds open, the error says
  how many were written and which one stopped it ("Only 2 of 3 files were
  written, Lid.stl could not be: …").

On the web:

- The files come as one zip named after the document ("Downloading Lamp.zip
  with 3 STL files"). A page starting several downloads makes the browser
  ask for permission, some keep only the first without a word, and phones
  open a zip in their file app.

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
  document, an instance of a Part with several bodies one holding them,
  and each 3MF object takes the name of its body or single-body instance.
  OBJ objects take the same names, spelled as OBJ above says.
