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

# Hint in the View dialog below the directions, where Iso, the view from a corner, is off. A
# section is a view cut open along a line on this one.
drawing-has-sides = Iso is off, since this view has side views or sections.

# Error for an assistant that wants to cut a view open which can't be. Iso is the view from a
# corner, and a section is a view that is cut open already.
drawing-no-cut = Pick a view that is not Iso and not a section itself.

# Error about the line a section is cut along, when both its ends lie in one place.
drawing-no-line = The line needs two places apart from each other.

# Error in the Section dialog while Accept is off. The line drawn on a view passes beside the
# model, or only through parts that are not to be cut.
drawing-cuts-nothing = The line cuts no part. Draw it across the model.

# Error below the width or the height of a sheet of paper.
drawing-paper-side = A length from 50 to 5000 mm.

# Error below the scale typed for a view or a sheet.
drawing-scale = Enter a scale like 3:4, with whole numbers from 1 to 1000. Decimals are converted, so 1:2.5 becomes 2:5.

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

# Hint in the Export dialog about one sheet of paper of several.
# $sheet: the name of the sheet, for example "Sheet 2".
# $warning: a whole sentence, for example "Front is too large for the sheet."
drawing-sheet-warning = { $sheet }: { $warning }

# Error in the Dimension dialog about the field for how far a size may be off, like 0.1 mm.
drawing-deviation = The tolerance takes a number above 0, up to 1000.

# Error in the Dimension dialog about a number with too many digits for how far a size may be off.
drawing-deviation-digits = A tolerance takes up to 4 decimals, in inches up to 6.

# Error in the Dimension dialog about the two limits a size may be off by, like +0.2 and -0.1 mm.
drawing-limits-order = The limits take two numbers up to 1000, the upper one above the lower one.

# Error in the Dimension dialog about the code of a fit. H7 and g6 are codes of the standard
# ISO 286, which stay as they are.
drawing-no-fit = Type a fit like H7, g6 or H7/g6.

# Error in the Dimension dialog about the code of a fit, of a radius or an angle.
drawing-fit-kind = Only a length or a diameter takes a fit.

# Error in the Dimension dialog about the empty text that stands in place of the measured number.
drawing-no-own-text = Type the text, or go back to the measured number.

# Error in the Dimension dialog about a typed text with letters nobody sees, often from a copied
# text. Some of them turn the letters after them around.
drawing-hidden-letters = This text has invisible letters that can change how it reads. Type it again.

# Button in the Dimension dialog that folds its rows for a tolerance and for own text in and out.
drawing-more-dimension = Tolerance and text

# Label of the choice what tolerance a dimension has. One word.
drawing-tolerance = Tolerance

# Button for a dimension without a tolerance. One short word.
drawing-tolerance-none = None

# Button for a tolerance with an upper and a lower limit, like +0.2 and -0.1 mm. One short word.
drawing-tolerance-limits = Limits

# Button for a tolerance written as the code of a fit, like H7, and the label of the field with
# that code. One short word.
drawing-tolerance-fit = Fit

# Label of the field for how far a size may be off either way. Plus and minus sign, or a word as
# short.
drawing-tolerance-off = ±

# Label of the field for the most a size may lie above its number, or below it when negative.
drawing-tolerance-upper = Upper

# Label of the field for the least a size may lie above its number, below it when negative.
drawing-tolerance-lower = Lower

# Hint in the Dimension dialog after the dimension got another type, like a radius in place of a
# diameter, so how far its size may be off does not hold any more.
drawing-tolerance-dropped = The tolerance is gone, since this measures something else now.

# Hint in the Dimension dialog while a person chose so few decimals that the number on the sheet
# does not go with how far the size may be off.
# $number: the size of the model with every digit it takes, for example "12.345 mm".
drawing-number-coarse = Rounded further than its tolerance allows. The model gives { $number }. Choose Auto or more decimals.

# Label of the choice whether a dimension shows the number measured on the model or a typed text.
drawing-number = Number

# Button for a dimension that shows the number measured on the model. One word.
drawing-number-measured = Measured

# Button for a dimension that shows a typed text in place of the measured number. Very short.
drawing-number-own = Own text

# Label of the field with the text before the measured number, like 4x in 4x 8. One word.
drawing-text-before = Before

# Label of the field with the text after the measured number, like deep in 8 deep. One word.
drawing-text-after = After

# Label of the field with the text that stands in place of the measured number. One word.
drawing-text-instead = Text

# Hint in the Dimension dialog while a typed text stands in place of the measured number.
# $number: the number the dimension would show, with its unit, for example "20 mm".
drawing-own-text-warning = Not measured. The model gives { $number }, and this text does not follow it.

# Hint in the Dimension dialog instead of the one above, while the dimension lost what it measured, so it has no number.
drawing-own-text-unmeasured = Not measured. This text does not follow the model.

# Hint in the Export dialog about dimensions that show a text with a number someone typed in place
# of the measured one, which may be wrong after a change of the model.
# $count (number): how many dimensions of the sheet show one, at least 1, for example 2.
drawing-typed-numbers = { $count ->
    [one] 1 dimension has a typed number, which does not follow the model. Check it before you export.
   *[other] { $count } dimensions have a typed number, which does not follow the model. Check them before you export.
}

# State beside a selected dimension, short, that shows a typed text in place of its number.
drawing-own-text-short = Own text, not measured

# Label of the field that says which parts of an assembly a view shows, and opens their list. One word.
drawing-parts = Parts

# State in the Parts field of a view that shows every part of its assembly. One word.
drawing-parts-all = All

# State in the Parts field of a view that leaves out some parts of its assembly. Very short.
# $count (number): how many parts it leaves out, at least 1, for example 2.
drawing-parts-left-out = { $count ->
    [one] 1 left out
   *[other] { $count } left out
}

# Hint below the list of the parts of a view, whose parts can be clicked in the list and in the drawing.
drawing-parts-hint = Click a part here or on the sheet to leave it out.
    .touch = Tap a part here or on the sheet to leave it out.

# Button below the list of the parts of a view, which shows those left out again. Short.
drawing-show-all-parts = Show all

# Error in the View dialog that keeps a view without any part from being accepted.
drawing-nothing-left = Every part is left out. Show at least one.

# State in the middle of a view on the sheet, in place of its lines, that leaves out every part. Short.
drawing-all-left-out-short = All parts left out

# Error for a view on the sheet that leaves out every part its assembly still has.
# $name: the name of the assembly, for example Gearbox.
drawing-all-left-out = Every part of { $name } is left out of this view. Edit the view and show a part again.

# State beside a selected dimension, short, whose number is lost because its part is left out of the view.
drawing-part-left-out = Its part is left out here.

# State beside a selected dimension in a section, a view cut open along a line. Its number is lost
# because the cut took away the edge or face it measures. Short.
drawing-cut-away = It is cut away here.

# State beside a selected dimension in a section whose part, such as a pin in its hole, was turned in
# the assembly after the dimension was added. The number may now be of the other side of the part.
# Below it is a button "Looks right" to keep the number. Short.
drawing-part-turned = Its part was turned. Check it.

# State in the dialog of the dimension, the same warning with more room. The buttons "Looks right"
# and "Pick again" follow it.
# $number: the number the dimension shows now, for example 5.5.
drawing-part-turned-check = The part was turned in the assembly, so { $number } may be of its other side now.

# Label of the tool that adds a section to a drawing, a view cut open along a line to show the
# inside, and title of its dialog. One word.
drawing-section = Section

# Name of the view of a part from the front, in lists and sentences, and button in the View dialog that
# looks at it from there. One short word.
drawing-front = Front

# Name of the view of a part from the back, in lists and sentences, and button in the View dialog that
# looks at it from there. One short word.
drawing-back = Back

# Name of the view of a part from the top, in lists and sentences, and button in the View dialog that
# looks at it from there. One short word.
drawing-top = Top

# Name of the view of a part from the bottom, in lists and sentences, and button in the View dialog that
# looks at it from there. One short word.
drawing-bottom = Bottom

# Name of the view of a part from its left side, in lists and sentences, and button in the View dialog that
# looks at it from there. One short word.
drawing-left = Left

# Name of the view of a part from its right side, in lists and sentences, and button in the View dialog that
# looks at it from there. One short word.
drawing-right = Right

# Name of the view of a part from a corner, with all three axes shortened alike, short for
# isometric. In lists and sentences, and button in the View dialog. One short word.
drawing-iso = Iso

# Name of a view that shows the left side of another view, turned as no other name says.
drawing-left-side = Left side

# Name of a view that shows the right side of another view, turned as no other name says.
drawing-right-side = Right side

# Name of a view that looks at what another view shows from above it, turned as no other name says.
drawing-from-above = From above

# Name of a view that looks at what another view shows from below it, turned as no other name says.
drawing-from-below = From below

# Name of a section in lists and titles, as it stands below it on the sheet.
# $letter: the letter at both ends of its line, for example "A".
drawing-section-name = Section { $letter }-{ $letter }

# Label in the Section dialog that says which view it cuts open.
# $view: the name of that view, for example "Front".
drawing-section-of = Cuts { $view } open

# Hint in the Section dialog while the line the view is cut along waits for its start.
drawing-section-start = Click where the cut starts, beside a view.
    .touch = Tap where the cut starts, beside a view.

# Hint in the Section dialog while the line the view is cut along waits for its end.
drawing-section-end = Click where the cut ends, on the other side of the view.
    .touch = Tap where the cut ends, on the other side of the view.

# Button in the Section dialog that turns the arrows of the line around, which shows the other half.
drawing-section-flip = Look the other way

# Button in the Section dialog that lets the line the view is cut along be drawn anew.
drawing-section-draw = Draw the line again

# Label of the field in the Section dialog that says which parts of an assembly are cut open, and
# opens their list. Short.
drawing-cut-parts = Cut parts

# State in the Cut parts field of a section that leaves some parts whole. Very short.
# $count (number): how many parts it does not cut, at least 1, for example 2.
drawing-cut-parts-whole = { $count ->
    [one] 1 stays whole
   *[other] { $count } stay whole
}

# Hint below the list of the parts of a section, each with a checkbox that says whether it is cut.
drawing-cut-parts-hint = Drawings show bolts, nuts and shafts whole.

# Button below the list of the parts of a section, which cuts all of them again. Short.
drawing-cut-all-parts = Cut all

# State in the middle of a section on the sheet, in place of its lines, whose line passes beside
# the model. Short.
drawing-not-cut-short = The line cuts nothing

# Error for a section on the sheet whose line passes beside the model, since that changed.
# $name: the name of the part or the assembly, for example Bracket.
drawing-not-cut = The line of this section passes beside { $name }. Edit it and draw the line again.

# Label of the tool that puts a list of the parts of an assembly on the sheet of a drawing, title of
# its dialog and name of the list in panels.
drawing-parts-list = Parts list

# Heading of the column of a parts list on a sheet with the number that names a part, the same as in
# the circles around the view. Very short.
drawing-list-number = No.

# Heading of the column of a parts list on a sheet that says how many of a part it takes. Very short.
drawing-list-quantity = Qty

# Heading of the column of a parts list on a sheet with the names of the parts.
drawing-list-name = Name

# Heading of the column of a parts list on a sheet with the materials of the parts.
drawing-list-material = Material

# Name of a part in a parts list that stands for one with other parameters than its document has.
# $name: name of the part, for example Rod.
# $settings: the parameters that differ with their values, for example length = 200 mm.
drawing-list-variant = { $name } ({ $settings })

# Error on the tool Parts list, and for an assistant, when the parts of the view are listed already.
drawing-has-parts-list = This view has a parts list already.

# Error on the tool Parts list, and for an assistant. An assembly is a document of placed parts.
drawing-no-parts = Pick a view of an assembly with parts.

# Label of the checkbox in the dialog of a parts list that shows the numbers of the list in circles
# around the view, each with a line to its part.
drawing-balloons = Numbers on the view

# Button in the dialog of a parts list that moves the list to its usual place, right above the title
# block in the corner of the sheet.
drawing-list-to-block = Move above the title block

# Button in the dialog of a parts list that lets every number find its place around the view again,
# also those someone dragged.
drawing-balloons-arrange = Arrange the numbers

# Label in the dialog of a parts list that says whose parts it lists.
# $view: the name of the view on the sheet, for example Front.
drawing-list-of = Parts of { $view }

# Hint in the dialog of a parts list. The list and the circles with the numbers move by dragging.
drawing-list-hint = Drag the list or a number to move it. Parts keep their numbers when others come or go.

# Hint in the dialog of a parts list. Such a part lies behind others or is left out of the view.
# $count (number): how many parts, at least 1, for example 2.
drawing-list-unseen = { $count ->
    [one] 1 part does not show in this view, so it has no number there.
   *[other] { $count } parts do not show in this view, so they have no number there.
}

# Error in place of rows and in the dialog of a parts list with more rows than the sheet has room for.
# $count (number): how many rows are missing, at least 1, for example 12.
drawing-list-left-over = { $count ->
    [one] 1 part has no room on the sheet. Choose a larger sheet.
   *[other] { $count } parts have no room on the sheet. Choose a larger sheet.
}

# Sentence in the dialog of a parts list that covers a part of a view, below that list on the sheet
# and in the Export dialog.
# $view: the name of that view, for example Front.
drawing-list-on-view = The parts list lies on { $view }. Drag it, or choose a larger sheet.

# State in the middle of a view on the sheet, in place of its lines, since a joint, a pattern or
# another thing in the assembly it shows failed. Short.
drawing-failed-short = Something failed

# Notice in the Export dialog of a drawing, below up to three others about the parts and assemblies
# its views show, like "Hole 1 of Bracket failed, …".
# $count (number): how many are not shown, for example 2.
drawing-more-gaps = { $count ->
    [one] And 1 more in what the views show.
   *[other] And { $count } more in what the views show.
}

# Label of what is picked in Dimension, where the ends of a section line cannot be followed.
drawing-cut-piece = Part of a section line

# Error when changing the unit of a drawing would make two tolerance limits read alike.
# $dimension: the dimension as written on the sheet, or its position in the list, for example 3.
# $sheet: the name of the sheet, for example Sheet 2.
drawing-equal-limits = Both limits of dimension { $dimension } on { $sheet } would read the same. Keep the current unit or edit the limits.

## A drawing in the review of a merge

# Name of a view or a note where the drawing has several sheets, to find it.
# $name: the name of the view or the note, for example Front.
# $sheet: the name of its sheet, for example "Sheet 2".
drawing-on-sheet = { $name } on { $sheet }

# Name of a dimension of a view in the review of a merge. A click on its row selects the dimension.
# $view: the name of the view, for example Front or "Front on Sheet 2".
drawing-dimension-in = Dimension in { $view }

# Name of a note on a sheet in the review of a merge, by its first words.
# $text: the start of its text, for example "Break all edges".
drawing-note-named = Note “{ $text }”

# Name of a parts list in the review of a merge.
# $view: the name of the view whose parts it lists, for example Front.
drawing-parts-list-of = Parts list of { $view }

# Label of the setting on which side of a view its side views lie, first or third angle.
drawing-projection-angle = Projection angle

# Name of the projection where the view from the right lies on the left, as used in Europe.
drawing-first-angle = First angle

# Name of the projection where the view from the right lies on the right, as used in America.
drawing-third-angle = Third angle

# Label of the unit in which a drawing writes its lengths.
drawing-length-unit = Length unit

# Label of the size of a sheet of paper, like A4. One word.
drawing-paper = Paper

# Name of a size of paper without a name of its own.
# $width: the width in millimeters, for example 300.
# $height: the height in millimeters, for example 420.
drawing-paper-size = { $width } x { $height } mm

# Label of the choice which way a sheet of paper lies, landscape or portrait. One word.
drawing-orientation = Orientation

# Name of a sheet of paper whose long side lies level. One word.
drawing-landscape = Landscape

# Name of a sheet of paper that stands upright. One word.
drawing-portrait = Portrait

# Label of the scale of a sheet or a view, like 1:2. One word.
drawing-scale-label = Scale

# State of the scale of a view that has none of its own.
drawing-scale-of-sheet = Same as the sheet

# State of the scale of a side view or a section, which belongs to another view and has no scale of
# its own.
drawing-scale-of-view = Same as its view

# Label of the title in the title block, the table with the name of the drawing. One word.
drawing-title = Title

# Label of the number of the drawing in its title block. One word.
drawing-title-number = Number

# Label of who made the drawing, in its title block. One word.
drawing-title-author = Author

# Label of the date in the title block. One word.
drawing-title-date = Date

# Label of a field of the title block in the review of a merge.
# $field: the name of the field, for example Author.
drawing-in-title-block = { $field } in the title block

# State of a field without a text. One word.
drawing-empty = Empty

# Label of the part or the assembly a view shows, in the review of a merge. One word.
drawing-model = Model

# Label of the side a view looks at its part from, like Front or Top. One word.
drawing-direction = Direction

# Label of where a view, a dimension, a note or a parts list lies on its sheet. One word.
drawing-position = Position

# Label of the side a side view looks at another view from, like Right side.
drawing-seen-from = Seen from

# Label of the distance between a side view and the view it belongs to. One word.
drawing-gap = Gap

# Label of the setting whether a view draws the lines behind the material, dashed.
drawing-hidden-lines = Hidden lines

# Label of the setting whether a view draws the edges where one face runs smoothly into the next.
drawing-tangent-edges = Tangent edges

# Label of the setting whether a view marks the middles of circles.
drawing-center-marks = Center marks

# Label of the setting whether a view draws the axes of holes and round parts.
drawing-center-lines = Center lines

# Label of the exploded view of an assembly that a view of a drawing shows, its parts pulled apart.
drawing-exploded-view = Exploded view

# State of a view of a drawing that shows the parts of its assembly together. One word.
drawing-assembled = Assembled

# Label of the setting whether a view shows one part of its assembly, in the review of a merge.
drawing-part-shown = Part shown

# Label of the setting whether a section leaves one part whole, in the review of a merge.
drawing-part-whole = Part left whole

# Label of the line a section cuts its model along.
drawing-cut-line = Cut line

# Label of what a dimension measures, like a length or a radius, in the review of a merge.
drawing-measurement = Measurement

# Name of a dimension that measures the shortest way between two edges. One word.
drawing-aligned = Aligned

# Name of a dimension that measures from left to right on the sheet. One word.
drawing-horizontal = Horizontal

# Name of a dimension that measures up and down on the sheet. One word.
drawing-vertical = Vertical

# Name of a dimension that measures the radius of a circle. One word.
drawing-radius = Radius

# Name of a dimension that measures the diameter of a circle. One word.
drawing-diameter = Diameter

# Name of a dimension that measures the angle between two edges. One word.
drawing-angle = Angle

# Label of how many decimals a dimension shows. One word.
drawing-decimals = Decimals

# Label of the text of a note, or of the own text of a dimension. One word.
drawing-text = Text

# State of a setting the app works out itself, such as how many decimals a dimension shows. One word.
drawing-automatic = Automatic

# State of a parts list that lies in its usual place, right above the title block.
drawing-above-title-block = Above the title block

# Label of where the circle with one number of a parts list lies, in the review of a merge.
# $number: the number in the circle, for example 3.
drawing-position-of-number = Position of number { $number }

# State of a setting that is on, in the review of a merge. One word.
drawing-yes = Yes

# State of a setting that is off, in the review of a merge. One word.
drawing-no = No
