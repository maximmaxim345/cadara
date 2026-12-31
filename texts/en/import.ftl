### Why a picked or imported STEP file can't be used (docs/specs/attachments-and-step-import.md). STEP
### is a file format for 3D models that every CAD program can write. Such a file becomes a step of a
### part, the step "Import", and the file stays in the project.

# Error after a crash while a STEP file was read, on the step that imports it and after "Importing
# gearbox.step failed." The program most often crashes on a file that is damaged.
import-damaged = The imported file can't be read and is probably damaged. Export it again from the program it comes from.

# Notice on the step that imports a STEP file, and in the dialog that asks how to import it. Some of
# its parts are damaged, the others come in as usual. The damaged ones keep their name and place but
# show nothing.
# $parts: names of the damaged parts, for example Wheel, Axle.
import-damaged-parts = Damaged parts of the file come in without a shape: { $parts }. Export the file again from the program it comes from.

# Name in the list of damaged parts for those the file gives none, for example "Wheel, Axle, parts
# without a name".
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
