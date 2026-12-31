### The fields for numbers in the dialogs of an app for designing 3D parts: their labels, their units,
### and what the app says about a value it does not take. A part is made of steps, such as Extrude,
### Fillet or Hole, and each step has a dialog with the numbers that shape it. The dialog is a narrow
### panel beside the 3D view, on a phone it is as wide as the screen. A label stands to the left of its
### field on the same line, so it is best 2 words or fewer.
###
### The user types a number, a number with a unit ("5 mm"), a formula ("10 / 2") or the name of a
### parameter, which is a value of the document with a name of its own. The examples in the errors, such
### as "0.5 mm" and "45 deg", are typed as they stand, with a point and with these units, in every
### language.

## Labels of the fields, in the order of the steps that have them

# Label of the field for how far something goes into or out of the material: how far the step Extrude
# pulls a flat outline into a solid, or how deep a drilled hole is.
fields-depth = Depth

# Label of the field for the size of a rounded edge, in the step Fillet. The radius is half of the
# diameter.
fields-radius = Radius

# Label of the field for the radius at the start of a rounded edge, in the step Fillet. It takes the
# place of "Radius" when the edge is rounded more at one end than at the other. "End radius" is the
# field for the other end.
fields-start-radius = Start radius

# Label of the field for the radius at the far end of a rounded edge, in the step Fillet, where the edge
# is rounded more at one end than at the other. "Start radius" is the field for the other end.
fields-end-radius = End radius

# Label of the field "Radius" in an error about one set of edges in the step Fillet, before a colon and
# what is wrong. Edges in one set share a radius, and the sets are numbered. In the English sentence
# "radius" is the field, so it is small.
# $set: the number of the set, for example 2.
fields-set-radius = Set { $set } radius

# Label of the field "Start radius" in an error about one set of edges in the step Fillet, before a
# colon and what is wrong. Edges in one set share their radii, and the sets are numbered.
# $set: the number of the set, for example 2.
fields-set-start-radius = Set { $set } start radius

# Label of the field "End radius" in an error about one set of edges in the step Fillet, before a colon
# and what is wrong. Edges in one set share their radii, and the sets are numbered.
# $set: the number of the set, for example 2.
fields-set-end-radius = Set { $set } end radius

# Label of the field for a length measured along something: how much a cut off edge loses on each face
# (step Chamfer), how far faces move (step Move face), or how much of its path a shape follows (step
# Sweep).
fields-distance = Distance

# Label of the field for how much a cut off edge loses on the second of its two faces, in the step
# Chamfer. It stands below "Distance", the field for the first face.
fields-distance-2 = Distance 2

# Label of the field for how thick a wall, a rib, a plate, a sheet or a lid is.
fields-thickness = Thickness

# Label of the field for the width of something round, measured through its center: a hole, a coil, a
# pipe or a thread.
fields-diameter = Diameter

# Label of the field for an angle, where the dialog makes clear which: how far a shape turns around an
# axis (step Revolve), how far the copies spread around one (step Pattern), how steep a cut off edge
# is (step Chamfer), how far a plane or a sheet is tilted.
fields-angle = Angle

# Label of the field for how far a revolved shape also turns the other way, in the step Revolve. It
# stands below "Angle", the field for the first way.
fields-second-angle = Second angle

# Label of the field for how far something lies from what it was made from: a plane from another plane, a
# sketch from its plane, a face from where it was, or a part from what it was aligned to.
fields-offset = Offset

# Label of the field for how many pieces the step Pattern makes in all, the first one included. A
# pattern repeats a shape in a row or around an axis.
fields-count = Count

# Label of the field for how many rows a pattern has along its second direction, in the step Pattern. It
# stands below "Count", the field for the first direction.
fields-count-2 = Count 2

# Label of the field for how far one piece of a pattern is from the next, in the step Pattern.
fields-spacing = Spacing

# Label of the field for how far one row of a pattern is from the next along its second direction, in
# the step Pattern. It stands below "Spacing", the field for the first direction.
fields-spacing-2 = Spacing 2

# Label of the field for how far a body turns around the X axis, in the step Move. X, Y and Z are the
# three directions of space and keep their letters.
fields-rotate-x = Rotate X

# Label of the field for how far a body turns around the Y axis, in the step Move. X, Y and Z are the
# three directions of space and keep their letters.
fields-rotate-y = Rotate Y

# Label of the field for how far a body turns around the Z axis, in the step Move. X, Y and Z are the
# three directions of space and keep their letters.
fields-rotate-z = Rotate Z

# Label of the field for how wide something is: a picture that lies in the 3D view as a reference, a
# bent sheet, or a gear along its axis.
fields-width = Width

# Label of the field for how far a picture is turned in its plane. The picture lies in the 3D view as a
# reference to draw over.
fields-rotation = Rotation

# Label of the field for how well a picture covers what is behind it, from 0 (not visible) to 100 percent
# (nothing shows through). The picture lies in the 3D view as a reference to draw over.
fields-opacity = Opacity

# Label of the field for the diameter of a counterbore, in the step Hole. A counterbore is a wider,
# flat step at the top of a hole, in which the head of a screw disappears. One of the longest labels.
fields-counterbore-diameter = Counterbore diameter

# Label of the field for the depth of a counterbore, in the step Hole. A counterbore is a wider, flat
# step at the top of a hole, in which the head of a screw disappears.
fields-counterbore-depth = Counterbore depth

# Label of the field for the largest diameter of a countersink, in the step Hole. A countersink is a
# cone at the top of a hole, in which the head of a flat screw lies flush. One of the longest labels.
fields-countersink-diameter = Countersink diameter

# Label of the field for how wide the cone of a countersink opens, in the step Hole. A countersink is a
# cone at the top of a hole, in which the head of a flat screw lies flush.
fields-countersink-angle = Countersink angle

# Label of the field for the angle of the cone at the bottom of a hole, which the tip of a drill leaves
# there, in the step Hole.
fields-tip-angle = Tip angle

# Label of the field for how far the center of a hole is from the first edge the user picked to place
# it, in the step Hole.
fields-from-edge-1 = From edge 1

# Label of the field for how far the center of a hole is from the second edge the user picked to place
# it, in the step Hole.
fields-from-edge-2 = From edge 2

# Label of the field for how far a hole in a round wall is from the end of that cylinder, in the step
# Hole.
fields-from-end = From end

# Label of the field for where on a round wall a hole sits, as an angle around the axis of that
# cylinder, in the step Hole.
fields-angle-around = Angle around

# Label of the field for how much the walls of a pulled shape lean, so it gets narrower or wider on its
# way, in the steps Extrude and Sweep.
fields-taper-angle = Taper angle

# Label of the field for how far an outline turns around its path while it follows it, in the step
# Sweep.
fields-twist-angle = Twist angle

# Label of the field for how much of its path an outline follows, as a share of the whole path from 0 to
# 100, in the step Sweep.
fields-percent = Percent

# Label of the field for how many times a coil goes around its axis, in the step Coil. A coil is a
# shape like a spring.
fields-revolutions = Revolutions

# Label of the field for how far a coil or a thread climbs along its axis in one turn, in the steps Coil
# and Thread. The word of mechanics, not of sound.
fields-pitch = Pitch

# Label of the field for how high something is: a coil from its start to its end (step Coil), or the
# letters of a text in a sketch.
fields-height = Height

# Label of the field for how thick the wire of a coil is, in the step Coil. The section is the shape the
# wire has where it is cut across.
fields-section-size = Section size

# Label of the field for how far the lip of a lid reaches into the box, in the step Lid. The lip is the
# rim below the lid that keeps it in place.
fields-lip-height = Lip height

# Label of the field for how thick the lip of a lid is, in the step Lid. The lip is the rim below the lid
# that keeps it in place.
fields-lip-thickness = Lip thickness

# Label of the field for the space left free between two parts so that they fit: between a lid and its
# box (step Lid), or around a body that is cut out of another (step Combine).
fields-gap = Gap

# Label of the field for how far the small bump that holds a lid closed sticks out, in the step Lid. The
# lid snaps onto the box with it.
fields-snap-size = Snap size

# Label of the field for the radius on the inner side of a bend in sheet metal.
fields-inside-radius = Inside radius

# Label of the field for how long something is: a flange, which is a strip bent up from the edge of a
# sheet, or the part of a rod or hole that gets a thread.
fields-length = Length

# Label of the field for how much of the edge a flange leaves free at its start, in the step Flange. A
# flange is a strip bent up from the edge of a sheet.
fields-start-inset = Start inset

# Label of the field for how much of the edge a flange leaves free at its end, in the step Flange. A
# flange is a strip bent up from the edge of a sheet.
fields-end-inset = End inset

# Label of the field for how wide a relief is, in the step Flange. A relief is a small cut beside a bend
# in sheet metal, so that the metal does not tear there.
fields-relief-width = Relief width

# Label of the field for how deep a relief is, in the step Flange. A relief is a small cut beside a bend
# in sheet metal, so that the metal does not tear there.
fields-relief-depth = Relief depth

# Label of the field for the space two bent walls of sheet metal leave open where they meet at a corner.
fields-corner-gap = Corner gap

# Label of the field for the size of the reliefs, in the step that turns a solid into sheet metal. A
# relief is a small cut beside a bend, so that the metal does not tear there. It is as wide as deep.
fields-relief = Relief

# Label of the field for how strongly a loft follows the faces it starts from, in the step Loft. A loft
# is a smooth shape between two or more outlines. The weight is a factor, not a mass.
fields-start-weight = Start weight

# Label of the field for how strongly a loft follows the faces it ends at, in the step Loft. A loft is a
# smooth shape between two or more outlines. The weight is a factor, not a mass.
fields-end-weight = End weight

# Label of the field for how many times as large a body gets, in the step Scale. 2 makes it twice as
# large.
fields-scale-factor = Scale factor

# Label of the field for the width of a hole with six sides, measured from one flat side to the one
# across, in the step Hole. Wrenches are named by this width.
fields-across-flats = Across flats

# Label of the field for the width of a hole that is round but for one flat side, in the step Hole. It is
# measured from the flat side to the round side across. The motor shafts that fit it are called D
# shafts.
fields-across-flat = Across flat

# Label of the field for how far a gear is turned around its center, in the step Gear. It is an angle, so
# that the teeth of two gears meet.
fields-turn = Turn

# Label of the field for how many teeth a gear has, in the step Gear.
fields-teeth = Teeth

# Label of the field for the module of a gear, in the step Gear: the size of its teeth, as gears are
# named by. It is the diameter divided by the number of teeth, and no part of a program.
fields-module = Module

# Label of the field for how thick a ring gear or a rack is behind its teeth, in the step Gear. The back
# is the solid side without teeth.
fields-back = Back

# Label of the field for the little free space that lets two parts move in each other: between the teeth
# of two gears (step Gear), or between a screw and its nut (step Thread). It has nothing to do with
# playing an animation.
fields-play = Play

# Label of the field for a dimension the user put on a sketch, a length or an angle, in an error before a
# colon and what is wrong. It also names what changed where two versions of a document are compared.
fields-dimension = Dimension

## Shorter labels beside an arrow in the 3D view

# Label in the small box beside the arrow that changes the diameter of a counterbore in the 3D view. The
# dialog says "Counterbore diameter", but the box has little room.
fields-box-bore = Bore

# Label in the small box beside the arrow that changes the depth of a counterbore in the 3D view. The
# dialog says "Counterbore depth", but the box has little room.
fields-box-bore-depth = Bore depth

# Label in the small box beside the arrow that changes the largest diameter of a countersink in the 3D
# view. The dialog says "Countersink diameter", but the box has little room.
fields-box-sink = Sink

## Units

# Name of a unit of length, in the menu that chooses the unit of a document, on a button in the box App
# settings and in the history of the document.
fields-millimeters = Millimeters

# Name of a unit of length, in the menu that chooses the unit of a document, on a button in the box App
# settings and in the history of the document.
fields-centimeters = Centimeters

# Name of a unit of length, in the menu that chooses the unit of a document, on a button in the box App
# settings and in the history of the document.
fields-meters = Meters

# Name of a unit of length, in the menu that chooses the unit of a document, on a button in the box App
# settings and in the history of the document.
fields-inches = Inches

# Name of a unit of angles, in the menu that chooses the unit of a document and in the history of the
# document.
fields-degrees = Degrees

# Name of a unit of angles, in the menu that chooses the unit of a document and in the history of the
# document.
fields-radians = Radians

# Label at the right end of the fields "Count" and "Teeth", in the place where other fields show a unit
# such as mm. It says that the number counts all pieces, the first one included. One very short word.
fields-suffix-total = total

# Label at the right end of the field "Revolutions", in the place where other fields show a unit such as
# mm. A turn is one time around the axis. One very short word.
fields-suffix-turns = turns

## A typed value the field does not take. It shows below the field, and in the status lines of the
## dialog after the label and a colon.

# Error about a field for a length, when the typed one is longer than any model. 1 km is one kilometer.
fields-too-long = Enter a length of at most 1 km.

# Error about the fields Depth, Spacing and Spacing 2, when the typed value is 0 or no number.
fields-hint-not-zero = Enter a length other than 0, like 10 or 5 mm.

# Error about a field for a size, such as Radius or Thickness, when the typed value is 0, below 0 or no
# number.
fields-hint-above-zero = Enter a length above 0, like 2 or 0.5 mm.

# Error about the field Gap, when the typed value is below 0, too small to make or no number.
fields-hint-gap = Enter 0 for no gap, or a length from 0.001 mm up, like 0.2 mm.

# Error about the fields Start inset and End inset, when the typed value is below 0 or no number.
fields-hint-inset = Enter 0 or a length above it, like 5 mm.

# Error about the field for the angle of a bend in sheet metal, when the typed value is out of the range
# or no number. Both numbers are in degrees.
fields-hint-bend-angle = Enter an angle from 2 to 170, like 90 or 45 deg.

# Error about the field Revolutions, when the typed value is out of the range or no number.
fields-hint-revolutions = Enter a number of turns above 0 and up to 100, like 5 or 2.5.

# Error about the field Scale factor, when the typed value is out of the range or no number. 25.4 is
# the factor from inches to millimeters.
fields-hint-factor = Enter a factor from 0.001 to 1000, like 2 or 25.4.

# Error about the fields Countersink angle and Tip angle, when the typed value is out of the range or no
# number. Both numbers are in degrees.
fields-hint-cone-angle = Enter an angle from 30 to 170, like 90 or 118 deg.

# Error about the field for the angle of a cut off edge in the step Chamfer, when the typed value is out
# of the range or no number. 180 itself is not taken. Both numbers are in degrees.
fields-hint-chamfer-angle = Enter an angle from 1 to under 180, like 45 or 30 deg.

# Error about the field Opacity, when the typed value is out of the range or no number. The share is in
# percent.
fields-hint-opacity = Enter a share from 0 to 100, like 50.

# Error about the field Percent, when the typed value is out of the range or no number.
fields-hint-percent = Enter a number above 0 and up to 100, like 50.

# Error about the field for the angle of a shape turned around an axis or of a pattern around one, when
# the typed value is 0, above 360 degrees or no number.
fields-hint-angle = Enter an angle up to 360, like 90 or 180 deg.

# Error about the field Second angle in the step Revolve, when the typed value is above 360 degrees or no
# number.
fields-hint-second-angle = Enter an angle up to 360, like 90 deg.

# Error about a field for how far something is turned either way, when the typed value is out of the
# range or no number. Both numbers are in degrees.
fields-hint-turn = Enter an angle from -360 to 360, like 45 or -30 deg.

# Error about the field Taper angle, when the typed value is out of the range or no number. Both numbers
# are in degrees.
fields-hint-taper = Enter an angle from -89 to 89, like 5 or -10 deg.

# Error about the field for how much faces lean in the step Draft, when the typed value is 0, out of the
# range or no number. Both numbers are in degrees.
fields-hint-draft = Enter an angle from -89 to 89 other than 0, like 3 or -5 deg.

# Error about a field for a position or a distance that takes any length, when the typed value is no
# number.
fields-hint-any-length = Enter a length, like 10 or -5 mm.

# Error about a field for a rotation that takes any angle, when the typed value is no number.
fields-hint-any-angle = Enter an angle, like 90 or -45 deg.

# Error about the field Twist angle, when the typed value is out of the range or no number. Both numbers
# are in degrees, 100 turns either way.
fields-hint-twist = Enter an angle from -36000 to 36000, like 90 or -360 deg.

# Error about the fields Start weight and End weight, when the typed value is out of the range or no
# number. The weight is a factor, not a mass.
fields-hint-weight = Enter a weight from 0.01 to 20, like 1 or 2.5.

# Error about the fields Count and Count 2 of the step Pattern, when the typed value is below 2, not
# whole or no number.
fields-hint-count = Enter a whole number from 2 up, like 3.

# Error about the fields Count and Count 2 of the step Pattern, when the typed number is above 10000.
fields-hint-count-most = Enter a whole number from 2 to 10000, like 3.

# Error about the fields Count and Count 2 of the step Pattern, when each number is fine but both
# multiplied are above 10000. An instance is one piece of the pattern.
fields-hint-counts-together = Both counts make over 10000 instances. Enter a smaller count.

# Error about the field Teeth of a gear, when the typed value is out of the range or no number.
fields-hint-teeth = Enter a whole number from 8 to 200, like 20.

# Error about the field Teeth of a ring gear, which has its teeth on the inside, when the typed value is
# out of the range or no number.
fields-hint-ring-teeth = A ring takes a whole number from 20 to 200, like 40.

# Error about the field Module of a gear, the size of its teeth, when the typed value is out of the range
# or no number. Both numbers are in millimeters.
fields-hint-module = Enter a length from 0.5 to 20, like 2 mm.

# Error about the field Play of a gear, when the typed value is below 0 or no number.
fields-hint-play = Enter a length from 0 up, like 0.4 or 0.2 mm.

# Error about the field Play of a thread, when the typed value is out of the range or no number. Both
# numbers are in millimeters.
fields-hint-thread-play = Enter a length from 0 to 1, like 0.15 mm.

# Error about a dimension of a sketch that takes its value from a parameter, when that value is 0 or
# below. It shows after the label "Dimension" and a colon.
fields-hint-dimension = Enter a value above 0.

## What is wrong with a formula or a parameter. A parameter is a value of the document with a name, which
## the user types in place of a number.

# Error below a field whose text the app can't read, such as "5 +".
fields-invalid = This is not a number or expression.

# Error below a field whose text has a name no parameter has.
# $name: the typed name, for example "wall".
fields-unknown-name = There is no parameter “{ $name }”.

# Error about a field that took its value from a parameter somebody deleted.
# $name: the name the parameter had, for example "wall".
fields-parameter-gone = The parameter { $name } is gone. Type a value or another parameter.

# Error about a parameter whose own formula leads back to it, so it has no value.
# $name: the name of the parameter, for example "wall".
fields-cycle = Parameter “{ $name }” depends on itself.

# Error about a field for a length, when the typed formula gives something else, such as an angle or an
# area.
fields-not-a-length = This is not a length.

# Error about a field for an angle, when the typed formula gives something else, such as a length.
fields-not-an-angle = This is not an angle.

# Error about a field for how many of something there are, when the typed formula gives something else,
# such as a length.
fields-not-a-count = This is not a count.

# Error about a field for a share in percent, when the typed formula gives something else, such as a
# length.
fields-not-a-share = This is not a share.

# Error about the field Revolutions, when the typed formula gives something else, such as a length.
fields-not-turns = This is not a number of turns.

# Error about the field Scale factor, when the typed formula gives something else, such as a length.
fields-not-a-factor = This is not a factor.

# Error about a value that takes the place of a parameter in one inserted part, when it is of another
# kind than the parameter, such as a length for an area.
fields-not-the-same-kind = This is not the same kind of value.

# Error about a formula that divides a number by 0, such as "5 / 0".
fields-divides-by-zero = This divides by zero.

# Error about a formula with a unit in the number it divides by, such as "10 / 2 mm". "(10 / 2) mm" is
# the right way to type it and stays as it is.
fields-unit-in-divisor = Put the unit on the whole value, like (10 / 2) mm.

# Error about a formula with far too many parentheses inside each other.
# $most (number): how many are allowed, for example 256.
fields-too-nested = This has more than { $most } parentheses inside each other.

## Where on a part something was picked. A part is joined to another at such a point. In the chip of a
## picked point it follows the name of the part and a colon, as in "Lid: face center". In English it starts
## with a small letter for that reason.

# Name of a point to join a part at: the middle of a flat face.
fields-face-center = face center

# Name of a point to join a part at: the middle of a sphere, a face as round as a ball.
fields-sphere-center = sphere center

# Name of a point to join a part at: the middle of a round edge, such as the rim of a hole.
fields-circle-center = circle center

# Name of a point to join a part at: the middle of a straight edge.
fields-edge-midpoint = edge midpoint

# Name of a line to join a part at: the line through the middle of a round wall, such as that of a hole or
# a shaft.
fields-cylinder-axis = cylinder axis

# Name of a point to join a part at: the middle of one end of a round wall, such as the mouth of a hole or
# the tip of a shaft.
fields-cylinder-end = cylinder end

# Name of a point to join a part at: a corner, where edges meet.
fields-corner = corner

# Name of a point to join a part at: the point of the part where its X, Y and Z are 0.
fields-origin = origin

# Notice in the dialog that joins two parts, beside the switch Flip, and in that of the step Move. A peg
# of one part went into a hole of the other by itself, up to where it stops. Flip turns it out again.
fields-seated = Seated in the hole

## Why a joint has no place any more. A joint holds two parts of an assembly together at a picked point,
## a snap, on each. The part was changed since, or the point does not fit.

# Error about a joint: the face it was picked on is no longer there.
fields-snap-face-gone = The face this joint used is no longer in the part. Pick the snap again.

# Error about a joint: the edge it was picked on is no longer there.
fields-snap-edge-gone = The edge this joint used is no longer in the part. Pick the snap again.

# Error about a joint: the corner it was picked on is no longer there. A vertex is a corner, where edges
# meet.
fields-snap-vertex-gone = The vertex this joint used is no longer in the part. Pick the snap again.

# Error about a joint at the middle of a face that is no longer flat.
fields-snap-not-flat = A face snap needs a flat face. Pick another snap.

# Error about a joint at the middle of a round edge, when the edge is no longer a circle.
fields-snap-not-circular = A circle snap needs a circular edge. Pick another snap.

# Error about a joint at the axis of a round wall, when the face is no longer a cylinder or a cone.
fields-snap-not-round = An axis snap needs a cylindrical or conical face. Pick another snap.

# Error about a joint at the end of a round wall, when the face is no longer a cylinder.
fields-snap-not-cylinder = A cylinder end needs a cylindrical face. Pick another snap.

# Error about a joint at the middle of a sphere, when the face is no longer one.
fields-snap-not-sphere = A sphere center needs a spherical face. Pick another snap.

# Error about a joint at the middle of an edge that is no longer straight.
fields-snap-not-straight = An edge snap needs a straight edge. Pick another snap.

# Error about a joint at an edge, when the app does not know which of the faces beside the edge it lies
# on.
fields-snap-no-face = An edge snap needs the face it was picked on. Pick the snap again.

# Error about a joint at an edge of a face, when the two no longer touch.
fields-snap-not-touching = The edge this joint used no longer touches its face. Pick the snap again.

# Error about a joint at a point where the face has no direction, such as the tip of a cone.
fields-snap-no-direction = The face this joint used has no direction at the snap. Pick another snap.

# Error about a pattern in an assembly that puts a part into every hole like the one its joint is in,
# when the joint is in no hole.
fields-not-in-hole = The joint is not on a round hole. Move it to one of the holes.

# Error about a pattern in an assembly that puts a part into every hole like the one its joint is in,
# when that hole is no longer there.
fields-hole-gone = The hole this pattern starts from is gone. Edit its joint and pick another hole.

## Why the app leaves a step out of the model

# Error at a step of the Design tree and in its dialog: building it took so long that the app or the user
# stopped it. To build is to work out the shape of the model.
fields-step-stopped = This step was stopped and left out. Change a value in this step or an earlier one to try again.

# Error at a step of the Design tree and in its dialog: the part of the app that works out shapes, the
# modeling kernel, broke down over it.
fields-step-crashed = Hinagata couldn’t build this step after two tries and left it out. Change a value in this step or an earlier one to try again.

# Error at a step of the Design tree and in its dialog: the app ended while it built this step, maybe
# because of it. "Build again" is a button in a notice on the same page. To suppress a step is to turn
# it off and keep it.
fields-step-closed = Hinagata closed while building this step, so it is left out. Press Build again to try it once more, or edit, suppress or delete the step.

## Changes of what one user sees, as the history of a project names them

# Name of a change in the history of a project: the app kept from where the user looks at the model, to
# open the document the same way next time.
fields-change-save-view = Save view

# Name of a change in the history of a project: the user kept a section, a plane that cuts the model open
# to look inside.
fields-change-save-section = Save section

# Name of a change in the history of a project: the user removed a section, a plane that cuts the model
# open to look inside.
fields-change-remove-section = Remove section

# Name of a change in the history of a project: the user showed or hid a step or a part.
fields-change-visibility = Toggle visibility

# Name of a change in the history of a project: the user closed a folder in the Design tree, the list of
# the steps, so that its content is hidden.
fields-change-collapse-folder = Collapse folder

# Name of a change in the history of a project: the user opened a folder in the Design tree, the list of
# the steps, so that its content shows.
fields-change-open-folder = Open folder
