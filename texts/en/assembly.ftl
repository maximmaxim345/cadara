### Texts of the Assembly workspace, in which parts are placed and held together by joints: the menu and
### notices of a placed part, and what the app says when it refuses an edit. A placed part shows beside
### others, and its shape is changed either in a tab of its own or in place, where it sits. The texts
### about a number stand under its field in a narrow dialog and can wrap.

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

# Error under the field of the tilt of a Ball joint, or of the most it may tilt. The tilt is the angle
# between the two halves of the joint.
# $least: the smallest angle, for example 0°.
# $most: the largest angle, for example 180°.
assembly-tilt-range = Enter an angle from { $least } to { $most }.

# Error under the field of the least angle or distance a joint may move to. The value typed is above the
# most it may move to, which is set in the field "Maximum" beside it.
# $most: the maximum with its unit, for example 90° or 20 mm.
assembly-limit-above-maximum = Enter at most the maximum, { $most }.

# Error under the field of the most angle or distance a joint may move to. The value typed is below the
# least it may move to, which is set in the field "Minimum" beside it.
# $least: the minimum with its unit, for example 10° or 5 mm.
assembly-limit-below-minimum = Enter at least the minimum, { $least }.

# Error under the row of a parameter of the assembly being renamed. The new name would make a formula too long.
# $name: the name before, for example width.
assembly-parameter-too-long = Renaming “{ $name }” would make a formula too long. Try a shorter name.

# Error under the row of a parameter of the assembly being renamed. A parameter is a value with a name.
# A part made in the assembly reads this one, and has one of the new name itself, which it would read
# from then on.
# $part: the name of the part, for example Bracket.
# $name: the new name as typed, for example width.
assembly-parameter-own = { $part } has its own parameter “{ $name }”.

# Error under the row of a parameter the user adds or renames in a part made in the assembly. One place
# where the part stands has a value of its own, a formula with the typed name, which so far means the
# parameter of the assembly. It would mean the part's from then on, so the part can't take the name.
# $instance: the name of the part where it stands, for example Leg 2.
# $name: the name as typed, for example gap.
assembly-name-read-by-instance = { $instance } reads the parameter “{ $name }” of the assembly.

# Notice after deleting a parameter of the assembly did nothing. Deleting one writes its value into each
# formula that reads it, and here those would get longer than the app keeps.
# $name: the name of the parameter, for example width.
assembly-parameter-stays = Couldn't delete “{ $name }”. Replacing it with its value would make a formula too long. Simplify the formulas that use it first.

# Notice after deleting a parameter of the assembly did nothing. A sketch in a part made in the assembly
# reads it, and the sizes in that sketch contradict each other, so there is no shape to keep.
# $name: the name of the parameter, for example width.
# $part: the name of the part, for example Bracket.
assembly-parameter-unsolved = “{ $name }” stays, a sketch in { $part } reads it and its sizes contradict each other.

# Notice in the Export and 3D print dialogs, above their fields. A joint holds two parts together.
# $joint: the name of the joint or of a link between two joints, for example "Revolute 1".
# $why: why it fails, one or more sentences, for example "Both snaps of this joint are on the same part."
assembly-gap-joint = { $joint } fails, so parts may stand in the wrong place in the file. { $why }

# Notice in the same dialogs. A pattern repeats a part in a row or a circle.
# $pattern: the name of the pattern, for example "Pattern 1".
# $why: why it fails, one or more sentences, for example "The parts this pattern copies are gone or could not be placed."
assembly-gap-pattern = { $pattern } fails, so its copies will be missing from the file. { $why }

# Notice in the same dialogs. An assembly can place another one and set its joints to positions of
# their own, here to ones the joints can't hold.
# $part: the name of the placed assembly, for example "Hinge 2".
# $why: which joint fails and what helps, more than one sentence, for example "Hinge can't hold at 90°. Change its position."
assembly-gap-positions = Parts of { $part } may stand in the wrong place in the file. { $why }

# Notice in the same dialogs. A number is typed as a formula, such as "width / 2", that can't be
# worked out, so the value from before stands in for it.
# $name: the name of the part, joint or pattern with the formula, for example "Leg 2".
# $why: what is wrong with the formula, one or more sentences, for example "There is no parameter width."
assembly-gap-input = { $name } keeps an old value, so parts may stand in the wrong place in the file. { $why }

# Notice in the same dialogs. The place a joint held on to is gone, and it took the nearest one.
# "Joints" is the panel that lists the joints and marks this one.
# $joint: the name of the joint, for example "Revolute 1".
assembly-gap-snap = { $joint } may hold in the wrong place. Check it in Joints before you make the file.

# Notice in the same dialogs. The axis a pattern runs along is gone, and it took the nearest one.
# "Parts" is the panel that lists the parts and patterns and marks this one.
# $pattern: the name of the pattern, for example "Pattern 1".
assembly-gap-axis = { $pattern } may follow the wrong axis. Check it in Parts before you make the file.

# Notice in the same dialogs, below up to three others like "Revolute 1 fails, …". "Parts" and
# "Joints" are panels that list the parts and joints and mark what is wrong.
# $count (number): how many are not shown, for example 2.
assembly-more-gaps = { $count ->
    [one] And 1 more, see the marked rows in Parts and Joints.
   *[other] And { $count } more, see the marked rows in Parts and Joints.
}

# Hint on the disabled Export and 3D print tools when all bodies are hidden inside placed assemblies.
assembly-show-part-inside = Show a part inside a placed assembly first
