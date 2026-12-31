### Texts of the Assembly workspace, in which parts are placed and joined. A placed part shows
### beside others, and its shape is changed either in a tab of its own or in place, where it sits.

# Button and menu entry of a placed part. It opens the tools that change the shape of this part
# where it sits, while the parts around it stay in view. Three short words.
assembly-edit-in-place = Edit in place

# Button and menu entry of a placed part. It opens the document of the part in a tab of its own. One
# short word.
assembly-open = Open

# Button and menu entry of a part that lies inside an assembly placed in this one. It opens the
# document of that assembly in a tab of its own.
# $name: the name of the assembly, for example "Gearbox".
assembly-open-named = Open { $name }

# Hint in small print under the greyed entry "Edit in place" of a placed assembly, also shown for a
# moment at the bottom. Only a part can be edited in place, also one that lies in the assembly. About 30
# letters fit on a line.
# $name: the name of the assembly, for example "Gearbox".
assembly-edit-part-of = Pick a part of { $name } to edit it in place

# Hint in small print under the menu entry "Edit in place" of a copy. A pattern places copies of a part
# in a row or a circle, and they have the shape of that part, the original.
# $name: the name of the original, for example "Bolt".
assembly-edits-original = Edits the original, { $name }

# Notice after a double click on a copy a pattern places. The part it is a copy of is open to be changed
# now, and may lie elsewhere in the view.
# $copy: the name of the copy, for example "Bolt #3".
# $name: the name of the original, for example "Bolt".
assembly-edits-original-of = { $copy } is a copy, so this edits the original, { $name }.

# Hint in small print under the greyed menu entry "Edit in place", while a dialog with the buttons
# Accept and Cancel is open.
assembly-dialog-first = Accept or cancel the open dialog first

# Notice after the user wanted to see a part selected while a tool without the buttons Accept and
# Cancel, like Measure, has its panel open and takes the clicks. Nothing was selected.
assembly-tool-first = Close the open tool first

# Notice after a part was selected that the user hid before, so nothing lights up in the view.
# $name: the name of the part, for example "Bolt 2".
assembly-selected-hidden = { $name } is selected, but hidden

# Menu entry of a part in the view. It opens a list of everything that lies under the pointer, also
# faces, edges and assemblies, to select one of them instead.
assembly-select-other = Select other
