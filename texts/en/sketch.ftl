### The names of what a sketch in the app for designing 3D parts holds, and what its tools say. A sketch
### is a flat drawing of lines, arcs and other curves on a plane. Relations such as Parallel or
### Tangent hold them together. The names show in dialogs and in the notices above the bottom bar.

# Name of one item of a sketch: a straight line.
# $number: which one of its kind in the sketch, for example 2.
sketch-line = Line { $number }

# Name of one item of a sketch: a full circle.
# $number: which one of its kind in the sketch, for example 2.
sketch-circle = Circle { $number }

# Name of one item of a sketch: a part of a circle.
# $number: which one of its kind in the sketch, for example 2.
sketch-arc = Arc { $number }

# Name of one item of a sketch: a full ellipse.
# $number: which one of its kind in the sketch, for example 2.
sketch-ellipse = Ellipse { $number }

# Name of one item of a sketch: a part of an ellipse.
# $number: which one of its kind in the sketch, for example 2.
sketch-elliptical-arc = Elliptical arc { $number }

# Name of one item of a sketch: a smooth curve through points.
# $number: which one of its kind in the sketch, for example 2.
sketch-spline = Spline { $number }

# Name of one item of a sketch: a curve taken from an edge of the model.
# $number: which one of its kind in the sketch, for example 2.
sketch-curve = Curve { $number }

# Name of one item of a sketch: letters drawn in the sketch.
# $number: which one of its kind in the sketch, for example 2.
sketch-text = Text { $number }

# Name of one item of a sketch: an edge of the model drawn into the sketch.
# $number: which one of its kind in the sketch, for example 2.
sketch-projected-edge = Projected edge { $number }

# Name of one item of a sketch: a single point.
# $number: which one of its kind in the sketch, for example 2.
sketch-point = Point { $number }

# Name of one item of a sketch: curves copied to the other side of a line.
# $number: which one of its kind in the sketch, for example 2.
sketch-mirror = Mirror { $number }

# Name of one item of a sketch: copies of curves along a line.
# $number: which one of its kind in the sketch, for example 2.
sketch-linear-pattern = Linear pattern { $number }

# Name of one item of a sketch: copies of curves around a point.
# $number: which one of its kind in the sketch, for example 2.
sketch-circular-pattern = Circular pattern { $number }

# Name of one item of a sketch: copies of curves at a distance beside them.
# $number: which one of its kind in the sketch, for example 2.
sketch-offset = Offset { $number }

# Name of one item of a sketch: a regular polygon.
# $number: which one of its kind in the sketch, for example 2.
sketch-polygon = Polygon { $number }

# Name of one item of a sketch: a corner made round with an arc.
# $number: which one of its kind in the sketch, for example 2.
sketch-fillet = Fillet { $number }

# Name of one item of a sketch: a corner cut off with a line.
# $number: which one of its kind in the sketch, for example 2.
sketch-chamfer = Chamfer { $number }

# Name of the point where the two axes of a sketch cross.
sketch-origin = Origin

# Name of the horizontal axis of a sketch. X is the usual letter for it.
sketch-x-axis = X axis

# Name of the vertical axis of a sketch. Y is the usual letter for it.
sketch-y-axis = Y axis

# Name of the arm at a point of a spline. The user pulls the arm to bend the curve there.
# $point: the point the arm belongs to, for example Point 3.
sketch-arm = Arm of { $point }

# Name of the second end of an arm of a spline, across the point from the first.
# $arm: the name of the arm, for example Arm of Point 3.
sketch-arm-other-side = { $arm }, other side

# Name of a relation in a sketch: two points lie on one spot. Shows in notices and tips.
sketch-coincident = Coincident

# Name of a relation in a sketch: a line or two points lie level. Shows in notices and tips.
sketch-horizontal = Horizontal

# Name of a relation in a sketch: a line or two points stand upright. Shows in notices and tips.
sketch-vertical = Vertical

# Name of a relation in a sketch: the length between two points or a point and a line. Shows in notices and tips.
sketch-distance = Distance

# Name of a relation in a sketch: the radius of a circle or an arc. Shows in notices and tips.
sketch-radius = Radius

# Name of a relation in a sketch: how long the arm of a spline is. Shows in notices and tips.
sketch-arm-length = Arm length

# Name of a relation in a sketch: two lines run side by side. Shows in notices and tips.
sketch-parallel = Parallel

# Name of a relation in a sketch: two lines lie on one straight line. Shows in notices and tips.
sketch-collinear = Collinear

# Name of a relation in a sketch: two lines meet at a right angle. Shows in notices and tips.
sketch-perpendicular = Perpendicular

# Name of a relation in a sketch: the angle between two lines. Shows in notices and tips.
sketch-angle = Angle

# Name of a relation in a sketch: two lines are as long or two circles as large. Shows in notices and tips.
sketch-equal = Equal

# Name of a relation in a sketch: two pairs of points are as far apart. Shows in notices and tips.
sketch-equal-distance = Equal distance

# Name of a relation in a sketch: two curves touch without a corner. Shows in notices and tips.
sketch-tangent = Tangent

# Name of a relation in a sketch: a point stays on a curve. Shows in notices and tips.
sketch-point-on-curve = Point on curve

# Name of a relation in a sketch: two points mirror each other across a line. Shows in notices and tips.
sketch-symmetric = Symmetric

# Name of a relation in a sketch: a point stays in the middle of a line. Shows in notices and tips.
sketch-midpoint = Midpoint

# Name of a relation in a sketch: two circles share their center. Shows in notices and tips.
sketch-concentric = Concentric

# Name of a relation in a sketch: something stays where it is. Shows in notices and tips.
sketch-fix = Fix

# Name of one relation of a sketch among others of its kind.
# $name: what the relation is called, for example Vertical.
# $number: which one of its kind, for example 2.
sketch-numbered = { $name } { $number }

# Sentence part that lists names in a notice about a sketch, the last after "and".
# $names: all but the last, for example Line 1, Line 2.
# $last: the last one, for example Arc 1.
sketch-names = { $names } and { $last }

# Sentence part that lists names in a notice about a sketch when there are too many to show.
# $names: the first few, for example Line 1, Line 2, Line 3.
# $more: how many others there are, for example 5.
sketch-names-and-more = { $names } and { $more } more

# Notice after a change to a sketch was refused, since a curve would have no length left.
# $curve: the curve, for example Line 3.
sketch-collapses-curve = That would collapse { $curve }

# Notice after a change to a sketch was refused, since an area inside curves would vanish.
# $curves: the curves around the area, for example Line 1, Line 2 and Line 3.
sketch-collapses-region = That would collapse the region inside { $curves }

# Notice after a change to a sketch was refused, since a curve would turn back over a rounded corner.
# $curve: the curve, for example Line 3.
# $fillet: the rounded corner, for example Fillet 1.
sketch-folds-back = That would fold { $curve } back past { $fillet }

# Hint in a dialog of the sketch while Accept is off. Its relations and dimensions contradict each other.
sketch-over-defined = This conflicts with the sketch's constraints. Change or remove a conflicting constraint first.

# Error when trying to add a constraint to a sketch that already has conflicts.
sketch-existing-conflict = Some sketch constraints conflict. Change or remove one first.

# Notice when the sketch can name the constraints that a new one conflicts with.
# $names: the constraints, for example Distance 20 mm, Vertical 2.
sketch-conflict-with = This conflicts with { $names }. Change or remove a conflicting constraint first.

# Error above the buttons for the conflicting constraints in the Sketch dialog.
sketch-conflict-list = These constraints conflict. Change or remove one.

# Error for the angle of a sketch Chamfer with Size + angle. Neither endpoint is allowed.
sketch-chamfer-angle = Enter more than 0 deg and less than 180 deg, like 30 deg.

# Label of the box in the dialog of a pattern that holds the curves it copies.
sketch-field-curves = Curves

# Label of the box in the dialog of a pattern that holds the line the copies follow.
sketch-field-direction = Direction

# Label of the box in the dialog of a pattern that holds the line a second row of copies follows.
sketch-field-second-direction = Direction 2

# Label of the box in the dialog of a pattern that holds the point the copies go around.
sketch-field-center = Center

# Label of the box in the dialog of a mirror that holds the line the copies are reflected across.
sketch-field-mirror-line = Mirror line

# Hint in the Offset dialog of a sketch while it has nothing to copy yet. A region is an area inside curves.
sketch-pick-offset-curves = Pick the curves or regions to offset.

# Hint in the dialog of a pattern of a sketch while it has nothing to copy yet. A region is an area inside curves.
sketch-pick-pattern-curves = Pick the curves or regions to copy.

# Hint in the dialog of a linear pattern while the line its copies follow is missing.
sketch-pick-direction = Pick a line for the direction.

# Hint in the dialog of a circular pattern while the point its copies go around is missing.
sketch-pick-center = Pick the center point.

# Hint in the dialog of a mirror while its line is being picked.
sketch-pick-mirror-line = Pick the line to mirror across.

# Hint in the dialog of a mirror while Accept is off, since its line is missing.
sketch-needs-mirror-line = Pick the mirror line.

# Hint in the Offset dialog while Accept is off. A curve would shrink to nothing at this distance.
sketch-offset-too-large = The distance is too large for a curve.

# Hint in the Offset dialog while Accept is off. The curve would shrink to nothing at this distance.
# $curve: the curve, for example Arc 2.
sketch-offset-too-large-for = The distance is too large for { $curve }.

# Hint in the dialog of a pattern while Accept is off, since the sketch would hold more copies than allowed.
sketch-too-many-copies = The patterns of this sketch would make too many copies.

# Notice after a pick was refused, since the picked curve or point moves whenever the pattern's copies move.
# $field: the label of the box that refused it, for example Mirror line.
sketch-follows-copies = { $field } can't move with the copies this pattern makes.

# Notice after the line picked for one box of a pattern's dialog was refused. Curves is the label of another box.
# $field: the label of the box that refused it, for example Mirror line.
sketch-also-in-curves = { $field } can't also be in Curves. Remove it from Curves first.

# Notice after a line that is itself a copy was refused in a pattern's dialog.
# $field: the label of the box that refused it, for example Direction.
sketch-no-pattern-copy = { $field } can't be a pattern copy.

# Notice after a curve that is itself a copy was refused in a pattern's dialog.
sketch-copies-no-copies = A pattern's copies can't be copied again. Pick the curves they copy.

# Notice in the Offset dialog after letters were among the curves picked for it.
# $text: the text left out, for example Text 1.
sketch-text-left-out = Offset can't follow letters. { $text } is left out.

# Hint in the Fillet dialog of a sketch while Accept is off. The arc would be longer than the curve it trims.
# $curve: the curve, for example Line 2.
sketch-radius-too-large = The radius is too large for { $curve }.

# Hint in the Chamfer dialog of a sketch while Accept is off. The cut would be longer than the curve it trims.
# $curve: the curve, for example Line 2.
sketch-chamfer-too-large = The chamfer is too large for { $curve }.

# Hint in the Fillet dialog of a sketch while Accept is off, since no arc of this radius touches both curves.
sketch-radius-fits-nowhere = No radius of this size fits a corner.

# Hint in the Chamfer dialog of a sketch while Accept is off, since no cut of this size meets both lines.
sketch-chamfer-fits-nowhere = No chamfer of this size fits a corner.

# Notice after Fillet or Chamfer refused a sketch corner. Fillet is a tool of the 3D model too.
sketch-no-spline-corner = This doesn't work with a spline. Extrude it, then use { tools-fillet } or { tools-chamfer } on the edge of the solid.

# Notice after Fillet or Chamfer refused a sketch corner. Fillet is a tool of the 3D model too.
sketch-no-ellipse-corner = This doesn't work with an ellipse. Extrude it, then use { tools-fillet } or { tools-chamfer } on the edge of the solid.

# Notice after Fillet or Chamfer refused a sketch corner. Fillet is a tool of the 3D model too.
sketch-no-elliptical-arc-corner = This doesn't work with an elliptical arc. Extrude it, then use { tools-fillet } or { tools-chamfer } on the edge of the solid.

# Notice after Fillet or Chamfer refused a sketch corner. The curve comes from an edge of the model.
sketch-no-projected-corner = This doesn't work with a projected curve. Extrude it, then use { tools-fillet } or { tools-chamfer } on the edge of the solid.

# Notice after Fillet or Chamfer refused a sketch corner. The curve is a letter of a text.
sketch-no-text-corner = This doesn't work with text. Extrude it, then use { tools-fillet } or { tools-chamfer } on the edge of the solid.

# Notice after a corner was refused, since another fillet or chamfer already made it. Take control is a button.
# $fillet: the fillet or chamfer, for example Fillet 2.
sketch-corner-owned = { $fillet } owns this corner. Delete it or take control of it first.

# Notice after a corner of a polygon was refused. Take control is a button in the polygon's dialog.
# $polygon: the polygon, for example Polygon 1.
sketch-polygon-keeps-corners = { $polygon } keeps its corners. Double-click it and Take control to change them.
    .touch = { $polygon } keeps its corners. Double-tap it and Take control to change them.

# Notice after a corner of an offset was refused. The user can round the curves it copies instead.
# $pattern: the offset, for example Offset 1.
sketch-corner-of-offset = { $pattern } owns this corner. Fillet or chamfer the curves before offsetting them.

# Notice after a corner of a mirrored copy was refused. The user can round the curves it copies instead.
# $pattern: the mirror, for example Mirror 1.
sketch-corner-of-mirror = { $pattern } owns this corner. Fillet or chamfer the curves before mirroring them.

# Notice after a corner of a pattern's copy was refused. The user can round the curves it copies instead.
# $pattern: the pattern, for example Linear pattern 1.
sketch-corner-of-pattern = { $pattern } owns this corner. Fillet or chamfer the curves before patterning them.

# Notice after a corner was refused that a pattern made of edges of the model, which a sketch can't round.
# $pattern: the pattern, for example Offset 1.
sketch-corner-of-projected-pattern = { $pattern } owns this corner of projected edges. Extrude the sketch, then fillet or chamfer the edge.

# Hint in the Fillet and the Chamfer dialog of a sketch while no corner is picked yet.
sketch-pick-corners = Pick corners or the two curves meeting there.

# Notice after a dimension was not deleted, since a fillet needs it. Take control turns the fillet into plain curves.
# $fillet: the fillet, for example Fillet 2.
sketch-radius-owned = The radius belongs to { $fillet }. Delete it or take control of it.

# Notice after a dimension was not deleted, since a chamfer needs it. Take control turns the chamfer into plain curves.
# $fillet: the chamfer, for example Chamfer 2.
sketch-angle-owned = The angle belongs to { $fillet }. Delete it or take control of it.

# Notice after a dimension was not deleted, since a chamfer needs it. Take control turns the chamfer into plain curves.
# $fillet: the chamfer, for example Chamfer 2.
sketch-distance-owned = The distance belongs to { $fillet }. Delete it or take control of it.

# Hint in the Move dialog of a sketch while nothing is picked yet. A point is a dot the curves end at.
sketch-pick-what-moves = Pick the curves and points to move.

# Hint in the Move dialog of a sketch while its distance, angle and scale are all unchanged. A handle is an arrow in the view.
sketch-set-the-move = Drag a handle or type a distance, an angle or a scale.

# Hint in the Move dialog of a sketch while its numbers put everything back where it is, as a full turn does.
sketch-moves-nothing = This leaves the selection where it is. Type other numbers.

# Hint in the Move dialog of a sketch while Accept is off. Fixed is a relation that keeps something in place.
# $name: the fixed curve or point, for example Point 3.
sketch-fixed-holds = { $name } is fixed and holds the selection.

# Hint in the Move dialog of a sketch while Accept is off. The arc hangs on what moves but was not picked.
# $arc: the arc, for example Arc 1.
sketch-arc-stays = { $arc } cannot follow this move. Select it too, or move less.

# Hint in the Move dialog of a sketch while Accept is off. Copy is a check box in the dialog.
# $name: what is built on the copy, for example Parallel 2.
sketch-held-by-copy = { $name } needs a pattern copy that this move takes away. Delete it first, or tick Copy.

# Hint in the Move dialog of a sketch while Accept is off. An expression is a formula like width / 2. Copy is a check box in the dialog.
# $name: the dimension, for example Distance 20 mm.
sketch-follows-expression = { $name } follows an expression. Cancel and type a plain value into it first, or tick Copy.

# Hint in the Move dialog of a sketch while Accept is off, since the distance typed is far beyond what the app takes.
sketch-moves-too-far = This goes too far away. Type smaller numbers.

# Hint in the Move dialog of a sketch while Accept is off. It is about a factor that makes the drawing larger.
sketch-scales-too-large = This scale takes the sketch beyond 1 km. Type a smaller one.

# Hint in the Move dialog of a sketch while Accept is off: a refusal, made into a sentence.
# $refusal: what would happen, for example That would collapse Line 3.
sketch-refused = { $refusal }.

# State in the Move dialog of a sketch: relations and dimensions the copy won't have.
# $names: what is missing, for example Distance 20 mm and Fix 1.
sketch-copy-goes-without = The copy goes without { $names }.

# State in the Move dialog of a sketch: relations and dimensions that go once the user presses Accept.
# $names: what goes, for example Distance 20 mm and Fix 1.
sketch-move-removes = Accept removes { $names }.

# State in the Move dialog of a sketch: points the moved curves hung on and leave once the user presses Accept.
# $names: the points, for example Point 3 and Point 4.
sketch-move-lets-go = Accept takes the selection off { $names }.

# State in the Polygon dialog: what goes with the sides when their number gets smaller.
# $sides: the new number of sides, for example 4.
# $names: what goes, for example Distance 20 mm and Fillet 1.
sketch-sides-drop = Changing to { $sides } sides also removes { $names }.

# State in the Polygon dialog: a mirror goes, since its line is a side that a smaller number of sides drops.
# $sides: the new number of sides, for example 4.
# $name: the mirror, for example Mirror 1.
sketch-sides-drop-mirror-line = Changing to { $sides } sides removes { $name } because its mirror line disappears.

# State in the Polygon dialog: a pattern goes, since the line it follows is a side that a smaller number of sides drops.
# $sides: the new number of sides, for example 4.
# $name: the pattern, for example Linear pattern 1.
sketch-sides-drop-direction = Changing to { $sides } sides removes { $name } because the side that sets its direction disappears.

# State in the Polygon dialog: a pattern goes, since the line its second row follows is a side that a smaller number of sides drops.
# $sides: the new number of sides, for example 4.
# $name: the pattern, for example Linear pattern 1.
sketch-sides-drop-second-direction = Changing to { $sides } sides removes { $name } because the side that sets its second direction disappears.

# State in the Polygon dialog: a pattern goes, since the point it goes around is a corner that a smaller number of sides drops.
# $sides: the new number of sides, for example 4.
# $name: the pattern, for example Circular pattern 1.
sketch-sides-drop-center = Changing to { $sides } sides removes { $name } because the corner at its center disappears.

# State in the Text dialog of a sketch: a letter the font can't draw.
# $font: the name of the font, for example Sans.
# $letter: the letter and its code, for example ☃ (U+2603).
sketch-font-lacks-letter = { $font } has no letter { $letter }. It is left out.

# State in the Text dialog of a sketch: letters the font can't draw.
# $font: the name of the font, for example Sans.
# $letters: the letters and their codes, for example ☃ (U+2603) and ☂ (U+2602).
sketch-font-lacks-letters = { $font } has no letters { $letters }. They are left out.

# Hint in the Text dialog of a sketch while its text is empty.
sketch-type-text = Type the text.

# Error after a font file was refused. It follows a sentence saying that the file can't be used.
sketch-font-view-only = Its maker allows it only for viewing and printing, and a project carries its fonts to everyone who opens it.

# Error after a font file was refused. It follows a sentence saying that the file can't be used.
sketch-font-forbidden = Its maker doesn't allow passing it on, and a project carries its fonts to everyone who opens it.

# Notice after a line was deleted that a text stood on, which is gone too. Undo is the button.
# $names: the texts, for example Text 1 and Text 2.
sketch-deleted-with-line = Deleted { $names } with the line below. Undo brings both back.

# Notice after an arc or a spline was deleted that a text stood on, which is gone too. Undo is the button.
# $names: the texts, for example Text 1 and Text 2.
sketch-deleted-with-curve = Deleted { $names } with the curve below. Undo brings both back.

# Notice after an edit of a sketch took something along that the user did not pick.
# $what: the tool or thing that did it, for example Trim.
# $names: what is gone, for example Distance 12 mm and Linear pattern 1.
sketch-removed = { $what } removed { $names }

# Notice after a delete in a sketch took something along that the user did not pick.
# $what: what the user deleted, for example Fillet 1.
# $names: what is gone with it, for example Distance 12 mm and Linear pattern 1.
sketch-deleting-removed = Deleting { $what } removed { $names }

# Notice that joins two sentences about the same delete.
# $removed: what went along, for example Deleting Line 1 removed Distance 12 mm.
# $others: what else there is to tell, for example Copies belong to Mirror 1. Edit or delete the pattern.
sketch-removed-and = { $removed }. { $others }

# Sentence part in the notice "Deleting the fillets removed Distance 12 mm": several rounded corners.
sketch-the-fillets = the fillets

# Sentence part in the notice "Deleting the lost edges removed Distance 12 mm": edges the model no longer has.
sketch-the-lost-edges = the lost edges

# Sentence part in the notice "Deleting the selection removed Distance 12 mm": everything that was selected.
sketch-the-selection = the selection

# Notice after a copy a pattern made was left out of an edit, since it follows the curves it copies.
# $pattern: the pattern, for example Circular pattern 1.
sketch-copies-belong-to = Copies belong to { $pattern }. Edit or delete the pattern.

# Tip after one side of a polygon was deleted, which took the whole polygon. Take control is a button in its dialog.
sketch-delete-single-sides = Take control in its dialog first to delete single sides.

# Notice after one side of a polygon was deleted, which took the whole polygon. Take control is a button in its dialog.
# $polygon: the polygon, for example Polygon 1.
sketch-deleted-whole = Deleted { $polygon } whole. Take control in its dialog first to delete single sides.

# Notice when Extend in a sketch would break a constraint or the end would move back.
sketch-extend-blocked = The constraints keep this end from reaching the next curve.
