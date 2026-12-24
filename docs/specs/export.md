# Export

Scope: exporting a Part or an Assembly as STEP, STL or 3MF from the
document's Export dialog (`crates/workspace-kit/src/export.rs`). Where Export sits
on each screen size is in `ux-core.md` section 5, the `.cadara` project
export in `attachments-and-step-import.md`.

## The dialog and its notices

- The web exports STEP, STL and 3MF like the desktop, and the dialog opens
  on STEP.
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
- The file name offered has a dash for each character Windows, macOS or
  Linux refuses in one (`/ \ : * ? " < > |` and control characters):
  `M8/M10` offers `M8-M10.step`. A project's export does the same.
- In History an export writes the shown point's model. Every file, also
  each of `One file per part` and the zip, has the point's date and time
  after its name ("Bracket 2026-12-16 10-38.step"), at `Present` the name
  alone (`history.md`).
- Both show only on the tab that made them, while errors of the project (a
  failed autosave) show on every page. A tab's error ends with its next
  notice or its closing, a failed autosave's once a write succeeds.
- A model not built yet is refused ("The model is still building. Export
  again once it shows.", `background-rebuild.md`).

- A file name typed in the save dialog without the ending of the format
  gets it ("lamp" saves "lamp.stl"), also where the system's dialog leaves
  it out, as on Linux. When "lamp.stl" exists the file is saved as typed,
  since the dialog did not ask to replace the other one. The export of a
  project does the same with `.cadara`.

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
  tells them apart. STEP and 3MF keep the parts apart and named in one
  file, so one file is enough for most programs there, and a file per part
  is for those that open one part at a time.
- One file is named after the document, after the part when it holds one of
  several. In `One file per part` with one part checked the export is that
  one file. A STEP file of one instance out of several is named after it
  inside too, not after the Assembly.
- Each file of `One file per part` is named after its part. A name Windows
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

## Materials

- STEP and 3MF files carry the color of each body's material
  (`materials.md`, "Exports"). 3MF also names the material of each object.
- A body without a material has no color in the file, and the program
  opening it picks one. Metalness, roughness and density are in no file.
- STL has no color.

## Assemblies

- An Assembly exports its checked instances where they are placed, each
  instance's solids separate and sub-assemblies flattened in STL and 3MF,
  nested in STEP.
- A checked part that fails, or a shown one the list lacks because it
  fails, is not in the file, or in it without what its
  failing step makes. The dialog says so before it writes, naming each such
  part, also inside placed assemblies, and why ("Base will be missing from
  the file. Base doesn't build, Extrude 1 fails. ... Open Base to fix
  it."), at most three and then how many more. With no part that builds,
  Export is greyed.
- Parts shown apart in an exploded view export where they are placed
  (`assembly.md` section 12), without closing the view.
- A placed sub-assembly exports as it shows, with every instance, since
  what its own tab hides stays in that tab.
- The copies of a pattern (`assembly.md`, section 12) export like
  instances, named "Leg #2" after the part they copy.
- Exports carry the names the Parts panel shows
  (`export::assembly_product`): in STEP every body and instance is a
  product of its own named after it, the assembly, a Part with several
  bodies and the body of a one-body Part a product named after the
  document, an instance of a Part with several bodies one holding them,
  and each 3MF object takes the name of its body or single-body instance.
