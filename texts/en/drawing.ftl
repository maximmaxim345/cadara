# Error when creating a drawing from an empty model.
drawing-no-shape = There is nothing to draw yet. Model something first.

# Hint in the View dialog while Accept is off. Shown for the first view of a sheet while the
# part or assembly it shows is not built, or holds nothing.
drawing-not-built = It has no shape to draw yet, or is still being built.

# Hint in the View dialog while Accept is off and no part or assembly is picked.
drawing-no-source = Pick what the view shows.

# Hint in the View dialog while Accept is off, since the part or assembly was deleted.
drawing-source-gone = What this view showed was deleted. Pick something else.

# Tip on the tools Sheet, Title block and Note in the toolbar while they are off, since the
# drawing has no sheet of paper yet.
drawing-no-sheet = Add a view first, which brings the sheet

# Tip on the tool Dimension in the toolbar while it is off, since the sheet has no view.
drawing-no-view = Add a view first

# Tip on the tool Side view in the toolbar while it is off, since the sheet has no view. A base
# view shows a part from one direction, and side views belong to it.
drawing-no-base-view = Add a base view first

# Tip on the tool Side view in the toolbar while it is off, since the selected view looks at the
# part from a corner, called Iso, and has no sides.
drawing-iso-selected = Select a view that is not Iso first

# Tip on the tool Side view in the toolbar while it is off, since every view on the sheet looks at
# its part from a corner, called Iso, and has no sides.
drawing-only-iso = Add a base view that is not Iso first

# Hint in the View dialog below the directions, where Iso, the view from a corner, is off.
drawing-has-sides = Iso is off, since this view has side views.

# Error below the width or the height of a sheet of paper.
drawing-paper-side = A length from 50 to 5000 mm.

# Error below the scale typed for a view or a sheet.
drawing-scale = A scale like 3:4 or 1:2.5, up to 1000 in whole numbers.

# Hint in the Note dialog of a note that lost its text, while Accept is off.
drawing-note-empty = Type a text, or delete the note.

# Error below the name of a sheet of paper that another sheet of the drawing has already.
drawing-sheet-name-taken = Another sheet has this name.

# Error below the name of a sheet of paper while it is empty.
drawing-sheet-no-name = Type a name for the sheet.

# Button at the end of the Sheets panel. It adds another sheet of paper to the drawing. Very short,
# after a plus sign.
drawing-add-sheet = + Sheet

# Heading of the dialog that adds a sheet of paper with its first view.
drawing-new-sheet = New sheet

# Label of the field with the name of a sheet of paper. One short word.
drawing-sheet-name = Name

# Menu entry for a sheet of paper in the Sheets panel. It puts the sheet before the one above it.
drawing-move-up = Move up

# Menu entry for a sheet of paper in the Sheets panel. It puts the sheet after the one below it.
drawing-move-down = Move down

# Menu entry for a sheet of paper or for a view on it in the Sheets panel. It opens the dialog.
drawing-edit = Edit

# Label in the Export dialog, before the two choices which sheets of paper the PDF file holds.
drawing-export-sheets = Sheets

# Button in the Export dialog. The PDF file holds every sheet of paper of the drawing. Very short.
drawing-export-all = All

# Button in the Export dialog. The PDF file holds the sheet of paper on screen. Very short.
drawing-export-shown = This one

# Sentence in the Export dialog, says what it writes when all sheets of paper have one size.
# $file: the name of the file, for example "Bracket drawing.pdf".
# $count (number): how many sheets of paper the file holds, for example 3.
# $size: the size of each, for example "A4, 297 x 210 mm".
drawing-export-file-sized = { $count ->
    [one] { $file }, 1 sheet, { $size }.
   *[other] { $file }, { $count } sheets, { $size }.
}

# Sentence in the Export dialog, says what it writes when the sheets of paper differ in size.
# $file: the name of the file, for example "Bracket drawing.pdf".
# $count (number): how many sheets of paper the file holds, for example 3.
drawing-export-file = { $count ->
    [one] { $file }, 1 sheet.
   *[other] { $file }, { $count } sheets.
}

# Warning in the Export dialog about one sheet of paper of several.
# $sheet: the name of the sheet, for example "Sheet 2".
# $warning: a whole sentence, for example "Front is too large for the sheet."
drawing-sheet-warning = { $sheet }: { $warning }
