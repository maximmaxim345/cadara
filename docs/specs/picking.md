# Picking and the selection feeding tools

Scope: what a click or tap in the view picks, the pick list for
overlapping picks, the Plane, Axis and End face fields, how the selection
fills a tool's fields and how tools judge their fit. Selection in model
mode and the Profiles field are in `sketch.md` section 7, box selection in
`ux-core.md` section 1.7.

## Faces, edges and sketches

- Faces pick by ray-triangle, edges win within 12 px of their polyline
  (20 px under touch density, which also grabs handles from 22 px).
- On the face under the cursor the edge zone shrinks to a quarter of the
  face's width when that is less, the width taken from its edge nearest
  the cursor to the nearer of its own edges on the other side within the
  zone and the nearest visible point of its boundary straight across the
  cursor (the same edge on a round face, the other rim on a ring). So the
  face wins in the middle half of a face up to four times the edge zone
  wide, and an edge keeps its whole zone on the side of a wider face or
  empty space.
- Of edges drawn over each other (a hole's rims seen straight on) the one
  nearest the camera picks.
- While a plane cuts, edges whose faces all turn away from the camera lie
  behind the cap: they neither draw nor pick.
- Seams (where a cylinder or revolved face meets itself) are never drawn
  or picked.
- A mouse over a floating panel hovers nothing behind it, while drawing
  tools hold their shape still.
- A pick stands for one face or edge: the pieces a later step splits one
  into share its name, and a click selects and highlights only the piece
  it hit (`SelectedPick::stands_for`, name and fingerprint), so a
  click on another piece adds it. Hover lights only the piece under the
  cursor too.
- All faces and edges of a real thread pick as one, standing for the wall it
  was cut into (`thread.md`, A click on a thread).
- The Edges field of a Fillet or Chamfer lights every piece its
  step takes of an edge that was cut (`naming.md` section 21).
- Outside sketch mode, regions and curves of visible sketches are pickable
  too, a curve within 5 px wins over the region it bounds, and the nearest
  one under the cursor wins over a face it is not behind.
- A sketch that sees through the model
  (`ModelingViewportState::sees_through`) wins over every face: selecting
  its Design tree row selects it in the view (`selected_sketch`) until a
  face or edge click, a click on nothing or Esc, and every shown sketch
  does while a field picks regions, curves, axes or sketch points. Such a
  sketch draws its curves, and every region when selected, faded where the
  model hides them.
- Reference images never take viewport clicks (`reference-images.md`).
- Hiding a part takes its faces and edges out of the selection and hiding a
  sketch its regions and curves, like a hidden datum plane, also when
  Isolate, a folder or a named view hides them. The rest stays selected. An
  open dialog keeps the picks its fields hold.
- In plain selection the Design tree shows the steps that made the picked
  faces, edges, regions and curves selected, and the Parts panel their
  bodies.

## How picks look

- A picked face draws in a strong orange, a hovered one in blue, and a
  picked or hovered edge as a thicker line of that color.
- A body picked whole, by a field that takes bodies (Move, Pattern, Split,
  Scale, Combine) or as the selected Parts row, draws in a light orange that
  keeps its shading, inside an orange outline. A face picked beside the
  selected Parts row stays strong, so both show.
- Where two fields of a step hold picks of different roles, one rule tells
  them apart. Blue is what stays or is followed, orange what the step works
  on or moves:

  | Step | Blue | Orange |
  |---|---|---|
  | Combine | Body to keep | Other bodies |
  | Split | Split with | Bodies |
  | Move, Align | To | Body and From |
  | Sweep | Path, Guide rail | Profile |

  Both show while either field picks. A dot in each field has its color, a
  ring for blue and a filled one for orange, once the field holds a pick.
- In blue a body draws in a light blue that keeps its shading, inside a
  blue outline, a face on its own in a stronger one inside the same outline,
  an edge or curve as a blue line and a plane in a stronger blue than the
  offered ones, inside a thick blue border. This also holds for a face of
  the very body that is orange. Without a field that picks the preview shows
  and the colors go, except for the path of a Sweep. Orange and blue also
  stay apart for people who don't see red and green well.
- Joints of an Assembly don't follow this rule.
- A face or snap field lights the face under the cursor also on a body that
  is lit whole.
- On a body whose color nearly is that of the tint a paler one takes its
  place.

## Datum planes

- In plain selection, in Measure and in the End face field of Extrude
  and Hole (`PickMode::FacesOrDatums`) a shown datum plane picks like a
  face: the hover lights it in the plane hover color, a click adds it to
  the selection or drops it again, and a selected datum draws tinted like
  the plane a Plane field holds. It mixes with faces, edges, regions and
  curves, and a click on nothing or Esc ends it like the rest of the
  selection.
- Faces, edges and the curves and regions of shown sketches win over a
  datum wherever they lie under the cursor, in front of it or behind it,
  so a datum takes the click only where it reaches past the model. The
  pick list offers every datum under the cursor after the face in front.
  Origin planes, which show only while a field picks a plane, and hidden
  datums never pick here.
- A datum still counts as empty space for box selection (`ux-core.md`
  1.7): a press held on it where nothing else lies, by mouse or finger,
  or a Cmd drag from it draws a box.
- A double click on a datum opens its Datum step, like a double click on
  a face opens the step that made it.
- The Design tree marks the step of a selected datum like the step of a
  picked face.
- The suggestion bar names one selected datum by its step and offers
  Sketch on it, Datum (an Offset datum from it), Section at it, Measure,
  Hide and Edit. A datum selected with other picks counts as "1 plane"
  ("1 face and 1 plane"), offers Mirror with faces (a Pattern of their
  features mirrored about it) and Measure for two faces, edges or datums.
- A selected datum seeds the tools that take a plane
  (`selection::Preselection`): the Plane field of Sketch, Datum (Base
  plane, First and Second plane), Mirror, Image and Draft (Neutral plane), the Axis field of
  Revolve, Coil, Pattern (Direction of a Linear one) and an Angle Datum
  (as the datum's normal), and Section's Plane. Two planes picked before
  Datum, faces and datums alike, make it Midway. Measure takes it as a
  pick (`section-measure.md`).
- One datum selected with sketch regions or flat faces opens Extrude with
  To face, the regions or faces in Profiles and the datum in End face.
  With only edges, curved faces or nothing else beside it Extrude opens as
  it would without the datum. A Hole takes no datum from the selection:
  its centers come from clicks in its dialog.
- In the End face field a click on a shown datum or its pick list entry
  picks it, and so does a click on a datum's Design tree row, shown or
  hidden, like in a Plane field. The field then reads "Datum plane". A
  face picked afterwards takes its place and the other way round. Origin
  planes are not offered there.

## Pick modes

- The active selection field of a dialog sets `PickMode` (`Edges`,
  `Faces`, `Regions`, ...) to restrict what clicks toggle, and a dialog
  without one sets `Off`.
- A Sweep's Path picks sketch curves and edges at once (`CurvesAndEdges`):
  the nearer one on screen wins, a curve drawn over an edge wins over it,
  and a face never stands for its edges (`sweep-path.md`).
- While `Parts` picks, in the Explode dialog of an Assembly, a click takes
  the whole placed part under the cursor, or drops it when it is taken,
  and an arrow in front of a part takes the press.
- While `Edges` picks the nearest edge within the edge zone wins, a face
  standing for its edges only where no edge is near or from the pick list.
- While `Parts` picks (the Parts field of an Assembly's Pattern) a click or
  a box takes whole placed parts, and a second click takes one out again.
- While `Faces` picks the face under the cursor wins also inside its
  edges' zones, so both rims and the face of a ring under 1 mm wide take
  clicks.
- While `Points` picks, for a Hole's Centers, a sketch point wins, then the
  center of a round edge (a circle or an arc) near the cursor, then the
  flat face or cylinder under it (`round_edges::center_of`). The edge counts
  within its usual zone, which shrinks on a narrow face as above. Beside
  a flat face or cylinder the edge does not bound, like on the plate next to
  a boss seen from above, it counts only within a quarter of its zone. The
  hover lights the edge when a click takes its center. Cones and other
  curved faces take no hole: the hover leaves them dark, and a click there
  says what to pick instead (`hole.md`).
- An edge only gives its center to a flat face it bounds, and only where
  the center lies on that face or inside the hole, slot or outline the edge
  is part of. The foot of a boss gives none, since its center lies under
  the boss, and neither does an arc whose center lies off the part. A click
  there places a point on the face, also right on the edge.

## In a sketch

- The origin and the X and Y axes (`X_AXIS`, `Y_AXIS`, never stored) pick
  like a point and lines for constraints and dimensions.
- The origin takes a click within 10 px over a curve or a farther point,
  but not over the rim of a circle or arc centered on it.
- An axis takes it where no sketch point or curve lies within its snap
  radius, so an edge crossing an axis takes the click.
- While a dimension waits for its placement an axis takes the click only
  within 2 px (10 px for a finger, a mouse keeps 2 px under touch density)
  (`constrain::placing_pick`), else the click places it. Within that
  distance it upgrades the dimension also when the sketch already defines
  the one it makes, which is then added driven. A curve or point
  under a placing click joins the picks only when the dimension it makes
  is complete, else the click places it, also on a picked curve.
- Dimension and the Constrain tools pick model vertices and edges in the
  snap zones of drawing (`constrain::model_pick`), after the sketch's own
  geometry and the origin and before the axes, only those the armed
  constraint takes, and like an axis only within that distance of a
  placing click. They hover and draw like projected geometry. The constraint stores what it uses as a
  projection in its undo step (`Tools::model_picks`), and
  a hover, Esc or a cancelled dimension store nothing. Select picks no
  model geometry.
- A drawn curve wins over a projected one under it (within 0.5 px of as
  near, `sketch_mode::snap`) for Select, the Constrain tools and the
  pattern dialog.
- The rim of a circle or arc wins over its center (any center point on
  that spot, also the origin) where the cursor is nearer the rim and more
  than 5 px from the center (8 px for a finger), so the end arc of a small
  slot still takes a click and the center dot always takes its own.
- A field that takes no points (`Curves`, `Direction`, `Direction 2` and
  `Mirror line` of the sketch pattern and Offset dialogs) leaves points out
  of the Select snap (`sketch_mode::curve_snap`), so a click on the end arc
  of a slot too small for its rim to win over its center, or near the end
  of a short line, takes the curve. Other tools still snap to points, and
  a drag that starts on a point still moves it.

## The pick list

- A long press, held in place for 0.5 s (`gesture::LONG_PRESS`), or a right
  click opens the pick list when more than one thing
  the pick mode takes lies under it: the edges near the cursor, the face in
  front (in an Edges field standing for its edges) and in plain selection
  and Measure its body and the shown datums, regions and curves of shown
  sketches, while a Plane field picks every plane, and while a Loft's
  Sections field picks the point of a sketch it can take. On a handle, an arrow
  or ring of a part or body being moved included, and on the view cube it
  opens nothing, so a press held there still drags. Enter under the open list
  accepts no dialog.
- On a part of an Assembly, while no dialog, field or tool picks, the press
  opens the part's menu, which has the list under its last entry, `Select
  other` (`edit-in-place.md` section 1.1). A right click opens it on the
  arrows of a selected part too.
- In an Assembly the entry after the face is its part instead of a body, and
  for a part inside a placed Assembly each Assembly around it follows: "Face
  of Bolt 2", "Bolt 2 in Gearbox", "Gearbox". Where a click takes the edge of
  another part in front, that part comes first. Choosing the face selects it
  without a click on the part first, in place of faces and edges of another
  part and beside those of its own, choosing the part or an Assembly selects
  it as a whole, in Measure it picks that (`assembly.md` section 16).
- Hovering an entry, or reaching it with Up and Down (`steps.md`, Menus),
  shows it in the view (a body, part or Assembly by all its edges in the
  hover color), choosing it picks it like a click
  (the body entry selects its Parts row, in Measure it picks the body),
  and the release of the held press picks the entry it lands on, like
  Fusion, else nothing.
- Entries that would read alike are numbered in list order ("Edge 2 of
  Extrude 1").
- An entry keeps to one line: one too long for the list ends in an
  ellipsis and shows whole in a tip beside it, like every menu.
- A finger's list opens 56 px above the finger (else below, right or left
  of it), a mouse's beside the cursor.
- Sketch mode has no pick list.

## Plane fields

- The Plane fields of Datum (First and Second plane for a Midway one and
  an axis of 2 planes),
  Mirror and Image pick like the sketch plane picker: the origin planes
  show and sit as XY, XZ and YZ buttons under the field (in the Sketch dialog
  only while its plane is picked, `sketch.md` section 1), datum planes and
  flat faces pick too, the plane under the cursor names itself and the held
  plane is tinted.
- A face under the cursor wins over the origin planes, which pick only
  where no face is hit and reach a quarter past a model around their
  middle (`plane_pick::origin_quads`) so their rims pick beside it.
- A datum competes by depth with faces and with an origin plane parallel
  to it (the datum on a tie), wins over an origin plane crossing it, and
  the pick list offers every plane under the cursor. Hidden datums never
  pick in the view, while their Design tree rows do.
- One pick fills the field and ends picking. A new Datum or Image opens
  picking its plane unless the selection filled it.
- A selected Datum row in the Design tree is the plane a new Sketch,
  Datum or Image takes, and its suggestion bar starts with Sketch on it.
  A datum selected in the view seeds these fields too (Datum planes
  above).
  While a plane picks, a click on a Datum row picks that datum
  (`PartWorkspace::picks_datum_row`).
- The "Split with" field of a Split picks the same way and takes curved
  faces too (`PickMode::PlanesOrFaces`, `split.md`).

## Axis fields

- The Axis field of Revolve, Pattern (Direction for a linear one) and an
  Angle Datum, and the Line, First line and Second line of the other ones,
  takes a sketch line (construction lines too), a straight or
  circular edge, a face (a flat face's normal through its center, a
  cylinder's or cone's axis), a datum axis, a datum plane's normal or an
  origin axis, which show in the view while it picks and sit as X, Y and Z
  buttons under it.
- A datum axis picks within the same distance of the cursor as an origin
  axis and wins over one at the same place. While an Axis field picks, a
  click on the Design tree row of a datum axis picks it, on that of a datum
  plane its normal, shown or hidden.
- A selected Design tree row of a datum axis fills the Axis field of a tool
  opened with it. For Datum that is one with a Line or Axis field, so of
  the methods the tool search opens.
- The Along field of an exploded view's step takes the edges and faces of
  placed parts (`assembly.md` section 12).
- In an Assembly's Pattern it takes the edges and faces of placed parts and
  the origin axes.
- The axis under the cursor names itself, one pick fills the field and
  ends picking, and Flip runs the axis the other way until another axis is
  picked. A Datum keeps the way its line ran for the next one instead
  (`steps.md`, Datum planes, axes and points).
- While the dialog is open its axis, the axis a Datum makes or both lines of
  a datum point draw as a dashed line with an arrow where it points.
- Before Flip the arrow of a flat face points out of the part, also on
  revolve caps, mirrored copies and chamfers. A step saved before
  `Axis::oriented` keeps the way its axis ran, into the part on some of
  those faces, until another axis is picked (`saved-format.md` section 11).
  Picking the face it already holds turns nothing round, also after the
  sketch line that made the face was drawn again: the arrow and the model
  stay, and Flip then shows pressed where the arrow points into the part.
  When the face such a step held is gone, the next face picked keeps the
  way its axis ran as well. Any other face, also another piece of the same
  split face, starts with Flip off.

## Point fields

- The Points and Point fields of a Datum (`PickMode::ExactPoints`) take
  corners of the part, points of its shown sketches, shown datum points
  and the centers of round edges and sketch circles. A click on the Design
  tree row of a datum point picks it too, shown or hidden.
- While one picks, the points of the face under the cursor show as rings,
  the one a click takes fills and names itself ("Corner of Extrude 1",
  "Circle center of Hole 1", "Point of Sketch 1"), and the points the open
  dialog holds stay filled.
- The nearest point within the zone of a sketch point pick wins, a sketch
  point over a corner at the same place. Away from every point a click on
  a round edge takes its center, so a hole needs no aim at empty space.
  Points the model or a section hides never pick, and a corner covers a
  datum point exactly behind it.
- A click on nothing picks nothing and drops nothing.
- A selected round edge or sketch circle stands for its center when the
  tool opens.

## Fields that take one pick

- The End face field of a To face Extrude or Hole takes flat and curved
  faces and shown datum planes.
- A flat face picked as the End face that is also in Profiles leaves
  Profiles, unless it is the only one there (`extrude::end_on_face`), and
  one Undo brings it back. So a profile and its target selected before
  Extrude need To face and one click on the target.
- The Center field of a Gear takes a flat face, a round edge or a sketch
  point (`gear.md`).
- The End face field of a To face Extrude or Hole, the Center of a Gear, the
  Body field of Move, From and To of an Align and the Point and Cylinder
  fields of a Datum
  (`PickField::takes_one`) end picking once a pick fills them, also a pick
  of what they hold, like Plane and Axis, so the preview their picking
  hides shows again.
- The Vertex field of a Scale takes a vertex of any body
  (`PickMode::Corners`, `scale.md`).
- From and To of an Align take the snaps a joint takes, on the part's own
  bodies only, To also a shown datum plane or an origin plane beside the
  model (`align.md`). From goes on to an empty To.
- A draft undo or redo that empties such a field picks into it again, one
  that fills it ends picking.

## The selection seeds the tool

- Opening a tool fills its pick fields from the selection
  (`selection::Preselection`): each field in dialog order takes the picks
  it can hold that no earlier field took, picks no field holds are
  ignored.
- A field holds the picks in the order of the clicks, so the edge clicked
  first is Edge 1 of a Fillet or Chamfer, the first region the first
  section of a Loft, the first body the one a Combine keeps and the first
  line, edge or face the Axis. A box adds what it catches after the picks
  before it. Steps saved before keep the order they store.
- Faces stand for their edges in Fillet, Chamfer and Flange (only the sharp ones
  when a face has any), at the face's place among the clicks, also when clicked while the Edges field picks (a
  click on a face whose edges are all picked drops them), and a Fillet or
  Chamfer keeps the size its open dialog shows when edges are picked into
  it, like Fusion. A Chamfer of two sizes puts its Distance on a face picked
  this way, and of two picked edges on one chain the first says where the
  Distance lies (`edge-pick-preview.md`). A Flange takes its sizes from the sheet at the
  first edge (`flange.md`).
- Convert to sheet takes one face, then picks its Edges, which that face
  filled. A click there swaps edges so every wall still hangs on one
  (`convert-to-sheet.md`). Of a face clicked there only the edges at other
  walls count.
- One selected face brings the faces of its hole, pocket, boss or run of
  fillets into Delete face (`delete-face.md`). Every selected face brings
  those it runs smoothly into to Offset face (`offset-face.md`). Move face
  takes selected faces with the other pieces of a round one, and starts with
  a direction for the first (`move-face.md`).
- A selected Parts row stands for its body in Pattern (which then copies
  Bodies) and Move, selected Design tree rows for their steps
  in Pattern's Steps, leaving out a sketch and a suppressed or failed step
  (a press on the toolbar keeps the rows selected, a press elsewhere or Esc
  ends it).
- Selected faces choose the bodies of a Split. Beside a selected Parts row,
  or while the part has one body, the face is what it cuts with instead
  (`split.md`).
- Align takes the first selected face or round edge as From and one on
  another body, else a selected datum plane, as To. A round face gives its
  end nearest to where it was clicked (`align.md`).
- Selected sketch curves seed the Curve field of Rib with the chain of the
  last one (`rib.md`).
- With nothing selected Extrude, Revolve and Sweep start on the newest
  sketch and take its region when it has only one and no step uses the
  sketch yet. While the tree is rolled back only the steps above the
  rollback marker count, also for the tools greyed for want of a sketch or
  a body.
- Selected sketch curves seed the Curve field of Contour flange with the chain
  of the last one (`contour-flange.md`).
- Selected faces and a Parts row choose the bodies of a Scale, in place of
  the only body it starts with.
- While an Extrude, a Revolve or a Coil with a drawn section waits for
  its first profile and no shown sketch encloses anything, its status block
  names the newest sketch no step uses ("Sketch 1 has no closed shape to
  extrude. Join the ends marked in the view.") with `Edit Sketch 1`, which
  drops the step and opens the sketch. The loose ends carry the rings of
  `sketch.md` section 2. The hint above the footer ("Pick the regions or
  faces to extrude.") stays away meanwhile. A sketch that looks like a path
  there, such as one line, has no rings here either and reads "Draw a closed
  shape in it.". When every shown sketch is empty, the block says "Sketch 1
  is empty. Draw a closed shape in it." with the same button. Sketches below
  the rollback marker and suppressed ones count for neither.
  A Sweep's path is open on purpose, so it marks no ends, offers no sketch
  to edit and says "The profile needs a closed shape. Draw one in another
  sketch, or pick Round."
- Extrude takes selected regions over faces, and a sketch Mirror takes a
  selected construction line as its mirror line.
- A Thread takes the round faces of the selection and fits its numbers to
  the first (`thread.md`).
- Datum picks its Method from the selection before filling its fields
  (`steps.md`, Datum planes, axes and points), and Coil turns its Section to Sketch when
  sketch regions are selected (`coil.md`, A section drawn in a sketch).
- Extrude turns to To face when one datum is selected with sketch
  regions or flat faces, the datum ending it (Datum planes above).
  Selected flat faces are all profiles: nothing
  says which one is meant as the target until it is clicked as the End
  face.
- A selected flat face, round edge or sketch circle seeds the Center of
  Gear, the circle by its center.
- The selection, the Parts row included, ends once the tool opens.
- The dialog then picks into its first empty required field, else into its
  first field when picking there keeps the preview (regions, sketch curves
  and edges). Editing a step, or Undo opening a cancelled draft again,
  opens it the same way, the field showing what it holds.
- Finish and extrude picks the sketch's filled regions
  (`Profile::filled_regions`), and an Extrude, Revolve or Sweep opened
  without regions on a sketch nothing builds from yet picks its filled
  region when it has exactly one, or its only text when no curve closes a
  region. A region inside an odd number of hole
  loops stays out and one inside an even number (an island in a hole) is
  picked, so holes stay holes until clicked. Picks in every copy of a sketch
  pattern follow its count, like clicked ones (`sketch-patterns.md`
  section 3).
- When the drawn curves alone close a region, pattern copies counted as
  drawn, Finish and extrude picks only the regions lying in a filled region
  of the drawn curves alone (`Profile::drawn_filled_regions`), so ribs
  drawn on a projected edge or a circle drawn in a projected face extrude
  alone and a rectangle drawn around a projected face extrudes whole. A
  projected edge an Offset copies counts as drawn, so the wall beside it
  extrudes with what is drawn elsewhere. A sketch whose drawn curves close
  nothing picks every filled region.
- An Offset copy draws a wall beside its source
  (`Profile::offset_filled_regions`, also for a tool opened by hand), as
  `ux-core.md` section 3.2 describes.
- A tool opened by hand counts only the regions the drawn curves close, so
  it never picks one that only projected edges close. When projected edges
  cut that one region, the step still picks it as one profile and builds it
  whole, without the warning that a picked region changed. Once other
  geometry cuts it, the step warns as for any pick.
- Such a tool opened before the first build of its sketch lands, like right
  after opening a project, picks the region as drawn and takes the cuts of
  the projected edges when the build lands, without an undo step. A pick
  changed before that stays as the user left it. A step accepted before
  that keeps the region as drawn and warns about the cuts until Looks right
  is pressed or its regions are picked again, and so does a draft from the
  recovery file.

## Tool fits

- Model tools judge their fit the same way (`tool_fit::ToolFit`):
  `Complete` when the selection fills every field the tool needs,
  `Partial` when the tool opens with some or none filled, `Invalid` only
  when the document lacks what the tool needs (no body for Fillet, no
  sketch or body for Extrude).
- Invalid tools are greyed with the reason as their tip, and a tool with a
  key names the key after its tip, or else after its name ("Line (L)").
- A selection never greys a tool. If the tool skips any selected items,
  its tip says what it uses and counts what it skips by kind. With one
  flat face and two edges selected, it reads "Extrude uses sketch regions
  or flat faces. It skips 2 edges." The skipped items stay in the model.
- A press on a greyed tool shows that reason under it for 3 s
  (`icara::press_tip`).
