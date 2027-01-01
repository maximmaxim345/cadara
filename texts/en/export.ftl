### What the Export and the 3D print dialogs say (docs/specs/export.md). The exported file is the one
### they write. STEP is a file format for 3D models that every CAD program can write. A STEP file the
### user imported before becomes a step of a part.

# Notice in the Export, 3D print and Flat pattern dialogs, above their fields.
# $step: the name of a step of the part, for example "Extrude 2" or "Hole 1".
# $why: why it fails, one or more sentences, for example "The profile is gone."
export-step-fails = { $step } fails, so what it does will be missing from the file. { $why }

# Notice below up to three others like "Extrude 2 fails, …" in the Export and 3D print dialogs.
# "Design" is the panel that lists the steps of the part and marks the ones that fail.
# $count (number): how many are not shown, for example 2.
export-more-gaps = { $count ->
    [one] And 1 more, see the marked steps in Design.
   *[other] And { $count } more, see the marked steps in Design.
}

# Notice in the same dialogs. The steps worked, but the shape may be another one than wanted, for
# example since an edge they used is gone. "Design" is the panel that lists the steps of the part
# and marks these.
# $steps: the names of one or more steps, for example "Hole 1" or "Hole 1 and Fillet 2".
export-steps-doubted = { $steps } may not be as meant in the file. See the marked steps in Design.

# Notice in the Export and 3D print dialogs, above their fields.
# $import: the name of the STEP file the user imported before, for example gearbox.step.
# $parts: names of parts in it, for example "Wheel, Housing (1 of 3 bodies)". One with a count lacks
# only some of its bodies, the separate pieces a part is made of.
export-damaged-parts = Damaged in { $import }, so missing from the exported file: { $parts }. Replace { $import } with a repaired file to get them.

# Notice in the same places. An imported file says where in an assembly its parts lie. For some of
# them these numbers are damaged, so they lie at the zero point of the assembly instead.
# $import: the name of the STEP file the user imported before, for example gearbox.step.
# $parts: names of parts in it, for example Wheel, Axle.
export-misplaced-parts = Placement damaged in { $import }, so maybe in the wrong place in the exported file: { $parts }. Check where they lie.

# Notice in the same places. A STEP file can refer to other files that hold some of its parts.
# $import: the name of the STEP file the user imported before, for example gearbox.step.
# $files: names of the other files, for example motor.step, wheel.step.
export-parts-elsewhere = Parts in other files did not come in with { $import }, so they are missing from the exported file: { $files }.

# Error in Export and 3D print when a thin part lies so far out that its two sides fall together in the
# file. STEP is a file format. The name of the part stands before it when there are several.
export-bad-mesh = This lies too far from the origin, so the file would lose its thickness. Move it closer to the origin or export it as STEP.

# Error when Export cannot trace a face accurately enough for a DXF file.
export-bad-edge = An edge of the face is too hard to trace accurately. Select another face or export a sketch.

# Error when two areas of a sheet occupy the same place in the flat pattern.
export-overlap = These parts of the sheet overlap once unfolded. Trim one of them before exporting.
