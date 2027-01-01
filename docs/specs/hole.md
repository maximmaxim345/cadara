# Hole

Status: in 0.1.

Scope: the Hole step, Fusion's Hole for a first release. A hole drills
round holes, or hexagon and D shaped pockets, into the bodies of a part
without a sketch and a cut extrude:
one hole placed by a click on a flat face and held by distances to edges,
one on a cylinder held by a distance and an angle, or several holes on the
points of a sketch. Simple, counterbore and countersink holes, to a depth,
to a face or through everything, with a flat or angled drill tip.

Builds on: drafts, value boxes and drag handles (ux-core.md section 2.4),
pick fields and the preview (design-panel.md), sketch planes and face
frames (sketch.md).

## What the user does

1. Hole sits in the Create group after Convert to sheet, in the toolbar and the
   tool gallery. It is greyed with "Make a body first" while the part has
   no body. It has no key: H already shows and hides the selected Design
   tree row.
2. A flat face or a cylinder selected before Hole takes the hole at the spot
   where it was clicked, like in Fusion, so select a face, press Hole and type
   the diameter is all it needs. The suggestion bar offers "Hole" for a flat
   face. Without a selected face the dialog opens with its Centers field
   picking. So it does for a face selected without a click on it (with a box),
   for a face of another shape and for several, with a notice "Click the spot
   on a face where the hole goes". Clicking a flat face places the hole where
   the click lands and ends picking there, so the handle shows. A click on a
   cylinder does the same ("On a round face" below).
   A face holds one hole for each step, so a further click on it changes
   nothing, and under Centers the dialog says "One hole for each step. Press
   Accept, then Hole again for the next." while the hole sits on a face.
   Picking again from the field, a click on a face
   moves the hole there, also onto another face. Clicking a point of a shown
   sketch (a line end, a circle center, a point, drawn or projected) adds a
   hole there (`Hole::points`, following the points), and each further point
   of the same sketch adds one more, a second click on a
   point takes its hole away. A point of another sketch, or a face click
   after sketch points, starts over with that pick. The picked points show
   as dots, and the holes preview while Centers picks, picked on the model
   before the hole like Fillet's Edges, without the handle and its value
   box, which could cover the next point. Editing a placed hole opens with
   no field picking. From edges is optional, item 3 says when it picks on its own.
   A click on or right beside a circular edge places the hole at its center
   on the flat face it bounds, and so does a circular edge selected before
   Hole opens, for which the suggestion bar offers "Hole at center"
   (`picking.md`, Pick modes, says which clicks take the edge). That
   hole follows the edge (`Hole::concentric`): when its boss moves or grows,
   the hole stays at its center, and so do the copies of a pattern, also
   once a wall cuts the edge into arcs. The Centers field then reads "Center
   of a round edge" and the edge draws picked while the dialog is open. A
   click on the face or a sketch point lets go of it. The rim of a hole that
   drills at sketch points stands for its sketch point: the field takes that
   point, reads "1 point" and the hole follows the point, since the rim would
   pass to the next hole once a point before it is taken away
   (`BuiltModel::round_seat`). Where a hole at
   the point would not drill into the clicked face from there, like on the
   far side of a through hole, and on the rim of a patterned copy of such a
   hole, the hole is placed at the center and stays there, reading "1 point
   on a face". Selected sketch circles or arcs place a hole at each of
   their centers (`Preselection`).
3. A hole on a face has a From edges field under More options (`steps.md`),
   and while that is closed its dialog says "Set the size. Pick straight edges
   to place it.", or "Set the size. More options places it from edges." once
   the field doesn't pick. The field reads
   "Optional, pick straight edges" while empty. It takes up to
   two straight edges, picked in the view, and each adds a number, "From
   edge 1" and "From edge 2": the distance from the edge to the hole
   center, across the face, starting at the distance the center has. With
   one edge the center keeps its place along the edge, with two it sits
   where both distances meet. A click on a face picks none of its edges
   (`Inbox::single_edges`). A click on a picked edge removes it, a third
   edge replaces the second. Once a face holds the hole, From edges picks on
   its own while it is empty, also while More options is closed, as a click on
   an edge has nothing else to do then (`edges_next`), so the two clicks after
   the face place the hole. The first of them opens More options, since a set
   distance is never hidden, and closing More options before it ends the
   picking. The handle and its box stay. It doesn't for a hole at the center of
   a round edge, which an edge would let go of. The first edge picked for a
   hole that follows a round edge lets go of that one, and the distance counts from where the
   hole is. A new click elsewhere on the same face keeps the references at
   the distances the new point has. A click that takes a round edge drops
   them, also on the same face, and so does a click on another face. A
   sketch point as the center takes the field away. A distance typed as an
   expression stays with its edge: when edge 1 is removed, edge 2's
   expression moves to "From edge 1", and the expression of a removed or
   replaced edge is dropped. Distances are above
   0, so the center keeps its side of each edge (`held_center`), also when
   the part gets smaller and an edge passes the spot that was clicked
   (`settled_center`, see What is stored). The edges
   pick with the preview on and on the model before the hole, like
   Fillet's Edges, and while the dialog is open they draw picked with a
   line from each to the center (`Inbox::held_picks`,
   `guide_lines`).
4. Type: Simple, Counterbore or Countersink, and under them Hexagon or
   D shaft, as segment buttons. Item 10 is about the last two.
   Counterbore adds "Counterbore diameter" and "Counterbore depth",
   Countersink adds "Countersink diameter" and "Countersink angle". A type
   picked first starts its numbers from the hole diameter (1.8 times wider,
   counterbore as deep as the hole is wide but at most half its depth,
   countersink 90 degrees). A To face or All hole's depth is known only
   once it builds, so its counterbore starts as deep as the hole is wide,
   and a short To face hole may show "The counterbore must be shallower
   than the hole." until a face further off is picked or a shallower
   counterbore depth is typed.
5. Extent: Distance, To face or All (through all), like Fusion's Distance,
   To and All. Distance shows "Depth", measured from the face to where the
   drill's tip starts, like Fusion, with a drag handle along the hole's axis
   and a value box like Extrude's depth. To face shows an End face field in
   the Depth row that picks one face or datum plane and ends picking,
   and greys the Bottom row, and leaving To face picks into the field the
   dialog opens with. The caption of a greyed row says why: "Bottom, for a
   hole with a distance". Each hole then runs from its center along the
   drilling direction to where its axis meets that flat face's or datum's plane
   and ends flat there, so a hole drills to the floor of a pocket or through to
   a face behind a gap. An End face an earlier step split into pieces still
   gives its plane (`naming.md` section 13). A curved
   face ends the hole on the face itself, like Extrude's To face (`sketch.md`
   section 7), and the bottom takes the face's shape, a pocket's too, so a hole into a tunnel
   opens into it and one across a shaft leaves no material on the far side.
   Where the border of the face runs through the hole and the next face joins
   it smoothly there, as at the edge of a fillet or on an imported wall made
   of two halves, the hole ends on both. A hole that still meets the face only
   in part fails. A hole that has gone through no material when it first meets
   the curved face, as one drilled from beside or on top of a round shaft
   does, goes on to where it meets the face again, and one that meets it only
   once ends there and removes nothing, with a warning. Pressing To face
   before a face is picked keeps the old extent until the pick, and Finish
   waits for it ("Pick the face or plane to drill to."), like Extrude's To
   face. All goes through
   every body in the drilling direction and greys the Bottom row, Depth
   reading "Through all" and Tip angle "No tip", so the rows below keep
   their place.
6. Bottom, under More options: Flat or Pointed, for Distance. For To face and
   All both are greyed and neither shows as pressed. A new hole starts Pointed with a tip
   of 118 degrees, like Fusion's default drill point. Pointed adds
   "Tip angle", typed, and Flat ends the hole on a flat floor. Switching
   Type, Extent or Bottom away and back keeps what the draft held
   (`PartWorkspace::drafted_before`).
7. The hole drills into the face, or against the sketch plane's normal.
   Flip beside Depth (or End face for To face) drills the other way,
   along the face normal (`Hole::drill`). A hole saved before holes drilled
   one way and one an assistant made with `through_hole` go through everything
   on both sides of their plane. Their dialog keeps that, with All pressed and
   Depth reading "Both ways", until Flip or a new place makes the hole go one
   way. Their counterbore or countersink goes on the side Flip says.
8. Size, between Type and Diameter, sizes the hole for something bought. The
   rows of a simple custom hole run Type, Size, Diameter, Extent,
   Depth with Flip and More options. The short sheet on an upright phone opens through
   the numbers below Extent, up to the sheet's height limit. A hexagon has
   Across flats in the place of Diameter. The
   list of Size opens under the field at the size the hole has, with Custom
   first and then the sizes of one group, each with the diameter it gives.
   Where the window ends below, it opens above the field, and where neither
   side has room for it, like on a phone held sideways, it takes the height
   of the larger side and scrolls there to its last size.
   The tabs over the
   list choose the group: Screw, metric screws from M1.6 to M36, Insert,
   heat-set inserts from M2 to M5 named by thread and length like
   "M3 x 5.7", Wood, wood screws from 3 to 6 mm, and Nut, hexagon nuts from
   M2 to M8. A D shaft has a list of shafts without tabs. The rest of this
   item is about metric screws, items 9 and 10 about the others.
   Picking a metric screw shows Fit and Threaded under Size, side by side
   where they fit on an upright phone. Fit chooses the clearance, Close,
   Normal or Loose, or Tap drill for the hole a coarse thread is cut into.
   A custom diameter with a thread keeps Threaded and the controls for a
   printable thread. A size picked first is Normal. Picking a size fills
   Diameter, and for a Counterbore or
   Countersink the recess that takes the head of a socket head or a socket
   countersunk screw flush, dropping the expressions of the numbers it fills
   (`StepTool::size_edits`), also when the size it has is picked again. Another
   fit changes only Diameter, so a typed recess stays. The type switched to
   Counterbore or Countersink later starts at the recess of the size. Another
   diameter, typed or dragged, or an expression for it turns the size back
   into Custom (`Hole::set_diameter`), while the other numbers never do.
   The line under Size names the standards the numbers come from, and only
   for numbers that have the value of the table: "ISO 273. Counterbore
   changed by hand." after another counterbore diameter, "Diameter differs
   from ISO 273." for a hole saved before a table was corrected. A size whose
   head has no standard recess starts it from the hole diameter like a custom
   hole, and the line says so.
   In a new hole whose Depth nobody typed or dragged, a size or type whose
   recess is as deep as the hole or deeper makes the hole twice as deep as
   the recess, 21.2 mm for a counterbored M10, and a smaller recess later
   brings the first Depth back (`StepTool::unchosen_depth`). A Depth typed,
   dragged or saved before stays.
   While the list is open it takes the keys: digits mark the first size they
   start, so `8` finds M8 and `1` `2` M12, the arrows move the mark, Tab
   goes to the next group and Shift+Tab to the one before, Enter picks the
   marked size, and Esc closes the list and nothing else, like a press
   outside. A group the hole's size is not in marks nothing until a key
   does, so Enter there changes nothing. Space on Size opens the list with
   the keyboard, and Tab goes on from Size once it is closed. The next new
   hole of the session starts as the last one accepted (`LastHole`): with its
   Type and the numbers of the recess, its size and fit, its thread and All
   when it went through all. A hole to a distance starts at its first Depth
   again, and so does one after a hole to a face, since that face was a pick
   for the last hole. While the hole's Design tree row is
   selected the suggestion bar names its size under the step's name, like
   "M5, normal fit".
9. An insert fills Diameter with the hole its makers ask for and Depth with
   1 mm more than the insert is long, room for the plastic it pushes down.
   The Depth goes in place of a typed one and of its expression, since the
   length is what was picked, and a hole through all or to a face keeps its
   extent. A Depth changed after stays and keeps the size, and the line
   under Size says "Depth changed by hand." The first insert makes the hole
   a Simple one. A wood screw fills Diameter with its clearance hole, and
   the first one makes the hole a Countersink as wide as the screw's head,
   at 90 degrees. The type changed after stays with the next size of the
   same group. Both remove the thread and hide Threaded and Fit. A screw
   picked after an insert or nut brings the Depth from before it back, typed
   or not, with its expression (`StepTool::own_depth`), or twice the diameter
   in a hole saved with the insert. A Depth typed over the insert's stays.
10. A Hexagon takes a nut or a hexagon head, a D shaft the shaft of a motor
   or a knob. Both are pockets with a flat floor, so Bottom shows Flat, greyed
   with "Bottom, always flat for a hexagon or D". A Hexagon has "Across flats",
   "Depth" and "Angle", a D shaft "Diameter", "Across flat" (from the flat to
   the round side across), "Depth" and "Angle". Pressing Hexagon starts with
   the nut of the screw or insert the hole was sized for, else the one
   nearest to its diameter, and D shaft with the nearest shaft of its list.
   Picking a nut from any list makes the hole a Hexagon, 0.3 mm wider than
   the nut and 0.25 mm deeper, and picking a screw or insert in a Hexagon
   makes it round again. A shaft has 0.25 mm play on both numbers and leaves
   the Depth. Every number can be changed after, and another width or
   diameter, or a D's other "Across flat", makes the size Custom. Switching
   between a round type, Hexagon and D shaft and back, in any order, brings
   back the size, the thread, the numbers with their expressions and the
   Depth the draft had (`StepTool::reshaped`), unless another size was picked
   since: then Hexagon takes the nut of that screw, and a round type the
   screw of that nut, as for a saved nut pocket. The
   next new hole starts as the last pocket, at an Angle of 0, and a size
   without a depth then makes it twice as deep as it started wide. The Angle stays.
   At an Angle of 0 a flat runs along the longest straight edge of the face,
   of two as long the one nearer the face's horizontal, and along the
   horizontal on a face with round edges only. A pocket on sketch points
   takes the face under the sketch. It picks that edge when it is placed,
   moved to another point or made a pocket, and stays with it: the flat
   follows when the edge tilts or turns with the body or gets longer, also
   when another edge is the longest then (`Hole::along`). A D has its flat
   on the side away from the edge, so a half turn of the body turns it too.
   Once the edge is gone the pocket stands as it was placed and the step
   warns. The Angle turns every pocket of the step, typed or with a knob on
   an arc around the first one while Angle takes typing, from -360 to 360
   degrees.
   The pocket has no hole for the screw. Drill that first, then place a
   second Hole on its round edge and pick the nut: it stays centered on the
   screw hole and follows it.
11. Threaded, a checkbox under Fit or beside it, gives the hole the coarse thread of its
   screw and switches Fit to Tap drill (`Hole::set_threaded`). It shows for
   a metric size or a hole that already has a thread. The line under Size then names the
   thread, like "M5 x 0.8 thread", and so does the suggestion bar for a
   selected hole row. The model stays a plain hole: the view draws the
   thread as a right-hand helix on the wall and three quarters of a circle
   at the thread's outer diameter around each flat opening, the sign for a
   thread on a drawing (`crates/model-mesh/src/thread.rs`). The copies of a
   pattern and of an instance show it too, and so do a body that was moved
   or mirrored and the pieces of a split one. The copies a Pattern below a
   Move or Scale makes of a Hole above it show none, as their walls aren't
   named after the Hole. After a Scale the thread is drawn as much larger or
   smaller as the wall, with as many turns as before. The hole is then no M5
   any more: the names of the thread in the dialog and in the bar are those
   of the step, which still drills an M5 before the Scale. The ray traced
   view draws no lines and so no thread, and zoomed far out the lines of a
   small hole run together into a dark spot. A thread of over 100 turns
   skips some.
   Another size brings its own thread, a clearance fit takes the thread
   away. A typed or dragged diameter keeps it while the thread still fits, so
   a printed hole can be drilled a little wider, and switches Threaded off
   once it doesn't, in the undo step of the diameter, with a notice "Threaded
   is off now, M5 x 0.8 doesn't fit a 12 mm hole"
   (`PartWorkspace::drop_misfit_thread`). The next new hole is threaded like
   the last one. `Make printable` under it opens a Thread step that cuts the
   real thread (`thread.md`, From a hole).
12. Every number has its label and unit in the dialog. Diameter takes
   typing first, and Tab moves typing on to the next number like other
   steps. The drag handle and its value box sit on the number that takes
   typing (or is typed into, `ToolPreview::number_handles`,
   `Inbox::handle_number`), but not while Centers picks:
   an arrow across the hole for the diameters,
   along its axis for the depths, and across the face from the edge for
   "From edge" distances. A pocket's arrows run from its center to a flat,
   and its Angle is a knob on an arc. The value box names the number short where the
   dialog label is too long for it: "Bore", "Bore depth" and "Sink", and
   the distances "From edge 1" and "From edge 2" like the dialog. They
   stay while the hole fails on its sizes (a countersink narrower than the
   hole), so a drag can go back. The angles of a tip and a countersink have
   no handle. They are typed, from 30 to 170
   degrees, and another value shows "Enter 30 to 170 deg, like 118 deg."
13. The preview draws what the hole removes in red, like a cut extrude,
   with the helix of its thread.
14. Errors show in the dialog's status block. A missing face, sketch point
   or edge offers Pick again on its field.

## On a round face

A set screw in a collar, a cross pin through a shaft or a drain hole in a
tube starts on a cylinder. With Centers picking, a click on a cylinder, from
outside or on the wall of a round hole, places the hole there
(`Hole::cylinder`). It points straight at the cylinder's axis, and the
Centers field reads "1 point on a round face".

- Two numbers hold it in place of the From edges field, both in the dialog
  and with a handle in the view: "From end", the distance along the cylinder
  from one of its ends, and "Angle around". A click fills both from where it
  lands, the distance to 0.01 mm and the angle to 0.1 degrees. The distance
  counts from the end nearer to the click, shown by a line from that end to
  the hole. Another click moves the hole, also to another cylinder or onto a
  flat face, and replaces both numbers and their expressions.
- The end is where the face stops along the axis now. A chamfer or fillet
  before the hole moves the end to where the cylinder starts, and an end cut
  at a slant counts from its outermost point. A groove cut into the cylinder
  leaves the hole where it is: every piece left of the face counts, from the
  first to the last.
- The hole keeps to the end it was picked at however the shaft is turned. The
  click stores the face beside the cylinder at that end (`OnCylinder::rim`),
  and where that face lies decides which end counts and which way the angle
  runs. An extrude turned to its other side counts as turned too. When that
  face is gone, cut off or replaced by a slanted one, the end on the side the
  axis was picked on counts, and on a shaft now square to that the upper end,
  else the one toward +Y or +X. A face lost that way gives no warning, since
  the hole keeps its place until the shaft also turns by more than 90 degrees.
  A face that lies at both ends, like the round face of a shaft around a cross
  bore, doesn't tell them apart and is not stored. Such a hole goes by the side
  alone, so a recess or chamfer at one mouth leaves it at its own, and turning
  the shaft by more than 90 degrees moves it to the other one.
- The angle counts from the part's X direction laid across the axis, or from
  the part's Y direction where the axis runs within about 26 degrees of X,
  the same direction joint snaps take for the X of a cylinder
  (`snap::across`). It counts counterclockwise seen from above. For a lying
  cylinder that is seen from the +Y side, and for one along X from the +X
  side. The kernel's seam plays no part. The hole keeps the zero direction it
  was picked with (`OnCylinder::zero`), laid across the axis anew at every
  build. So 90 degrees stays the same side when the shaft grows, moves, tilts
  or gets another seam.
- The zero is laid out in the part, not on the shaft. A shaft turned about the
  zero direction takes the hole along. Turned any other way the hole keeps its
  end and its way round, but its angle counts from where the zero direction
  lies in the part, so it can come to another side of the shaft. A shaft
  turned until it runs along the zero direction counts from the direction a
  new click would take.
- One step places one hole this way, like on a flat face. A Circular pattern
  about the cylinder repeats it around, a Linear one along.
- From outside the hole points at the axis, from inside, like on the wall of a
  tube, away from it. Its depth counts from the point it is placed on.
- A counterbore or countersink counts from the lowest place of the face under
  its rim, so it is as deep as typed all round and the head of a screw sinks
  in whole (`walk::cylinder::Reach`). Outside the face falls away beside the
  hole, so that place is where the rim meets the sides, and in the middle the
  recess is deeper than typed. Inside, the wall beside the hole stands higher,
  so it is the point the hole is placed on. The hole itself has to go deeper
  than its recess does in the middle.
- A countersink has its typed diameter at that place. Outside its cone goes on
  widening up to the face, so the opening is wider than typed along the
  cylinder. Inside its walls go straight up from there, since a wider cone
  would cut the wall beside the screw.
- Distance, To face and All work as on a flat face. A hole to a depth or to a
  face that comes into a hollow around the axis at least half as wide as the
  hole ends at the axis, so a set screw hole never scars the far wall of a
  tube. Only All drills the other side. Where the depth would have reached
  it the dialog says so. A hollow goes on along the axis for at least the
  radius of the cylinder on one side, or up to its end without narrowing. A
  cross hole does not, so in a solid shaft a second hole through the same place
  drills as deep as typed.
- Another body in the way, like a bushing around the shaft, is drilled only
  behind the round face, the same as a body above a flat face stays whole. A
  shaft and a bushing that touch all round keep each other's holes apart, and
  All goes on through the far side of the bushing.
- Hexagon and D shaft are for flat faces. On a cylinder both types are greyed
  under "Type, hexagon and D shaft for flat faces", and the Size list has no
  Nut tab. With one of them chosen a click on a cylinder places nothing and
  says "Hexagon and D shaft are for flat faces. Pick a flat face, or another
  type." The step fails with the same text should such a hole end up on a
  cylinder.
- A cone, sphere or other curved face takes no hole. A click on one places
  nothing and says "Hole takes flat faces and cylinders. For another face,
  sketch a point on a plane and pick that point."
- A click beside a round edge that bounds a flat face takes the edge's
  center also on the cylinder's side (`picking.md`).

![A counterbore and a countersink on a shaft, cut open](images/hole-on-round-face.png)

## What the user sees, in errors and warnings

- "Pick a flat face, a cylinder or sketch points for the hole." while
  nothing is placed.
- "The round face the hole sits on is no longer in the model. Pick it
  again." and "The face the hole sits on is no longer a cylinder. Pick a
  flat face or a cylinder." (Pick again on Centers).
- "There is material over the hole, so no drill can reach it. Enter another
  distance or angle." for a hole on a cylinder whose numbers put it under a
  wider part of the body.
- "The hole is too wide for the round face it starts on. Enter a smaller
  diameter." when the hole, its counterbore or its countersink is as wide as
  the hollow whose wall it starts on, or wider.
- "The hole ends in the hollow. Pick All to drill the other side too." as a
  note, when a depth or an end face reaches past the axis of a hollow
  cylinder.
- "The counterbore must be wider than the hole. Enter a larger counterbore
  diameter." and the same for the countersink.
- "The counterbore must be shallower than the hole. Make the hole deeper."
  for a Distance or To face hole. A hole ending on a curved face is as
  deep here as the nearest point of its bottom. The counterbore is wider
  than that bottom, so one just above the limit can break into a tunnel
  beside the hole.
- "The countersink must be shallower than the hole. Make the hole deeper
  or enter a smaller countersink diameter." for a Distance or To face
  hole.
- "The flat must cut into the round side. Enter a width across the flat
  below the diameter." for a D shaft whose "Across flat" is its diameter or
  more.
- "The hole depth must be above 0."
- "The hole is too wide for its M5 x 0.8 thread. Enter a smaller diameter
  or turn Threaded off." as a warning, for a hole as wide as the screw or
  wider, whose diameter a parameter changed since or an older version
  stored.
- "The hole is too narrow for its M5 x 0.8 thread. Enter a larger diameter
  or turn Threaded off." as a warning, for a hole narrower than the thread's
  inner diameter, 4.134 mm for M5.
- "The end face is no longer in the model. Pick it again." (Pick again on
  End face).
- "The end plane is no longer in the model. Pick another face or plane."
  when the datum it drills to is deleted (Pick again on End face). A
  suppressed datum fails it naming the datum.
- "The end plane is not ahead of the hole. Pick a plane it drills toward,
  or press Flip." when the axis meets the datum's plane behind the center
  or on it, and "The hole runs parallel to the end plane and never reaches
  it. Pick a plane it drills toward." when it never meets it (Pick again
  on End face). A tilted datum ends each hole where its own axis meets the
  plane, so holes on one face drill to different depths.
- "The end face is not ahead of the hole. Pick a face it drills toward, or
  press Flip." when the axis meets a flat face's plane behind the center or
  on it, or the hole meets a curved face only that way, and "The hole runs
  parallel to the end face and never reaches it. Pick a face it drills
  toward." when it never meets a flat face's plane (Pick again on End
  face).
- "Part of the hole misses the end face. Pick a face the whole hole meets,
  or pick Distance." when a curved face and the faces it runs smoothly
  into end only part of a hole, and "The
  hole never meets the end face. Pick a face it drills toward, or pick
  Distance." when a hole misses it both ways (Pick again on End face).
- "An edge the hole is placed from is no longer in the model. Pick it
  again.", "An edge the hole is placed from is not straight. Pick a straight
  edge.", "An edge the hole is placed from points into the face. Pick an edge
  along it." and "The edges the hole is placed from are parallel. Pick edges
  that cross." (each with Pick again on From edges).
- "The face this step uses is no longer in the model. Pick another plane or
  face." (Pick again on Plane) when its face is gone, also when a face found
  near it does not lie under every center, so a hole never starts in the air
  or inside the material (`naming.md` section 10).
- "The hole's sketch is gone. Pick a face or other sketch points." and "The
  hole's sketch points are gone. Pick the points again." (Pick again on
  Centers) when none of its points is left.
- A deleted sketch point loses only its hole, with a warning: "1 hole lost
  its sketch point." (or "2 holes lost their sketch points.")
  with Pick again on Centers, when some of its points are gone: the step
  drills at the points that are left, like a Fillet that lost some of its
  edges.
- "The round edge the hole follows is gone, so the hole stays where it was
  placed." and "The edge the hole follows is no longer round, so the hole
  stays where it was placed." as warnings, with Pick again on Centers and
  Looks right, which lets go of the edge. The hole then drills where the
  edge had its center when it was picked. While the step the edge is on is
  suppressed the warning names it instead: "The round edge the hole follows
  is on Hole 1, which is suppressed, so the hole stays where it was
  placed.", without Looks right, since the edge comes back with its step.
  "The hole whose edge this one follows now drills at sketch points, so this
  hole stays where it was placed." is the same warning, with both buttons,
  once that hole moved from its face to sketch points, also when the edge is
  on a patterned copy of it or was cut anew by a later step.
  When the face the hole sits on is gone too, like the top of a round boss
  drawn anew as a slot, the step fails on the face instead.
- "The edge the pocket lines up with is gone, so the pocket keeps the
  direction it was placed in." as a warning, with Pick again on Centers and
  Looks right, which lets go of the edge. While the step the edge is on is
  suppressed the warning names it, without Looks right: "The edge the pocket
  lines up with is on Extrude 2, which is suppressed, so the pocket keeps
  the direction it was placed in."
- "The hole would remove the whole body. Enter a smaller diameter or move
  the hole."
- "The hole could not be cut into the body. Try another size or position."
  when the kernel fails, also when the cut leaves an unsound body on a
  cylinder, like a hole as wide as the shaft.
- "This hole removes nothing. Press Flip to drill the other way." as a
  warning, when the hole misses every body and drilling the other way
  reaches one. "This hole ends before it reaches any material. Pick an end
  face behind the material, or pick All." when a To face hole would reach a
  body further on. Else "This hole removes nothing, since there is no
  material where it drills."
- "The counterbore is outside the part. Press Flip to put it on the other
  side.", or the same for a countersink, as a warning, when a hole that goes
  both ways has material only on the other side of its plane.
- The face and sketch plane errors of other steps when the face or sketch
  is gone.

## What is stored

Holes saved from 2026-11-30 on stay as they are, so `Hole` only gains
fields with defaults and `HoleChange` only gains variants at its end
(`saved-format.md`):

```rust
pub struct Hole {
    pub plane: SketchPlane,             // the face or plane a placed hole sits on
    pub centers: Vec<Point2D>,          // in the plane's frame, one for a face hole
    pub kind: HoleKind,                 // as before
    pub extent: ExtrudeExtent,          // as before, read as below
    #[serde(default)]
    pub points: Option<SketchPoints>,   // set: the hole drills at these sketch points
    #[serde(default)]
    pub references: Vec<EdgeDistance>,  // at most two, holding the first center
    #[serde(default)]
    pub drill: Option<Drill>,           // None: a hole saved before drilling
    #[serde(default)]
    pub size: Option<HoleSize>,         // None: Custom, left out of the file
    #[serde(default)]
    pub thread: Option<Box<Thread>>,       // None: no thread, left out of the file
    #[serde(default)]
    pub concentric: Option<Box<TopoRef>>, // the round edge it follows, left out when None
    #[serde(default)]
    pub along: Option<Box<Along>>,      // a pocket's first flat runs this way, left out when None
    pub cylinder: Option<Box<OnCylinder>>, // set: the hole sits on a cylinder, left out when None
}

pub struct Along {
    pub direction: Point2D,             // as it was placed
    #[serde(default)]
    pub edge: Option<TopoRef>,          // the edge it was read from, left out when None
}

pub struct SketchPoints { pub sketch: Uuid, pub points: Vec<Uuid> }
pub struct OnCylinder {
    pub face: TopoRef,
    #[serde(default)]
    pub rim: Option<TopoRef>, // the face beside it at that end, left out when None
    pub end: AxisEnd,      // the end the distance counts from
    pub distance: f64,
    pub angle: f64,        // counterclockwise about `axis` from `zero`
    pub axis: [f64; 3],    // which way the axis ran when picked
    pub zero: [f64; 3],    // the direction of angle 0 when picked
}
pub enum AxisEnd { Start, End } // where `axis` comes from and where it points to
pub struct EdgeDistance { pub edge: TopoRef, pub distance: f64 }
pub struct Drill { pub tip: HoleTip, pub flipped: bool, #[serde(default)] pub oriented: bool }
pub enum HoleTip { Flat, Angle { angle: f64 } }
pub struct HoleSize { pub standard: HoleStandard, pub designation: String, pub fit: HoleFit }
pub enum HoleStandard { IsoMetric, HeatSetInsert, WoodScrew, HexNut, DShaft } // the last four appended
pub enum HoleFit { Close, Normal, Loose, TapDrill }
pub struct Thread { pub standard: HoleStandard, pub designation: String, pub diameter: f64, pub pitch: f64 }

pub enum HoleKind {
    Simple { diameter: f64 },
    Counterbore { diameter: f64, bore_diameter: f64, bore_depth: f64 },
    Countersink { diameter: f64, sink_diameter: f64, angle: f64 },
    Hexagon { width: f64, turn: f64 },                // appended
    DShaft { diameter: f64, flat: f64, turn: f64 },   // appended
}

HoleChange::SetPoints(Option<SketchPoints>)  // appended after SetExtent
HoleChange::SetReferences(Vec<EdgeDistance>)
HoleChange::SetDrill(Option<Drill>)
HoleChange::SetSize(Option<HoleSize>)
HoleChange::SetThread(Option<Box<Thread>>)
HoleChange::SetConcentric(Option<Box<TopoRef>>)
HoleChange::SetAlong(Option<Box<Along>>)
HoleChange::SetCylinder(Option<Box<OnCylinder>>)
```

Lengths are in mm, angles in radians as full cone angles, and the
counterbore depth runs from the plane. `centers` keeps the side of each
edge and, with one edge, the place along it, and the references move the
first center to where their distances meet. The side is the one `centers`
lies on now. Where that leaves the hole without any material to drill, the
side it had when the edge was picked counts, which the place the edge was
picked at tells (`TopoRef::fingerprint`), as long as the hole meets the body
there. So a saved hole that drills into something never moves. While
`points` is set,
`plane`, `centers`, `references`, `concentric` and `cylinder` are left
unused, and while `cylinder` is set so are `plane`, `centers`, `references`
and `concentric`. The app empties what is unused.

`concentric` moves the center to where the axis of that circle or arc meets
the plane. An edge a later change cuts into several arcs still counts while
they share one center, and `centers` keeps the place it was picked at for the
day the edge is gone or its hole drills at `points`. A step with several
`centers`, which the app no longer makes, ignores it. A hole saved without it,
also one placed by "Hole at center" before, stays where it was placed.

`along.direction` is a unit vector in the frame of the plane and `turn` the
angle in radians counterclockwise from it, seen against the frame's normal.
The first flat's outward normal lies a quarter turn further. Each build
reads the direction again from `along.edge`, with the face on the left seen
from outside, and takes `direction` once the edge is gone, curved or was
never there. A pocket without a `drill` fails. A round hole has no
`along`, and a pocket without one starts from the frame's x axis.

`size` only names what the numbers were filled for: a hole builds from
`kind` and `extent` alone, and the tables (`operation/hole_size.rs`) are read when a size
is picked, so a corrected table never moves a saved hole. A designation this
version doesn't list shows as Custom.

A hole with a `drill` drills against its plane's normal, into the face, or
along it when `flipped`. On a face, the plane's normal points out of the
material for a plane picked since `PlaneFrame::oriented`, else along the face's
plane axis, as it was saved (`saved-format.md` section 11). A new hole is
`oriented`: it takes the normal of a face it sits on, directly or through its
sketch, from the face's orientation. A hole saved before (`oriented` false)
reads it from the face's plane axis, which points into the material on some
revolved and mirrored faces, and keeps building as it was saved. Both flags
stay, since holes were saved with `Drill::oriented` on planes without
`PlaneFrame::oriented`. A click on the face a hole without `oriented` sits on
sets it, and the hole drills into the body where the new frame's normal runs
the other way (`Hole::orient`). Its `extent` reads `Blind { depth }` as the
depth to where the tip starts, above 0, `ThroughAll` as through every body that
way, `UpToFace` as to the plane of that flat face or to that curved face itself
and `UpToDatum` as to that datum's plane. With `both_ways`, which is left out
while false, `ThroughAll` also goes through every body on the other side of the
plane, and the counterbore or countersink stays on the side the hole drills
into. Other extents, and a hole on a cylinder, don't read it. Other extents
fail with "A hole drills to a depth, to a face or through all. Pick one of
them."

A hole without a `drill` builds as it did when it was saved: its `extent` reads
like an Extrude's (a signed depth along the plane's normal, Through all both
ways), with a flat end and the old face names. Editing it opens the dialog on
`Hole::drilled`, which has the same shape, so accepting it without a change
cuts what it cut before. It carries the depth's direction, or the side its To
face lies on, over to Flip and sets `both_ways` for Through all. That one is
`flipped` off a face, along the normal of an origin or datum plane, where a
part usually stands, and into the face on a face, so a head added to it meets
the part. A counterbore or countersink saved with Through all stays along the
normal, where it was. Two cases can't keep the shape and fail by name instead,
and no app ever saved one: the extents Symmetric, Two sides and To next, which
a hole doesn't take, ask for one of its own, and a counterbore or countersink
as deep as its hole asks for a shallower one. The change needs no undo step of
its own and is stored only when the edit is accepted, together with the depth's
expression as the dialog showed it (`Step::opening_edits`), so Flip in the same
dialog keeps it. Its walls keep their names. Bores of one step that overlap left
their walls without one, and while the hole goes both ways they stay so, for the
later steps that picked them. A blind hole's floor gains the `HoleFloor` name: a
later step that picked the old floor finds it while it stays in place, and fails
naming the pick once the edit moves it.

The numbers of a drilled hole are `Number::HoleDepth`,
`CounterboreDiameter`, `CounterboreDepth`, `CountersinkDiameter`,
`CountersinkAngle`, `TipAngle`, `FromEdge1`, `FromEdge2`, `FromEnd` and
`Around`, appended to `Number`, beside `Diameter`. A pocket has `AcrossFlats` or `Diameter` and
`AcrossFlat`, `HoleDepth` and `Turn`. A hole without a `drill` keeps `Depth`, and
its expression moves to `HoleDepth` when the edit drills it, negated when
the depth ran into the face. A hole on sketch points reads
their solved positions at its place in the timeline, so it moves with the
sketch, and the sketch hides once the hole is built like a sketch an
Extrude builds from. Each new number is a `Number` and takes parameters and
expressions like the others. `Hole::new` starts drilled, 10 mm deep for its
5 mm diameter, with `HoleTip::Angle` at 118 degrees.

### Face names

Every face a hole leaves in the body is named by the step, the hole (its
position in the centers) and the section it bounds, so a joint, a fillet or
a later step that picked it keeps it when the hole's sizes, its type or its
tip change:

```rust
NameTag::HoleWall { center: u32, section: u8 }  // a round wall, as before
NameTag::HoleFloor { center: u32, section: u8 } // a flat floor, appended
```

`section` is `hole_section::BORE` (0), `COUNTER` (1, the counterbore or
the countersink, as holes saved before already number it), `TIP` (2) or
`FLAT` (3) and up for the flats of a pocket.
The bore's wall and, for a blind hole with a Flat tip or a To face hole,
its floor, flat or curved, the drill tip's cone (a `HoleWall` of `TIP`), the counterbore's
wall and its flat shoulder (a `HoleFloor` of `COUNTER`) and the
countersink's cone. The names last through the fuse of a hole's sections,
so the bore keeps its name below a counterbore. The flats of a hexagon are
walls numbered from `FLAT` on, counterclockwise from the one the Angle
turns, a D has a wall of `FLAT` and its round wall of `BORE`, and the floor
of both is a `HoleFloor` of `BORE`. So a pick on a flat holds through
another size and turns with the pocket. Through the body, a hole
has no floor.

## Decisions (Fusion where the request left a choice)

1. One hole per face placement and several from a sketch, like Fusion's
   Single hole and From sketch. Rejected: several free clicks on a face,
   which leaves no clear point for the edge distances.
2. Holes on sketch points store the point ids, so they follow sketch edits
   like Fusion. Rejected: positions copied from the sketch.
3. Depth runs to the shoulder of the tip, like Fusion. Through all goes one
   way only, from the face through the bodies behind it.
4. From edges takes straight edges, measured across the face plane, and a
   round edge is a pick of Centers, where Fusion has one field for both.
   Fusion also snaps a hole onto vertices, left out here.
5. To face takes flat and curved faces and datum planes, like Extrude's To
   face, and the hole ends there without a tip. Fusion's To also takes
   bodies and keeps the drill point (unchecked against Fusion), left out
   here.
6. The type, extent and tip switches are segment buttons like Extrude's
   extent, not Fusion's image dropdowns.
7. One drag handle at a time, on the number that takes typing. Fusion shows
   several at once, which the view's single handle doesn't do yet.
8. Default depth twice the diameter, Distance first, with a 118 degree tip,
   like Fusion's 5 mm hole 10 mm deep with its angled drill point. The
   first hole of a session starts at those 5 mm, later ones as the last
   hole (item 8 of "What the user does").
9. Hole faces are named by the section they bound, not by their position
   among the sections, so switching the tip or the type keeps the names of
   the other faces. Rejected: a section index, which shifts when a tip is
   added.
10. Tip and countersink angles from 30 to 170 degrees, which holds center
    drills (60), countersinks (82 to 120) and drill points (118 to 140).
    Fusion's own bounds are unchecked. Rejected: anything between 0 and 180,
    where a typo makes a needle through every body or a cone too flat to fuse.

11. Size is one list of screws with the fit beside it, where Fusion asks
    for the hole's tap type, a standard, a fastener type and a size first.
    Tap drill is a fourth fit, since it fills the same number.
12. The countersink takes socket countersunk screws (ISO 10642), whose heads
    are wider than those of slotted and cross recessed screws (ISO 7046) at
    M3 and from M5 up. The largest M4 cross recessed head sits 0.1 mm high
    in it.
13. A thread runs the full depth of the bore and is only drawn. The Thread
    step models one (`thread.md`). Fusion's Tapped hole asks for a thread depth too and starts the
    same way, without a modeled thread. The thread is stored apart from the
    size with its own diameter and pitch, so a hole drilled wider keeps it.

14. The groups of sizes are tabs over one list. Rejected: one long list with
    headings, where the inserts start 22 rows down and nobody sees them, and
    a second field for the group, one more row in a full dialog.
15. An insert's hole is the one its makers give for the finished part. Both
    CNC Kitchen and ruthex are named by their numbers only: where they
    differ, by 0.1 mm at M4 and M5, the hole is the middle. Printers whose
    holes come out small need 0.1 to 0.25 mm more, typed into Diameter.
16. "M3 x 5 x 4" is the wide M3 insert many printer kits use, 5 mm across and
    4 mm long. It is listed beside "M3 x 4", which needs a 0.4 mm smaller
    hole, so nobody takes the one for the other.
17. Wood screws have no pilot hole and no fit: the hole is for the part the
    screw goes through, not the one it holds in.
18. Hexagon and D shaft are types, not only sizes, so a custom one can be
    made without a size, and Nut is also a group of sizes, where someone
    looks who has a nut in hand. Rejected: a Hole tool of its own for each,
    which would repeat Centers, From edges and Extent.
19. A pocket is only the pocket, without a hole for the screw. A screw hole
    in its floor would double the numbers of the dialog, and the nut often
    sits on the other side of the part. Two Hole steps on one center do it
    today, and a screw hole can be added to the step later.
20. The edge of the Angle 0 is chosen when the pocket is placed and stored.
    Chosen from the face on each build it would jump to another edge once a
    later edit makes that one the longest. The direction alone is not
    enough: it is stored in the frame of the face, which turns a quarter
    when a level face tilts, however little. The way along the edge comes
    from the side the face lies on, since the order of the edge's ends can
    change with the model.
21. A nut pocket is made by the nut's greatest size in the standard and a
    play for a print: nuts of any make fit. The middle of what the guides
    ask for is 0.3 mm across the flats and 0.25 mm in the depth.
22. The D shafts are those of common hobby motors, with a flat 0.5 mm deep,
    and the 6 mm shaft of potentiometers, 4.5 mm across the flat.
23. A hole on a cylinder is held by a distance and an angle instead of a
    sketch point on a tangent plane, which Fusion and Onshape ask for. It
    stores the two directions its numbers are read by and the face at its end.
    Rejected: reading the directions anew from the axis at every build, where
    a shaft tilted past a limit would jump a quarter turn. Rejected too:
    telling the ends apart by the side of the part they lie on alone, which
    swaps them once the shaft turns by more than 90 degrees, and measuring
    from that face instead of from where the cylinder ends, which a fillet
    would move.
24. A hole that comes into the hollow of a tube stops there unless it drills
    through all, since a depth is typed for the wall it starts in. A hollow
    narrower than half the hole, like a grease channel in a shaft, doesn't
    stop it.
25. A cut on a cylinder has to prove itself, and so do the copies a pattern
    makes of it, also one that repeats such a pattern: the kernel finds every
    solid it changed sound, no material is left inside the hole, what lies
    beside the hole is as it was and the body loses no more than the tool holds
    (`walk::sound_cut`), or the step fails. The body is compared along lines
    through the hole and close beside its walls: what is left on each has to be
    what was there without what the hole takes of it, so a thin wall counts as
    much as a thick one. Copies of a pattern that together remove exactly their
    volume need no lines. The tool is built with the seam of its walls at 45
    degrees to the cylinder and up to two more times with another, since the
    kernel leaves bad edges where the seams of two cylinders meet.
26. A pocket on a cylinder is left out: its flats have no edge of the face to
    line up with, and its rim stands at a different height on every side.
27. Cones are left out: a hole across the axis meets their wall at a slant,
    and one square to the wall misses the axis at a right angle, so neither
    is clearly meant.
28. A recess on a round face counts from the lowest place under its rim, inside
    and outside. Rejected: counting from the highest, as a cut from a tangent
    plane does, where a head of the table's size stands out of the shaft at
    its sides or into the bore.

## Size tables

| Numbers | Standard |
|---|---|
| Close, Normal, Loose | ISO 273:1979, series fine, medium and coarse |
| Tap drill and pitch of the thread | ISO 2306:1972, table 1, coarse pitch |
| Counterbore | DIN 974-1:2008-02, row 1, for ISO 4762 screws without a washer |
| Countersink | DIN 74:2003-04, form F, for ISO 10642 screws |
| Insert, hole | The middle of CNC Kitchen's and ruthex's data sheets, for the finished hole |
| Insert, depth | The insert's length and 1 mm, both makers |
| Wood screw, clearance | The middle of two drill charts: 0.4 mm more than the screw, 0.5 mm from 5 mm up |
| Wood screw, countersink | DIN 7505 form A, the widest head: twice the screw's diameter, 90 degrees |
| Nut | ISO 4032, the greatest width across the flats and height, 0.3 mm and 0.25 mm more |
| D shaft | Data sheets of motors and potentiometers, 0.25 mm more on the diameter and across the flat |

A number is listed only when two independent sources agree on it. That
leaves out the counterbore below M3, for M3.5, M7, M18 and M22 and from M27
up, and the countersink of M2 and M2.5, which the 2020 edition of DIN 74
adds. Form F lists the other countersinks from M3 to M20, without M3.5, M7
and M18.

## Left out

- A screw hole in the floor of a nut pocket, nuts above M8, thin and lock
  nuts, square nuts, shafts with two flats and a key.
- Pilot holes for wood screws, inserts above M5 and inch sizes of either.
- A thread depth, threads in a STEP file, fine pitches, inch sizes and
  counterbores for a washer or a hexagon head.
- To a body, an offset from the To face, holes on cones, spheres and
  freeform faces, several holes at once on a cylinder, placement on vertices
  by a click, or by a drag of the center.
- Angle handles for the countersink and the tip.

## Adding to it later

Another standard fits as a variant at the end of `HoleStandard`, and a
thread depth as a new optional field with a default on `Thread`. A hole on another curved face or
across several faces would need a placement of its own beside `cylinder`,
added the same way.
