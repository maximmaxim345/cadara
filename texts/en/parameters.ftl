### What the app says about a row of the panel Parameters in the app for designing 3D parts. A
### parameter is a value of the document with a name of its own, such as "width" with the value 10 mm.
### Number fields and other parameters read it by that name. The user types its name and its value into
### one row. The panel is narrow, and a text about a field stands under it and can wrap.

# Error under the row of a parameter whose name is empty.
parameters-name-missing = Enter a name.

# Error under the row of a parameter whose name is a unit, such as mm or deg, which can't name a
# parameter.
# $name: the name as typed, for example mm.
parameters-name-is-unit = “{ $name }” is a unit.

# Error under the row of a parameter whose name has a space or another sign that names can't have, or
# starts with a digit. The sign _ is the underscore on the keyboard.
parameters-name-malformed = Use letters, digits and _, not starting with a digit.

# Error under the row of a parameter whose name another one of the document has.
# $name: the name as typed, for example width.
parameters-name-taken = There already is a parameter “{ $name }”.

# Error under the row of a parameter being renamed. Many formulas read it, and they would get longer
# than the app keeps with the new name in them.
# $name: the name before, for example width.
parameters-name-too-long = Too many values use “{ $name }” for a name this long. Enter a shorter one.

# Error under the row of a parameter without a value. "10 mm" is typed as it stands.
parameters-value-missing = Enter a value, like 10 mm.

# Notice after deleting a parameter did nothing. Deleting one writes its value into each formula that
# reads it, and here those would get longer than the app keeps.
# $name: the name of the parameter, for example width.
parameters-stays = “{ $name }” stays, too many values use it to write its value into each.
