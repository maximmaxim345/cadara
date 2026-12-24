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
- An STL file can't say its unit, so the dialog does while STL is chosen:
  "STL has no unit. The numbers are millimeters." Every format is written in
  millimeters, whatever unit the document shows, and STEP and 3MF files say
  so themselves.
- It takes the place of an open step (in a Part), Section or Measure
  dialog, which shows again as it was when Export closes.
- While the dialog is open only Undo and Redo take presses outside it, in
  the header or floating on Phone, and of the keys only theirs act on the
  document, so Enter or H never edits or hides the selection behind it.
  The dialog follows the model: a part an Undo removes leaves it offering
  the whole document, and an Undo that leaves no body to export, shown or
  hidden, closes it.
- A notice at the bottom names the file an export made ("Exported
  Untitled 1.stl", "Downloading Untitled 1.stl" on the web) and replaces
  the error banner, which says why an export made none.
- The file name offered is the document's name, with a dash for each
  character Windows, macOS or Linux refuses in one (`/ \ : * ? " < > |` and
  control characters): `M8/M10` offers `M8-M10.step`. A project's export
  does the same.
- In History an export writes the shown point's model, its file named
  with the point's date and time after the document's name ("Bracket
  2026-12-16 10-38.step"), at `Present` the name alone (`history.md`).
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

## Materials

- STEP and 3MF files carry the color of each body's material
  (`materials.md`, "Exports"). 3MF also names the material of each object.
- A body without a material has no color in the file, and the program
  opening it picks one. Metalness, roughness and density are in no file.
- STL has no color.

## Assemblies

- An Assembly exports its shown instances where they are placed, each
  instance's solids separate and sub-assemblies flattened in STL and 3MF,
  nested in STEP.
- A shown part that fails is not in the file, or in it without what its
  failing step makes. The dialog says so before it writes, naming each such
  part, also inside placed assemblies, and why ("Base will be missing from
  the file. Base doesn't build, Extrude 1 fails. ... Open Base to fix
  it."), at most three and then how many more. With no shown part that
  builds, Export is greyed.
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
