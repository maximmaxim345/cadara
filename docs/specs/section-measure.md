# Section and Measure

Scope: the Section and Measure tools, which both workspaces share with the
view controls (`crates/workspace-kit/src/analysis.rs`). How sections are saved is
in `saved-format.md` section 6, how edges behind a cap pick in
`picking.md`.

## Measure

- Measure (`U`) picks faces, edges and, within 16 px, their ends and centers as
  points, also when the pointer rests on a face beside the point.
- A click on an edge's middle measures the edge (length, radius of an
  arc), one on a flat face the face. On a round flat face the center of
  its circle is a center like any other, so a click within 16 px of it
  gives the point.
- Two flat faces that share an edge show the angle between them, at most
  180°: 90° at the edge of a box and at the inside corner of a square
  pocket. Other pairs of flat faces show the angle between their planes,
  from 0° to 90°.
- Two straight edges that share an end show the angle between them at
  that end, other pairs the angle between their lines, from 0° to 90°.
- Under Distance, the row ΔX, ΔY, ΔZ shows how far the shortest distance
  runs along each axis of the document, as positive lengths written like
  a Position. It is left out when Distance reads 0.
- Two parallel flat faces, or a flat face and a point, a straight edge
  parallel to it or a circle or arc edge in a plane parallel to it, show
  Plane distance: how far apart their planes are, the height difference
  even where the faces don't lie over each other and the shortest
  distance runs at a slant. It is left out where it reads the same as
  Distance.
- Two picks with an axis (a cylindrical or conical face, a circle or arc
  edge) show Axis distance: between parallel axes how far apart they
  are where they were picked, between other axes their distance
  measured where the axes come closest inside the picks (a cylinder's
  length, a circle's center), and the Angle between the axes from 0° to
  90°. So two holes leaning a little read about their spacing, and two
  pipes crossing read 0. A cone has no such length, so against an axis
  or edge that is not parallel it shows only the Angle.
- Axes, faces and edges count as parallel below 0.005°, where an Angle
  in degrees reads 0°, so Plane and Axis distance never disagree with
  it. In radians the Angle reads 0 only below 0.0029°.
  For two such faces, Plane distance measures between their centers of area
  along the direction halfway between their normals, both pointing the same way.
  Two datum planes use their origins the same way. The order of the picks
  makes no difference.
- An axis and a point show the point's Axis distance, an axis and a
  straight edge the distance between the axis and the edge as for two
  axes and their Angle, an axis and a flat face or a datum plane
  parallel to it its distance from the plane.
- A click on a thread takes all of it (`thread.md`, A click on a thread). It
  lists the radius and diameter of its wall, and a distance runs to the
  nearest of what the thread left of that wall.
- A shown datum plane is a pick too (`picking.md`, Datum planes),
  measured as the whole plane: alone it lists nothing, with another pick
  it shows the distance to the plane (0 where the pick crosses it) with
  its ΔX, ΔY, ΔZ and, for a flat face or a straight edge, the angle to it
  from 0° to 90°. Two datums show the distance between parallel planes
  and the angle between any two. As the plane has no edge, its distance
  is already the plane distance, so it never lists Plane distance.
- The view draws the shortest distance only.
- Parts selected in an Assembly count as picks, and two of them measure
  their minimum distance.
- Picks on a placed part go along when the part moves, by a joint, a drag
  or an exploded view, also when it moves inside a placed assembly. While an exploded view shows two picks apart from
  each other nothing is measured between them (`assembly.md` section 12).
- Measure drops a snap point when its source edge or face changes shape,
  moves within the part or disappears.
- A pick after two starts a new measurement, like Fusion.
- Esc drops Measure's picks, the next Esc closes it.

### Bodies

- A whole body is a pick too: its Parts row pressed while Measure is
  open or selected before it opened, and in a Part the pick list's body
  entry. Two picks measure a body's minimum distance like a face's.
- In an Assembly the pick list has an entry for the part under the press and
  for each placed Assembly around it, and the row of a part inside a placed
  Assembly picks it too (`assembly.md` section 16). Such a part measures where
  the open Assembly places it, with the materials its own document sets.
- A press on a picked part's row, or its body entry, drops it, unless it
  is the only pick, which Esc or a click on empty space drops.
- A picked body draws its edges in the selection color, like a part
  selected in an Assembly.
- Hiding a picked body drops its pick.
- A body measured alone lists Volume, Mass, Surface area and Center of mass,
  and its center of mass draws as a dot in the view, where an Assembly
  places the part.
- The mass is the volume times the density of the body's material
  (`materials.md`), in g, and in kg from 1,000 g on, with six significant
  digits, in every document whatever its length unit. It follows a change
  of the material at once and computes no volume again.
- Without a material Measure says "Mass: no material. Set one with
  Material and color… in the Parts panel.", in an Assembly "Mass: no
  material. Set one in Leg.", and with one that has no density "Mass: PLA has no
  density."
- A Part's body is of one density, so its center of mass is the centroid
  of its volume. A placed part of several bodies weighs each with its own
  material, and its center of mass is weighed by them. While one of them
  has no mass, the center is that of the volume.
- The volume shows in the cube of the document's length unit (mm³), the
  surface area in its square (mm²), the center of mass like a point's
  position. Volumes and areas, a face's too, show six significant
  digits, so a small one never reads 0 in meters.
- Volumes, areas and the center of mass add up over each face until
  they settle, so the digits shown are right on a spring cut across its
  wire too, where the kernel's own sums miss by up to a tenth. So does
  the length of an edge, which the kernel gives 1% too long for a whole
  ellipse of 50 by 10 mm.
- A body that is not a closed solid (a surface or an open shell from an
  import) lists its surface area and says "Not a closed solid, so it has
  no volume or mass." in place of the volume, mass and center of mass. A
  body the
  kernel can't measure says "This body can't be measured."
- A body's values compute once when it is picked, and again only when the
  body's shape changes, not when an Assembly moves the part.

### Measuring takes a while

- A distance between bodies or faces with many holes takes the kernel
  seconds, with a thousand faces minutes. The window keeps working
  meanwhile. The Selection row shows at once, and the panel says
  "Computing the distance." until the values land, for a body measured
  alone "Computing the volume.", for another pick alone "Computing its
  size."
- A measurement that takes under 16 ms shows with the pick, without that
  line in between.
- When the kernel has no distance for two picks, or the Web Worker fails, the
  panel says "This distance can't be measured."
- Another pick, a dropped one, Esc, closing Measure or the tab and a
  change of the model stop a distance that still computes. Nothing of it
  shows later.
- On the web a Web Worker computes a large measurement and the page any
  other. When the worker can't start, the page computes it and waits.

## Sections

- Sections are saved per user in `PersistentUserData`, outside undo like
  the camera.
- Each one is a row with an eye in the Views panel, above the named views
  (`ux-core.md` section 5.1), which shows once one exists.
- Shown sections cut together: the view keeps what every plane keeps. At
  most six cut at once, the open draft first, and the rows of the others
  say so.
- Section (`V`) opens the panel on a new section, a double-click or the row
  menu (Edit, Show or Hide, Delete) on a saved one. A new section opened
  while a datum is selected in the view cuts on that datum (Offset 0),
  where a plane picked in the panel cuts through the middle of the model.
- The panel edits a draft: Accept saves it and shows it, Cancel drops the
  changes, Esc stops picking a plane or closes an unchanged panel.
- Its Plane field has the origin planes as XY, XZ and YZ buttons under it
  like Datum's, so a plane inside the body picks too. Picking a valid
  replacement clears the missing plane warning at once. Cancel restores
  the saved plane and its warning.
- Picking a plane sets the offset through the middle of the box around the
  model built to its end, along the plane's normal (into the body for a
  face), and hides the side toward the camera, so the cut shows its cap
  like Fusion's.
- Recalling a named view shows its sections as rows of their own, named
  after the view, and hides the others (`named-views.md` section 1).
- The row being edited greys its eye. A row shows lost only when its face
  or datum is missing from the model built to its end, not while it is
  hidden or edited.
- A face lying on a plane goes with its body. Where two bodies touch on the
  plane, in a Part or between the parts of an Assembly, the kept body's face
  there shows, unhatched since it is no cut, with its edges, and picks.
  Nothing of the removed one is left, and Flip swaps the two. Up to
  0.0005 mm beside the plane counts as on it, for rounding, so an Offset of
  0.001 mm already cuts one of the bodies there.

## Caps

- Caps draw white with fine ink hatching at 45 or 135 degrees, and an ink
  outline where the planes cut the faces and where two caps meet.
- Each body hatches in a look of its own, in an Assembly each instance's
  bodies: the angle alternates from one body to the next, the spacing
  changes every two bodies and the drafting style (single lines, pairs of
  lines, lines alternating with dashed lines) every eight, so a look comes
  back after 24 bodies. Touching bodies usually differ, and the outline
  always separates them.
- Where the caps of overlapping bodies lie on each other, the hatching of the
  body that counts first shows.
- Where several planes cut one body, each of its caps hatches differently.
- A body keeps its hatching while the model rebuilds and while other bodies
  or instances hide. Bodies count in the order they were made, instances in
  the Parts panel's order.
- Caps never pick. An edge in the cutting plane does, one behind a cap
  doesn't.
- A sketch's slice shows a light slab instead, hatched per body like the
  caps but faint, outlined in gray where the plane cuts the faces.
- Caps and the slab sit just behind their plane in depth: edges on or in
  front of the plane draw over them, and what lies deeper in the cut solid
  hides behind them.

## Left out

- A mass unit beside g and kg.
- One summed mass and center of mass of a whole Assembly or of several
  picked bodies.
- Moments of inertia.
- The axis of a torus, a sphere or another revolved face that is not a
  cylinder or cone.
- Drawing the plane or axis distance in the view.
- Plane distance of flat faces that lie on a spline surface, as for
  their Angle.
- Finding the distance between two large bodies faster: the kernel
  compares every face, edge and corner of one with each of the other that
  may be as near.
