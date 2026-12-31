### Why a picked or imported STEP file can't be used (docs/specs/attachments-and-step-import.md). STEP
### is a file format for 3D models that every CAD program can write. Such a file becomes a step of a
### part, the step "Import", and the file stays in the project.

# Error after a crash while a STEP file was read, on the step that imports it and after "Importing
# gearbox.step failed." The program most often crashes on a file that is damaged.
import-damaged = The imported file can't be read and is probably damaged. Export it again from the program it comes from.

# Notice on the step that imports a STEP file, and in the dialog that asks how to import it. A part
# holds one or more bodies, its separate pieces. Some of them have broken faces, or a coordinate
# that is no number or too large to work with, the others come in as usual.
# $parts: the parts those bodies belong to, for example "Wheel, Gearbox (1 of 3 bodies)". One without
# a count lacks all its bodies.
import-damaged-parts = Bodies of the file were left out, as their geometry is broken or beyond 100,000 km: { $parts }. Move them closer to the origin or export the file again in the program it comes from.

# Name in the lists of parts for one that lacks some of its bodies, for example "Wheel, Gearbox (1 of
# 3 bodies)".
# $part: name of the part, for example Gearbox.
# $missing (number): how many bodies are left out, for example 1.
# $bodies (number): how many bodies the part has in the file, more than are left out, for example 3.
import-damaged-bodies = { $part } ({ $missing } of { $bodies } bodies)

# Notice in the same places as the one before. The file says where in an assembly each part lies.
# For some that place has a number that is broken or too large, so they lie at the zero point of
# their assembly.
# $parts: names of the parts, for example Wheel, Axle.
import-misplaced-parts = Parts of the file lie at the origin of their assembly, as a number in their placement is broken or beyond 100,000 km: { $parts }. Move them where they belong or export the file again in the program it comes from.

# Notice in the dialog that replaces an imported STEP file by a newer one. The app compares both, so
# that later steps keep the faces they use. These parts were damaged in the old file, which left
# nothing to compare.
# $parts: names of the parts, for example Wheel, Axle.
import-not-compared = Damaged in the file before, so not compared: { $parts }. Steps and joints that use their faces or edges say so and need a new pick.

# Error on the step that imports a STEP file and after "Importing gearbox.step failed." Everything it
# would bring in has broken faces, or a coordinate that is no number or too large to work with.
import-numbers = Nothing can be imported, as the geometry is broken or beyond 100,000 km. Move it closer to the origin or export the file again in the program it comes from.

# Name in the lists of parts for those the file gives none, for example "Wheel, Axle, parts without
# a name".
import-unnamed-parts = parts without a name

# Error after reading a STEP file made no progress for half a minute or longer, on the step that imports it and after
# "Importing gearbox.step failed."
import-too-slow = Reading the imported file took too long and was stopped. It is probably damaged. Export it again from the program it comes from.

# Error when the computer ended the reading of a STEP file, which happens when a large file needs more memory than is
# free, on the step that imports it and after "Importing gearbox.step failed." To try again, the user
# imports the file again, or opens the part that holds it again.
import-no-memory = Reading the imported file was cut off, most likely because memory ran out. Close other programs, then import or open it again.

# Error when Hinagata could not start the helper program that reads STEP files, or it was replaced by
# an update, on the step that imports the file and after "Importing gearbox.step failed."
import-no-reader = Hinagata could not start reading the imported file. Close Hinagata, open it again and retry.

# Error in a browser when reading a file crashed, after "Importing gearbox.step failed." A page is a
# tab of the browser, which gets less memory than a program.
import-page-failed = The browser could not read it. It may be damaged, or too large for the memory a page gets.
