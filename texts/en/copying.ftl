### Copying a document with everything it uses into another project.

# Menu entry on a document, below Duplicate. It opens the dialog that asks which project the copy goes to.
copying-menu = Copy to project…

# Heading of the dialog with the list of projects a document can be copied to.
copying-title = Copy to project

# Notice on the first line of the dialog, before anything is copied: what the button Copy will do. A document can use others: an assembly its parts, a drawing its models.
# $document: the name of the document, for example "Desk lamp".
# $count (number): how many documents it uses, which are copied with it, for example 3.
copying-brings = { $count ->
    [0] This copies { $document }.
    [one] This copies { $document } and the document it uses.
   *[other] This copies { $document } and the { $count } documents it uses.
}

# Notice behind the first line of the dialog when STEP files, which parts were imported from, go to the other project too. Each brings every part in it with its name, also those that are not copied.
# $count (number): how many STEP files, for example 1.
# $size: how large they are together, for example "3 MB".
copying-step-files = { $count ->
    [one] A STEP file of { $size } comes along with all its parts.
   *[other] Includes { $count } STEP files and all their parts ({ $size } total).
}

# Notice behind the first line of the dialog when other files of 10 MB or more go to the other project too, such as a photo.
# $count (number): how many such files, for example 1.
# $size: how large they are together, for example "98 MB".
copying-big-files = { $count ->
    [one] An imported file of { $size } comes along.
   *[other] Includes { $count } large imported files ({ $size } total).
}

# Notice behind the first line of the dialog when somebody wrote comments in the documents.
copying-comments-stay = Comments stay here.

# Placeholder of the field that filters the list of projects by name.
copying-filter = Filter projects

# Label of the first row of the list. A click on it makes a new project for the copy, whose name can then be typed in the row.
copying-new-project = New project…

# Notice below New project when no project matches the filter.
copying-no-match = No project has this in its name.

# Error above the Copy button when the chosen project could not be verified.
copying-changed = Couldn't verify the project. Check the list and choose again.

# Button of the dialog. It copies the document to the chosen project.
copying-copy = Copy

# Notice on the page of the other project once the copy is there.
# $document: the name of the copied document, for example "Desk lamp".
# $count (number): how many more documents were copied with it, for example 3.
copying-done = { $count ->
    [0] Copied { $document }.
    [one] Copied { $document } and 1 more document.
   *[other] Copied { $document } and { $count } more documents.
}

# Error when nothing was copied.
# $reason: one of the sentences below or why the other project takes no change, for example "The document no longer exists."
copying-failed = Copying failed. { $reason }

## Why a copy could not be made. Each follows "Copying failed." on the page.

# Error when the document to copy was deleted in the meantime.
copying-gone = The document no longer exists.

# Error when a document to copy has a name but no readable content.
# $document: the name of the document, for example "Desk lamp".
copying-lost-content = Hinagata couldn't copy all the data in { $document }. The original project hasn't changed.

# Error when a STEP file, picture or font a document uses is not on this device, or is still being read.
# $document: the name of the document, for example "Desk lamp".
copying-missing-file = A file { $document } uses is missing or still loading. Try again in a moment.

# Error when two people changed a sketch at the same time and the result can't be right.
# $step: the name of the sketch, for example "Sketch 2".
# $document: the name of the document it is in, for example "Desk lamp".
copying-unsettled = { $step } in { $document } holds changes that contradict each other. Fix the sketch first.

# Error when a document of a damaged project can't be copied exactly.
# $document: the name of the document, for example "Desk lamp".
copying-not-the-same = { $document } can't be copied without changing it.

# Error when a document with everything it uses is too much for one copy.
copying-too-large = The document and what it uses are too large to copy at once.

# Error when a damaged project holds a value no other device would accept.
copying-damaged = The project holds a value that can't be copied.

# Error when a material of a damaged project has a name of many thousand letters.
copying-material-name = The name of a material is too long.
