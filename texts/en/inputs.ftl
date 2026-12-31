## What the dialog of a step asks for while an input it needs is empty. An input is a field filled by
## clicking on the model, a sketch or the Design tree.
##
## Every text shows in the status block of the dialog, most as the reason why the step can't be
## accepted yet. There is room for two lines.

# Hint in the Extrude dialog while no profile is picked. A region is a closed area of a sketch, a face
# is a flat side of a body.
inputs-extrude-profiles = Pick the regions or faces to extrude.

# Hint in the Extrude dialog after its Extent was set to To face, until the face it ends on is picked.
inputs-extrude-end-face = Pick the face or plane to extrude up to.

# Notice in the Extrude dialog after the Flip button was pressed, which runs the extrude the other way.
# The extrude ends on the next body, and there is none on that side. Flip is the label of the button.
inputs-extrude-flip-meets-no-body = The profile meets no body the other way, so Flip changes nothing.

# Notice in the Extrude dialog after the Flip button was pressed, which runs the extrude the other way.
# The extrude ends on the next body, and a part of the profile would run past it on that side.
inputs-extrude-flip-misses-body = Part of the profile misses the body the other way, so Flip changes nothing.

# Hint in the Revolve dialog while no profile is picked. A region is a closed area of a sketch.
inputs-revolve-profiles = Pick the regions to revolve.

# Hint in the Revolve dialog while the line the regions turn around is empty.
inputs-revolve-axis = Pick the axis to revolve around.

# Hint in the Fillet dialog while it has no edges. A fillet rounds an edge.
inputs-fillet-edges = Pick the edges to round, or faces for all their edges.

# Hint in the Fillet dialog when one of several sets of edges, each with a radius of its own, is empty.
# $set (number): which of the sets it is, counted from 1, for example 2.
inputs-fillet-set = Pick the edges of set { $set }, or remove the set.

# Hint in the Chamfer dialog while it has no edges. A chamfer cuts an edge off at an angle.
inputs-chamfer-edges = Pick the edges to chamfer, or faces for all their edges.

# Hint in the Shell dialog while no face is picked. Shell hollows a body out and leaves the picked faces
# off, so the hollow is open there.
inputs-shell-faces = Pick the faces to leave open.

# Hint in the Hole dialog while the hole has no place.
inputs-hole-centers = Pick a flat face, a cylinder or sketch points for the hole.

# Hint in the Hole dialog while its field From edges takes clicks. The hole then keeps its distance to
# the edges.
inputs-hole-references = Pick up to two straight edges to place the hole from.

# Hint in the Hole dialog after its Extent was set to To face, until the face it ends on is picked.
inputs-hole-end-face = Pick the face or plane to drill to.

# Notice after a click on a round face while the Hole dialog makes a hexagon or a D shaft, two of its
# hole types. A D shaft is round with one flat side.
inputs-hole-pocket-face = Hexagon and D shaft are for flat faces. Pick a flat face, or another type.

# Notice after a click on a face the Hole dialog can't drill into, neither flat nor a cylinder. The
# point is one the user draws in a sketch.
inputs-hole-other-face = Hole takes flat faces and cylinders. For another face, sketch a point on a plane and pick that point.

# Hint in the Pattern dialog while it copies steps and none is picked. A step is one entry of the
# Design tree, such as a hole.
inputs-pattern-features = Pick a face of each step to copy.

# Hint in the Pattern dialog while it copies bodies and none is picked.
inputs-pattern-bodies = Pick the bodies to copy.

# Hint in the dialog of a mirror, a reference image or a datum while its field Plane takes clicks.
inputs-plane = Pick the plane.

# Hint in the Pattern dialog of a linear pattern while its field Direction takes clicks.
inputs-pattern-direction = Pick the direction to pattern along.

# Hint in the Pattern dialog of a linear pattern while its field Direction 2 takes clicks. The second
# direction makes rows of the copies along the first.
inputs-pattern-second-direction = Pick the direction the rows run along.

# Hint in the Pattern dialog of a circular pattern while its field Axis takes clicks.
inputs-pattern-axis = Pick the axis to pattern around.

# Hint in the Sweep dialog while no profile is picked. A region is a closed area of a sketch, which the
# sweep moves along a path.
inputs-sweep-profiles = Pick the regions to sweep.

# Hint in the Sweep dialog while it has no path.
inputs-sweep-path = Pick the path to sweep along.

# Hint in the Sweep dialog after its guide rail was turned on, until one is picked. The guide rail is a
# second curve that turns or scales the profile on its way.
inputs-sweep-guide-rail = Pick the guide rail.

# Hint in the Loft dialog while it has too few sections. A loft joins several shapes into one body, a
# region is a closed area of a sketch. Point is the point drawn in a sketch.
inputs-loft-sections = Pick at least two sections: a region per sketch, or a sketch's Point at either end.

# Hint in the Loft dialog while a loft closed to a ring has fewer than three sections.
inputs-loft-closed-sections = Pick at least three sections for a closed loft, a region per sketch in their order around the ring.

# Hint in the Loft dialog while its field Centerline takes clicks.
inputs-loft-centerline = Pick a centerline for the loft to follow.

# Hint in the Combine dialog while the body that stays is not picked.
inputs-combine-target = Pick the body to keep.

# Hint in the Combine dialog once the body that stays is picked, until another is.
inputs-combine-tools = Pick the other bodies.

# Hint in the Move dialog while no body is picked.
inputs-move-body = Pick a face of the body to move.

# Hint in the Move dialog while it aligns a body and its field From is empty.
inputs-move-from = Pick a face or round edge of the body to move.

# Hint in the Move dialog while it aligns a body and its field To is empty.
inputs-move-to = Pick where it goes: a face, a round edge or a plane.

# Hint in the Scale dialog while no body is picked.
inputs-scale-bodies = Pick the bodies to scale.

# Hint in the Scale dialog while it scales from a vertex and none is picked. A vertex is a corner.
inputs-scale-vertex = Pick the vertex that stays in place.

# Hint in the Split dialog while no body is picked.
inputs-split-bodies = Pick the bodies to split.

# Hint in the Split dialog while what cuts the bodies is not picked.
inputs-split-splitter = Pick the plane or face to split with.

# Hint in the Draft dialog while no face is picked. Draft tilts faces so that a molded part comes out of
# its mold. It is not a first version.
inputs-draft-faces = Pick the faces to tilt.

# Hint in the Draft dialog while its plane is empty. The faces keep their place where they cross it.
inputs-draft-neutral = Pick the neutral plane.

# Hint in the Rib dialog while it has no curve. A rib is a thin wall that stiffens a part.
inputs-rib-curve = Pick a sketch curve for the rib.

# Hint in the Coil dialog while it has no axis. A coil is a spring or another shape wound around an axis.
inputs-coil-axis = Pick the axis for the coil.

# Hint in the Coil dialog while its Section is Sketch and no region is picked.
inputs-coil-profiles = Pick the profile for the coil.

# Hint in the Gear dialog while its field Center takes clicks. A gear is a wheel with teeth.
inputs-gear-center = Pick a flat face, round edge or sketch point for the gear.

# Hint in the Thread dialog while no face is picked. The thread is the one of a screw.
inputs-thread-faces = Pick the side of a rod or the wall of a hole.

# Hint in the Lid dialog while no rim is picked. The rim is the flat edge around the opening of a hollow
# body, which the lid closes.
inputs-lid-rim = Pick the flat rim around an opening.

# Hint in the Thicken dialog while no face is picked. Thicken makes a plate out of faces.
inputs-thicken-faces = Pick the faces to thicken.

# Hint in the Offset face dialog while no face is picked.
inputs-offset-face-faces = Pick the faces to push in or pull out.

# Hint in the Move face dialog while no face is picked.
inputs-move-face-faces = Pick the faces to move.

# Hint in the Move face dialog while it moves faces and has no direction.
inputs-move-face-direction = Pick the direction to move the faces along.

# Hint in the Move face dialog while it turns faces and has no axis.
inputs-move-face-axis = Pick the edge or axis to turn the faces around.

# Hint in the Delete face dialog while no face is picked.
inputs-delete-face-faces = Pick the faces to delete.

# Hint in the Flange dialog while it has no edges. A flange is a wall bent up from the edge of a metal
# sheet.
inputs-flange-edges = Pick the edges of the sheet to bend flanges up at.

# Hint in the Contour flange dialog while it has no curve. It makes a bent metal sheet along the curve.
inputs-contour-flange-curve = Pick a sketch curve for the sheet.

# Hint in the Convert to sheet dialog while it has no face. It makes a bent metal sheet out of a hollow
# body with flat walls.
inputs-convert-face = Pick the face that stays in place. The edges to bend come from it.

# Hint in the Convert to sheet dialog while its field Edges takes clicks. Ripped open means that the
# sheet is cut apart along the edge.
inputs-convert-edges = Pick the edges to bend, the others are ripped open.

## Datum: a helper plane, axis or point, made from other geometry.

# Hint in the Datum dialog of a plane midway between two or an axis where two planes meet.
inputs-datum-second-plane = Pick the second plane.

# Hint in the Datum dialog of an axis.
inputs-datum-axis-along = Pick what the axis runs along: an edge, sketch line or face.

# Hint in the Datum dialog of a point where two lines cross, while the first is empty.
inputs-datum-first-line = Pick the first of two lines that cross.

# Hint in the Datum dialog of a point where a line meets a plane, while the line is empty.
inputs-datum-line-through-plane = Pick the line that runs through the plane.

# Hint in the Datum dialog of a plane through a line and a point, while the line is empty.
inputs-datum-line-of-plane = Pick the line the plane goes through.

# Hint in the Datum dialog of a plane at an angle, while the axis it turns about is empty.
inputs-datum-angle-axis = Pick the axis the plane turns about.

# Hint in the Datum dialog of a point where two lines cross, once the first line is picked.
inputs-datum-second-line = Pick the line that crosses the first one.

# Hint in the Datum dialog of an axis through two points, until both are picked.
inputs-datum-two-points = Pick two points: corners, sketch points or round edges.

# Hint in the Datum dialog of a plane through three points, until all are picked.
inputs-datum-three-points = Pick three points: corners, sketch points or round edges.

# Hint in the Datum dialog of a point on another one. A round edge gives its center.
inputs-datum-point = Pick a corner, sketch point or round edge.

# Hint in the Datum dialog of a plane through a line and a point, once the line is picked.
inputs-datum-point-off-line = Pick a point off the line: a corner, sketch point or round edge.

# Hint in the Datum dialog of a plane that touches a cylinder.
inputs-datum-cylinder = Pick the round face the plane touches.
