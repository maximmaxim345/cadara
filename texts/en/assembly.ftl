### What the app says when it refuses an edit of an assembly in the app for designing 3D parts. An
### assembly is a document that places parts and holds them together by joints. The texts about a
### number stand under its field in a narrow dialog and can wrap.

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

# Error under the row of a parameter of the assembly being renamed. Many formulas read it, and they would
# get longer than the app keeps with the new name in them.
# $name: the name before, for example width.
assembly-parameter-too-long = Too many values use “{ $name }” for a name this long. Enter a shorter one.

# Error under the row of a parameter of the assembly being renamed. A parameter is a value with a name.
# A part made in the assembly reads this one, and has one of the new name itself, which it would read
# from then on.
# $part: the name of the part, for example Bracket.
# $name: the new name as typed, for example width.
assembly-parameter-own = { $part } has its own parameter “{ $name }”.

# Notice after deleting a parameter of the assembly did nothing. Deleting one writes its value into each
# formula that reads it, and here those would get longer than the app keeps.
# $name: the name of the parameter, for example width.
assembly-parameter-stays = “{ $name }” stays, too many values use it to write its value into each.

# Notice after deleting a parameter of the assembly did nothing. A sketch in a part made in the assembly
# reads it, and the sizes in that sketch contradict each other, so there is no shape to keep.
# $name: the name of the parameter, for example width.
# $part: the name of the part, for example Bracket.
assembly-parameter-unsolved = “{ $name }” stays, a sketch in { $part } reads it and its sizes contradict each other.
