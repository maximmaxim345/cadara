# Gear

Status: built after 0.1.

Scope: the Gear step of a Part. A gear with straight teeth is one dialog:
pick a center, type the number of teeth, accept. Its Type is a gear with
teeth outside, a ring with teeth inside or a rack, the straight bar a gear
rolls along. Any two of the same Module run together, and the dialog says
where to put the second one. In an Assembly a motion link reads the teeth of
two gears, a gear in a ring or a gear on a rack and puts them into each other
(`assembly.md` section 15). Slanted teeth are left out here ("Later").

Builds on: the step dialogs (`steps.md`), value boxes and drag handles
(`ux-core.md` section 2.4), what a click picks (`picking.md`), face and
edge names (`naming.md`) and saved files (`saved-format.md`).

## What the user does

1. Gear sits in the Create group after Coil, before Rib, in the toolbar
   and the tool gallery, and the tool search finds it by its name and by
   "cog", "cogwheel", "spur", "pinion", "involute", "rack", "ring gear" and
   "planetary". It is never greyed:
   on an empty part it makes the first body. It has no key.
2. The dialog shows, top to bottom:
   - Center, a pick field.
   - Type, segment buttons Outside, Ring and Rack.
   - Teeth, a whole number from 8 to 200, for a Ring from 20.
   - Module (mm), the size of the teeth, from 0.5 to 20.
   - Width (mm), how far the gear is extruded.
   - Back (mm), only for a Ring and a Rack: how thick it is behind the
     bottoms of its teeth.
   - Play (mm), between this gear and a second one, from 0 up.
   - Turn (degrees), which turns the teeth about the center.
   - Outer diameter (mm), read only: across the tips, Module times Teeth
     plus 2. For a Ring it is that of the whole ring, and a Rack shows its
     Length (mm) in this place, Module times Teeth times pi.
   - Operation, segment buttons Add and New body. There is no Subtract,
     since a hole in the shape of a gear is no Ring: the tips of a gear in
     it would touch its bottoms.
   - Teeth of a second gear, a calculator that is not part of the step,
     with one line under it: "Put its center 40 mm from this one along the
     part's X and set its Turn to 9 deg." A Ring calls it Teeth of a gear
     inside, a Rack Teeth of a gear on it.
3. A new Gear is an Outside one with 20 teeth, Module 2 mm, Width 10 mm,
   Play 0.4 mm, Turn 0 and Add. Back starts at 5 mm. Changing the Type
   keeps every number, so a gear turns into the ring or rack that runs
   with it. It opens on the origin with no field picking, so an empty part
   shows a gear 44 mm across at once.
4. Center takes a flat face, a round edge or a sketch point, and starts as
   the part's origin. One pick fills it and ends picking. Its x, shown
   for every center but the origin, puts the gear back there and picks
   nothing. While it picks, the preview is off, so the
   body under the gear can be picked, and every point of the shown
   sketches shows. A sketch point under the cursor wins over an edge, and
   a round edge over a face.
   - Flat face: the gear sits on the face's center and grows out of it.
     The center is the middle of its area without the holes, the point
     Joint offers for it.
   - Round edge, a whole circle or an arc: the gear sits on its center and
     grows out of the flat face the edge bounds. An edge between curved
     faces has none, and the gear grows toward the part's upper side.
   - Sketch point, also the center of a circle: the gear grows along the
     sketch's normal. The sketch stays shown, so its other points take a
     second gear and its circles the bore.
5. A flat face, a round edge or a sketch circle selected before Gear opens
   fills Center (`picking.md`, The selection seeds the tool).
6. Width has an arrow in the view, like Extrude's Depth.
7. Teeth, Module, Width, Back, Play and Turn take parameters and
   expressions.
8. The bore is a Hole on the gear's face or on the same sketch point.
9. A Rack lies along the X the Turn starts from, with its teeth pointing
   along Y. The Center is the middle of the line a gear rolls on, one
   Module below the tips. The bar ends in the middle of a gap at each end,
   so two racks put end to end go on as one.

## Two gears that run together

1. Both need the same Module. Their axes then sit Module times the sum of
   both numbers of teeth, divided by 2, apart. The calculator works that
   distance out, and it never depends on Play.
2. Play is the way one gear can be turned while the other is held still,
   measured along the circle of Module times Teeth across. Half of it
   comes off this gear's teeth and half off the other's, so both gears of
   a pair take the same Play. A gear with another Play still runs: the
   pair then has the mean of both.
3. For Turn the calculator reckons with a second gear whose center lies
   along the X direction of this one, and gives the smallest Turn from 0
   up that puts the first gear's teeth in the middle of the second's gaps.
   At no Turn the first tooth points along that X. The line names it by
   the Center: "the part's X" on the origin, "the sketch's X" on a sketch
   point, "the X of a sketch on this face" on a flat face and "the X of a
   sketch in the plane of this edge" on a round edge. A face and the points
   of a sketch on it have the same X, so either can hold either gear.
4. The number typed there starts at 20, takes what Teeth takes, and stays
   while the tab is open. Enter in it leaves the dialog open, and Esc puts
   back what it held before the typing. It is never saved and no undo step.
   A refused one shows its hint above the footer and doesn't block Accept.
5. For a Ring the second gear stands inside, Module times the difference of
   both numbers of teeth, divided by 2, from the ring's center along the
   same X. It has at least 8 teeth fewer than the ring, since with less
   difference the tips of the two hit each other beside the place they run.
   For more the line says "This ring takes a gear of 8 to 32 teeth. More
   jam in it.", which is no error, since the calculator may hold more from
   before the ring got smaller.
6. For a Rack the second gear stands over the middle of the bar, Module
   times its teeth, divided by 2, from the Center: "Put its center 20 mm
   from this one toward the tips of the teeth and set its Turn to 9 deg."

## The tooth

The shape is fixed for good, since saved gears must build the same in
every later version ("What is stored").

- The sides are involutes of a 20 degree pressure angle, the standard
  shape for gears, so any two gears of one Module run together. The angle
  is not a choice in the dialog.
- The tips reach one Module past the pitch circle, the roots 1.25 Modules
  inside it, which leaves a quarter of a Module of air at each tip.
- The root is the curve a cutting rack leaves whose tips are rounded by
  0.38 Module. It is round where teeth break and never touches the other
  gear.
- At 17 teeth and fewer that rack cuts into the foot of the tooth. The neck gets
  thinner, and the axis distance stays the simple rule above. Shifted
  teeth, the other cure, would change that distance.
- Play takes the same width off both sides of each tooth.

A Ring has gaps with the sides of a gear's teeth. Its tips reach only 0.6
Module inside the pitch circle, since longer ones cut into the roots of
gears with few teeth, and its bottoms 1.25 Modules outside it, with corners
rounded by 0.3 Module. Below 20 teeth its tips would lie inside the circle
the sides unroll from, so that is the fewest it takes. Every gear with at
least 8 teeth fewer turns in it with exactly the play asked for.

A Rack is the cutting rack itself: straight sides at 20 degrees, tips one
Module above the line a gear rolls on, bottoms 1.25 Modules below it and
corners rounded by 0.38 Module. Its sides and tips are flat faces.

Each tooth is four faces: its two sides, its tip and the root before it.
The sides of a gear and a ring are a smooth curve of 4 cubic pieces and at
most 0.00002 mm off at Module 2, the root of a gear one of 9 and at most
0.0012 mm off. The tips of both are part of a cylinder.

## What the user sees, in errors and notes

- "The face at the center is no longer in the model. Pick another
  center.", "The edge at the center is no longer in the model. Pick
  another center.", "The sketch point at the center is gone. Pick another
  center." and "The sketch of this gear was deleted. Pick another
  center.", each with Pick again on Center.
- "The face at the center is not flat. Pick a flat face, a round edge or a
  sketch point." and "The edge at the center is not round. Pick a round
  edge, a flat face or a sketch point.", when a step before it changed the
  face or the edge.
- "A ring needs 20 teeth or more. Enter more teeth." when a gear with
  fewer becomes a Ring or a parameter goes below.
- "Enter 200 teeth or fewer." when a saved gear asks for more than 1000
  (`MOST_BUILT_TEETH`), which Teeth itself never takes. One of 201 to 1000
  teeth still builds.
- "The play leaves the teeth no tip. Enter less play or a larger module."
  when the tip would be narrower than a tenth of a Module.
- "The gear could not be built. Try other sizes." when the kernel fails.
- Info lines, which block nothing:
  - "Below 12 teeth a gear runs less evenly.", only for Outside.
  - "The teeth are 0.62 mm wide at the tip. A 0.4 mm nozzle needs 0.8 mm
    for two lines." below 0.8 mm.
  - "Doesn't touch the body, so this becomes a separate part." like
    Extrude's.
- A number field refusing its text shows its hint: "Teeth: Enter a whole
  number from 8 to 200, like 20.", for a Ring "A ring takes a whole number
  from 20 to 200, like 40.", "Module: Enter a length from 0.5 to 20,
  like 2 mm.", "Play: Enter a length from 0 up, like 0.4 or 0.2 mm.".
- The errors of joining it with the body are Extrude's.

## What is stored

A new step kind, so nothing saved before changes. It raises the modeling
module to version 45 (`saved-format.md` section 2), the Type and Back to
version 64. A file without them holds an Outside gear.

```rust
ModelingOperation::Gear(Gear)
ModelingChange::Gear(GearChange)     // one variant per field

pub struct Gear {
    pub kind: GearType,  // Outside, Ring or Rack
    pub center: GearCenter,
    pub teeth: u32,
    pub module: f64,     // mm
    pub width: f64,      // mm
    pub back: f64,       // mm
    pub play: f64,       // mm
    pub turn: f64,       // radians
    pub new_body: bool,
}

pub enum GearCenter {
    Origin,
    Face(TopoRef),
    Edge(TopoRef),
    Point { sketch: Uuid, point: Uuid },
}
```

The outline is worked out from these numbers on every build with the
shared math functions and a fixed number of steps
(`gear_tooth.rs`, `gear_ring.rs` and `gear_rack.rs` in
`crates/modeling-module/src`), so it has the same bits on
every platform (`saved-format.md` section 11). A better tooth later is a
new field whose default is this one. `crates/replay-check/tests/gear.rs`
holds the bits of 40 gears and of the X on faces, and turns pairs of every
number of teeth through a whole pitch. `gear_types.rs` beside it does the
same for 20 rings and 20 racks and for gears in rings and on racks.

Every face is named by its tooth and its side, or as the gear's bottom or
top, the back of a Ring or Rack or an end of a Rack. Teeth count from the
one Turn points at, against the clock, in a Ring with it, and on a Rack
from the end X points to, so a
picked face keeps its name when any number of the gear changes. A tooth
that is gone after Teeth got smaller is reported like any other lost
face. After a change of the Type between a gear and a ring, a later step on
a tooth lies on the mirrored one, as the two count opposite ways round.

## Why these start values

| Value | Reason |
| --- | --- |
| Module 2 mm | At 2 every gear from 8 teeth up ends in tips at least 0.8 mm wide, two lines of a 0.4 mm nozzle. At 1.5 that takes about 20 teeth |
| Play 0.4 mm | Guides for printed gears name 0.2 to 0.4 mm for a pair, and printed teeth come out 0.1 to 0.2 mm too thick. Too loose rattles, too tight jams |
| Width 10 mm | A quick first print. Gears under load want more |
| Back 5 mm | A little more than a tooth is high at Module 2, so a ring or bar bends less than its teeth |

## Later

- Slanted teeth. Shifted teeth for small gears, as a number that starts at 0.
