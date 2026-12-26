# Joint snaps: arc ends, hole centers, cylinder ends and sphere centers

Scope: four snaps the Joint dialog adds to those of `joint-alignment.md`
(snap frames, section 1) and the picking rule of `model_picks::snap_at`,
and how a pin seats in its hole.

Input: "joint edge endpoint and cylindrical face snaps" and a test
report: "A Revolute joint from a hole's top center to a pin's end
center seats the pin on the plate, not in the hole, only an Offset found
by trial puts it in. A hint or a snap along the hole axis would help
newcomers." Then the test round of 2026-12-23: a click on a ball does
nothing, so a joint can't hold a ball in its socket.

## What the user does and sees

The Joint dialog picks Snap 1 and Snap 2 as before: the face under the
cursor is tinted, its candidates show as hollow markers and the one a
click takes as a triad with its name beside it.

- Arc ends: an edge that isn't closed and isn't straight (an arc, a
  spline) offers both its ends as corners ("Corner"), an arc next to its
  center. A full circle has no ends. At an end Z is the normal of the face
  the snap is picked from and X runs across the edge into that face, along
  the edge's direction at that end, like a straight edge's ends. A flat
  face offers them within 16 px like its other edge snaps, a fillet or
  another curved face without an axis as the nearest of its edges' snaps.
- Hole centers on a flat face: a flat face offers the center of a circular
  edge of its own (a hole's, a rounded corner's arc) while the cursor lies
  within the edge pick radius (12 px, 20 px under touch density) of that
  edge, after the snaps within 16 px of the cursor and before the face's
  center. So a large hole's center needs no aim at the center, also in a
  view straight down the hole. A face center off the face's material, in
  a hole, gives way to the circle centers, so a hole wins over the ring
  around it, like Fusion.
- Cylinder ends: where a cone offers the center of its rim (the rim
  nearest the cursor within 16 px, or in the third of the face next to
  it), a cylinder offers its end at that rim when the rim is closed
  ("Cylinder end"), and elsewhere its axis middle like a cone. A flat face
  offers a hole's cylinder end in place of the hole's center, both beside
  the rim and within 16 px of the center, so aiming at a hole from the
  plate or from its wall gives the same snap. A center within 16 px stays
  a circle center while another circle of the face shares it (the ring at
  a tube's end), since it can't tell which cylinder is meant. A pin's end
  face offers its rim center and face center as before, never the pin's
  cylinder end, which only its wall offers.
- Sphere centers: a spherical face offers one snap, the center of its sphere
  ("Sphere center"), wherever the cursor lies on it. A whole ball, a ball on a
  stem, a socket, half a ball and the rounded corner where three fillets meet
  all do. The rims and corners of the face are not offered from it, also
  within 16 px, since next to its rim a socket would else take the rim's
  center in place of the ball's. The flat face around the rim offers the rim's
  center as before. Only an edge between two spheres, as on a lens or where
  two balls grew into each other, still offers its rim center within the reach
  of an edge pick, since no other face does. The marker shows through the
  model, like the middle of a cylinder.

So a click on a hole from the plate, which used to store the plate's face
center or the rim's circle center, now stores the hole's cylinder end, and
a pin picked by its wall can seat in it where a joint picked as before
faced the plate.

A cylinder end has the frame of the rim center at the same spot: Z is the
outward normal of the flat face across the rim, so it points out of the
material (up at the top end of a pin and of a through hole, down at their
bottom ends, back into a blind hole at its floor), and along the axis away
from the cylinder where no flat face lies across the rim. A chamfered or
filleted pin ends where its cylinder ends, at the start of the chamfer,
like Fusion's snap on the cylinder's own rim. An end picked before the rim
was chamfered or filleted stays where it was, see "What is stored".

An end is open when its Z points away from the cylinder (the material or
the hole goes on past it) and closed when Z points back along it (a blind
hole's floor, the plate under a standoff, a bolt head's underside over its
shank, a counterbore's floor over its large bore). The cylinder is a boss
when the material lies inside it (a pin, a shaft, a tube's outside) and a
hole otherwise (a bore, a tube's inside).

The joint turns the first part so the two Z axes face each other, like two
faces touching (`Joint::facing`). A joint has one exception: when both snaps are open
cylinder ends, one a boss and the other a hole at least as wide, it seats
the boss inside the hole, both Z axes pointing the same way, so the two
picked ends are flush. A boss up to a millionth of the hole's radius wider
still fits (`snap::FIT_TOLERANCE`), so a pin modeled at the hole's radius
seats. Only the picked cylinders count, never another one ending at the
same spot. A face center or circle center never seats, so a part picked by
its end face stands on the hole like two faces touching, as in the build
of 2026-11-30. Flip turns the result round. A joint with no cylinder end
keeps the facing it had, so joints saved before cylinder ends place their
parts as before.

The fit is judged at every build, so a parameter that grows the pin past
the hole turns a seated joint into one facing the hole. While the boss
seats and Flip doesn't turn it out of the hole, the Joint dialog says
"Seated in the hole" beside Flip. Any other joint says nothing of a hole,
since it can be right too, like a bolt whose head lies on the rim, a pin on a
flat face or two links on one axis. The tip of a Joints row with no error or
warning says what the joint does, "Pin turns on Plate", with "Seated in the
hole" after it where the dialog says so. There is no warning when that
changes.

So with no Flip and Offset 0, for a plate 1 thick with a hole of radius 2,
a pin of radius 2 (fits) and 30 long, and a knob of radius 5 (too wide):

| Snap 1 on the moving part | Snap 2 | Result |
|---|---|---|
| pin, cylinder end, bottom | hole, cylinder end, bottom | pin upright in the hole, bottoms flush |
| pin, cylinder end, top | hole, cylinder end, top | pin upright in the hole, tops flush |
| pin, cylinder end, bottom | hole, cylinder end, top (picked from the plate) | pin upside down in the hole, its bottom flush with the plate top, sticking out below |
| pin bottom face or its rim center | hole, cylinder end, top (picked from the plate) | pin standing on the plate over the hole |
| pin bottom face | hole, cylinder end, bottom | pin upside down under the plate, its bottom against the plate's bottom |
| knob, cylinder end, bottom, or its bottom face or rim center | hole, cylinder end, top (picked from the plate) | knob standing on the plate over the hole (too wide) |
| pin, cylinder end, bottom | hole, cylinder middle | pin upright, its bottom at the hole's middle |
| bolt head underside | hole, cylinder end, top | bolt on the plate, its shank down through the hole (the face ends two cylinders) |
| pin bottom face | hole, rim center, bottom | pin upside down under the plate, as before |
| plate A, hole's cylinder end, bottom | plate B, hole's cylinder end, top | plate A on plate B, the holes lined up (two holes) |
| shaft, cylinder end, bottom | shaft, cylinder end, top | shafts end to end (two bosses) |
| pin, cylinder end, bottom | blind hole, cylinder end at its entrance | pin in the hole, its bottom flush with the entrance, through the floor when longer than the hole: the snaps put that end at the entrance |
| pin bottom face, or knob bottom face | blind hole, cylinder end at its entrance | standing against the plate at the entrance, outside the hole |
| pin top face, or cylinder end, top | blind hole, cylinder end at its floor | pin in the hole, its top on the floor (closed end) |
| tube outside, cylinder end, bottom | hole, cylinder end, bottom | tube upside down under the plate (wider than the hole) |
| tube end face | hole, cylinder end, bottom | tube upside down under the plate (the face ends two cylinders) |
| tube bore, cylinder end, bottom | pin, cylinder end, top | tube over the pin's top, ends flush |
| pin, cylinder end, bottom | tube bore, cylinder end, top | pin in the tube from its top |
| pin, cylinder end, bottom | counterbore, small bore's end at the counterbore floor | pin up through the small bore from the floor |
| pin, cylinder end, top | counterbore, large bore's end at its floor | pin under the floor (closed end) |
| tube bore, cylinder end, bottom | standoff outside, cylinder end, top | tube over the standoff, ends flush |
| pin, cylinder end, bottom | standoff bore narrower than the pin, cylinder end, top | pin standing on the standoff (too wide) |
| pin, cylinder end, top | standoff outside, cylinder end at the plate | pin upside down on the plate (closed end) |
| chamfered pin, cylinder end where the chamfer starts | hole, cylinder end, bottom | pin in the hole, the chamfer below the plate |

A Revolute or Cylindrical joint on these snaps turns the pin about the
hole axis, a Slider or Cylindrical slides it along, and the limits of
`assembly.md` read along the same axis.

A sphere center has the axes of the sphere itself: Z runs along the line the
ball was revolved about, a quarter turn counterclockwise in the sketch from
the side its half circle was drawn on (up for a half circle on the right of an
upright line, down on the left), and X lies across it where the revolve
starts. They turn and move with the part, so a Move step, another place in the
assembly or another build never flips them, and neither do the size of the
ball, the direction of the axis picked for the revolve or a cut into the ball.
Redrawing the half circle on the other side of its line does, and starting the
revolve elsewhere (Symmetric, two sides) turns X.

A rounded corner takes its axes from one of the faces it joins, and which one
depends on the order its edges were picked in. Unpicking an edge of the Fillet
and picking it again can turn a part joined there by 90 degrees.

A mirrored half of a ball has the mirrored axis, so in a ball made of a dome
and its mirror image the two halves point opposite ways. The kernel can also
join them into one face, which keeps the axis of either half, and a hole or a
stem added before the mirror can change which. A joint there may need Flip after
such an edit.

In a hollow sphere (a socket) Z runs the other way. The joint turns the two Z
axes against each other, so a ball in a socket stands as both were drawn: stem
up and opening up in their parts, stem up out of the opening in the assembly.
When the two half circles were drawn on different sides of their lines the
ball would hang upside down, so the pick that completes a ball and a socket
turns Flip on then (`Joint::flip_as_drawn`), and off when it is not needed.
The ball can still stand half a turn around its line, which Angle corrects.
The dialog decides this once, at the pick, and stores it in `flip` like a
press on Flip: a build never judges it again, a later pick of another snap
does. A press on Flip wins over every later pick, and picks in the dialog of a
joint accepted before leave Flip alone. Two balls, or two sockets, turn one
part upside down like two faces touching. Flip turns the result round. A
sphere has no seating line in the dialog and the two radii are not compared,
since a ball in a wider socket is as common as one that fits.

Each build judges each joint's seating once (`Joint::seats_inside`) and
keeps the joints it seated in `BuiltAssembly::seated`, which the joint
overlay, the dialog and the Joints row read while drawing.

## What is stored

```rust
// modeling-module/src/snap.rs
pub enum SnapGeometry {
    ...
    /// The end of a cylindrical face at its closed circular edge `rim`.
    CylinderEnd { face: Box<TopoRef>, rim: TopoRef },
    /// Center of a spherical face, Z and X along the axes of its surface, Z
    /// reversed in a hollow one.
    SphereCenter(TopoRef),
    ...
}
```

- `CylinderEnd` is a new variant, so saved joints read as before. It
  stores the cylinder face and the rim edge like `EdgeMidpoint` stores its
  edge, and the snap's `on` stays empty, so `Use the other face` doesn't
  show for it. The end follows the rim's name: turning the extrude that
  made the pin round keeps the end at the same rim. A rim drawn again
  repairs the snap when it lies where the old one did and warns ("Snap 1
  was found by its position, check it." with Pick again), like every snap
  reference repaired after its name went (`joint-alignment.md` section 1).
  A fillet or chamfer added over the rim later doesn't move the end: it
  stays at the center of the rim as it was before, on the circle between
  the rounded face and the flat face at the end, also after a resize, and
  there is nothing to check, so nothing warns (`naming.md` section 10).
  When the rim is gone, no such circle is there and the wall still is,
  the snap goes to where the same wall ends now on the same side, with
  the same warning. So a pin rises with a plate whose face around the
  hole is extruded, and an end whose rounding took the whole flat face,
  was rounded again or was cut off goes to where the rounding starts.
  This holds only when the wall has exactly one closed rim on that side,
  on the same axis, with the wall's radius and open or closed like the
  old one. Otherwise, as when a slot cuts the hole in two, the snap fails
  like other snaps ("The edge this joint used is no longer in the part.
  Pick the snap again.").
  On the side a hole was not drilled from, the longer wall comes out as two
  faces with the old rim between them. A snap picked from assembly version 15
  on knows that the wall ended there, so it goes on over every such seam to
  the end of the last face, with the same warning. The wall ends at a real
  step: a counterbore, a wider or narrower bore, a chamfer or a rounding. A
  rim picked between two such faces stays where it is. A joint saved before
  version 15 doesn't know how the wall lay, so it stays at the old rim as it
  did, and follows the wall only once its snap is picked again. When its rim
  is gone, it first tries the nearest rim, however far away.
  A face that isn't a cylinder fails with "A cylinder end needs a
  cylindrical face. Pick another snap." (`SnapError::NotCylinder`).
- `SphereCenter` is a new variant too, from version 16 of the assembly module
  on (`saved-format.md` section 2), so an older build refuses a project
  holding it instead of dropping the joint. It stores the spherical face
  alone and `on` stays empty. When the face lost its name the build repairs
  the snap by the face's neighbors or fingerprint and warns, and when no face
  is near enough it fails with "The face this joint used is no longer in the
  part. Pick the snap again.", both as for a face center. A face that isn't a
  sphere any more fails with "A sphere center needs a spherical face. Pick
  another snap." (`SnapError::NotSpherical`).
- The joint stores no facing: whether a boss end meets a hole end it fits
  is read from the two parts at every build, and `flip` turns the result
  round.
- `Vertex` already stored the vertex and edge. It now also resolves on a
  curved edge instead of failing with "An edge snap needs a straight edge".
- The other snaps keep their frames.
- Measure picks the same points as before: the ends of curved edges stay
  out of it.

## Kernel (`occara`)

- `Face::cylinder_span`: the axis points at both ends of a cylindrical
  face's extent along its axis, and whether the face is a boss (its
  outward normal points away from the axis).
- `Face::edge_tangent`: the direction the face's boundary runs along an
  edge at one of its vertices.
- `Face::sphere_axes`: the center of a spherical face, the directions of its
  surface's own Z and X axes and whether the face is a boss.

All reach Rust as `Result` like their neighbors.

## Left out

- Ends on cones and tori (a countersink offers its rim centers),
  and an axis point at a picked height (Fusion's "between two faces"
  origin).
- Ends of a cylinder whose rims aren't circles (a hole through a curved
  wall): it offers its axis middle as before.
- Middle points of curved edges.
- Spheres in imported files that hold them as free form faces, which offer the
  snaps of their edges, and the center of a sphere in Measure.

## Debug driver

No new messages: snaps are picked with `move`, `press` and `release` as
before, and `dump` names the hovered candidate's kind
(`CylinderEnd`, `SphereCenter`, `EdgeEnd(0)`) like the others.

## Acceptance

1. A plate with a through hole and a blind hole (grounded), a pin that
   fits and is longer than the plate, and a knob wider than the hole: each
   row of the table places the part as it says, and a joint with no
   cylinder end places it as before.
2. A `Vertex` snap at the end of an arc has Z along the picked face's
   normal and X across the arc's tangent there, into the face.
3. Hovering a cylinder's side near its bottom offers its bottom end, in
   the middle the cylinder middle. Hovering a flat face within 12 px of a
   large hole's rim, or within 16 px of a small hole's center, offers the
   hole's cylinder end, and a pin's end face offers no cylinder end.
4. In the app: a pin in a through hole picked from the plate seats and
   the dialog says "Seated in the hole", a knob wider than the hole picked
   the same way stands on the plate and says nothing of a hole,
   screenshots.
5. Turning the pin's extrude round after the joint keeps the pin's seated
   end at the same rim. A rim drawn again at the same place repairs the
   snap and warns on the Joints row and in the dialog. A fillet or chamfer
   over the rim leaves the joint where it was, without a warning, and one
   that takes the whole end moves it to where the wall ends and warns.
6. Extruding the face around a through hole, on either side or on both,
   keeps each pin at its own end of the hole and warns. When a slot cut the
   hole in two before, the joint says that its edge is gone.
7. Hovering a ball, a ball on a stem and a socket, in the middle and next to
   their rim, shows one marker at the center of the sphere, named "Sphere
   center". A ball on a stem joined to a socket stands with its stem out of
   the opening, however the socket lies in the assembly and on whichever side
   of their lines the two half circles were drawn.
8. The frame of a sphere center turns with its body through any Move step,
   also across the horizontal and upside down, and stays through a change of
   the radius. When the ball is cut away the joint names the lost face.
