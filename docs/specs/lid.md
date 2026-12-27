# Lid

Scope: the Lid step of a Part. One click on the rim of a hollow body makes a
plate that lies on it, with a lip that reaches into the opening.

Builds on: pick fields (`picking.md`), face names (`naming.md`), the step
dialogs (`steps.md`), handles (`ux-core.md`).

## What the user does

1. Lid sits after Draft in the Create group, in the toolbar and the tool
   gallery. The tool search also finds it by cover, cap, box, enclosure and
   snap fit. It is greyed with "Make a body first" while the part has no
   body. It has no key. A selected flat face that is mostly opening offers it
   first in the suggestion bar and leaves out Shell.
2. The dialog shows a Rim field, then Thickness, Lip height, Lip thickness and
   Gap in the project's unit. A click picks the rim face or one of its edges,
   the edge first where one is near, since a thin wall is hard to hit. A
   selected flat face or edge seeds the field.
3. The buttons Tight 0.1, Sliding 0.2 and Loose 0.4 mm under the Gap set the
   usual gaps between printed parts. The button of the gap the step has is
   lit. The field takes any other length and expressions like every number.
4. The first lid starts at a Thickness of 2, a Lip height of 4, a Lip thickness
   of 1.6 and a Gap of 0.2 mm, later ones at the four numbers accepted last.
5. An arrow stands in the middle of the plate. Dragging it sets the Thickness.
6. `Snap fit` below the gaps is off at first. On, the lid clicks into the box,
   and a Snap size field below it says how far its ridges stick out, 0.5 mm at
   first. The view shows the ridges green and what the grooves take red. While
   the arrow is dragged the snap is left out and comes back on release. A later
   lid starts with the snap and size accepted last.

## What the step makes

- The plate has the outline of the rim and lies on it. The lip goes down along
  the edge of the opening, the Gap away from it.
- The lid is always a part of its own. It touches the body at the rim, so
  Interference lists the two as touching.
- A rim is a flat face with a hole that goes down into the body and with
  nothing of that body above it.
- A screw post or rib that touches the wall gets the lip around it, also when it
  ends below the rim but within the Lip height. When it cuts the opening apart,
  each part gets a lip. A post that stands free gets no lip around it, so it
  has to keep clear of the lip along the wall.
- Where a part of the opening smaller than a tenth of the largest is cut off, or
  a shelf fills more than a tenth of an opening within the Lip height, the
  dialog says "A part of the opening gets no lip." It says nothing about a
  pocket less than about 1 mm wide, like the one behind a screw post in a corner.
- Screw posts go before the lid in the Design tree. A lid touches the box, and an
  Add fuses every body it touches (`steps.md`), so a post added after the lid up
  to the rim makes box and lid one part.
- Every opening in the rim gets a lip. Those smaller than a tenth of the
  largest, like screw holes, are only covered, and the dialog says "A small
  opening is covered without a lip.", or how many.
- On a rim with a step, a pick on the top face makes a lid that lies on top.
- The lip is straight. On a wall that leans into the box it keeps the whole Gap
  from the wall at its tip, so the gap grows towards the rim: at 3 degrees and
  a lip of 4 mm from 0.2 to 0.4 mm.
- A Gap is 0 or at least 0.001 mm: "Enter 0 for no gap, or a length from
  0.001 mm up, like 0.2 mm."
- Names (`naming.md`): `Lid` with the part of the lid a face is (`Top`,
  `Side`, `Underside`, `LipOutside`, `LipInside`, `LipEnd`, `Ceiling`). The
  rim is the first parent, and a side has the face of the body beside its edge
  of the rim as the second. So picks on a lid survive other sizes.

## Snap fit

- Every side of an opening gets a ridge on the lip and a groove in the wall
  across from it, half as long as the side and at most 30 mm, in its middle
  and half way down the lip. A closed curve like the rim of a can gets four,
  a short one fewer, 12 mm of it for each.
- The ridge sticks out by the Snap size. Its crest is 0.4 mm wide, one line of a
  common nozzle, and its slopes stand at 45 degrees, so it prints without
  support and the lid opens again.
- The groove is the ridge larger by the Gap on every side. It takes the Snap
  size out of the wall. So a side has to give the Snap size less the Gap to let
  go, 0.3 mm with the start values.
- The groove belongs to the box. The step changes the box and adds the lid, and
  one Undo takes back both. The box stays the same part, and its faces keep their
  names.
- A side gets no ridge when it is shorter than 12 mm or curves into the opening.
  It also gets none where the wall has no room: a hole behind the ridge, or less
  than 0.4 mm of wall left somewhere around the groove. That is measured from the
  groove to every other face of the box, so a slot in the outside counts wherever
  it is, and to the grooves on the other side of a wall. The dialog then says
  "One side has no room for the snap.", or how many.
- Print lays the lid and the box side by side, although no straight pull takes
  them apart (`print.md`).
- On a wall that leans into the box the ridge reaches less far into it, since
  the gap is wider there.
- Names: `Ridge` on the lid and `Groove` on the box, with the parents of the lip's
  side. Each says which face it is (`Top`, the slope next to the plate, `Crest`,
  `Bottom`, `Start` or `End`), which of how many sides beside the same face of the
  box it is on, and which of how many places along that side, seen from above with
  the opening to the right. Places without a ridge are counted too. So a pick on a
  ridge that goes away never moves to another ridge without a word. When a can gets
  smaller and takes three ridges instead of four, the picks on them are found again
  by where they were, with the usual warning (`naming.md`).

## When there is no lid

The step fails and leaves the body as it was. The first four offer Pick again.

- "Pick the flat rim around an opening.": a face that is not flat, has no
  hole, or whose hole is filled by a boss.
- "This rim has a gap. Pick one that runs all the way around.": a notch, as
  for a cable, cuts the rim.
- "Something stands above this rim, so a lid can't lie on it.": a handle, a
  taller wall beside it, or the lower face of a step in the rim.
- "The picked rim is no longer in the model. Pick it again."
- "The opening is too narrow for this lip. Make the lip thinner."
- "Something in the box is in the way of the lip. Make it shorter or thinner."
- "Lid needs a body. Make a body first."
- "The app can't build a lid on this rim. Try another gap or lip thickness.":
  the kernel fails, or makes a broken solid.

With Snap fit on, also when no side gets a ridge:

- "The wall is too thin for the groove of this snap. Make the snap smaller or
  the wall thicker."
- "The snap only holds when it is larger than the gap. Make it larger."
- "The lip is too low for this snap. Make the lip higher or the snap smaller.":
  less than 0.4 mm of wall would stay above the groove.
- "The snap would not reach into the wall. Make it larger.": the wall leans away
  or has a hole there.
- "No side of the opening is long and straight enough for a snap. Turn Snap fit
  off."
- "The app can't make this snap. Try another snap size or lip height.": the
  kernel fails.

## How it is built

- Outlines of lines and arcs are moved by the kernel's
  `BRepOffsetAPI_MakeOffset`, others by moving the walls of a block extruded
  from them with `BRepOffset_MakeOffset`. The first makes invalid outlines
  from splines, the second fails where the radius of an inner corner is the
  distance.
- The solid is put together from its faces. Joining plate and lip with a
  boolean took 2 to 6 s on spline outlines, this takes a few milliseconds.
- The free part of an opening is only looked for when the lip of the whole
  opening does not fit, since that takes a boolean too.
- The step checks its result: points along the lip keep the Gap from the body,
  and none of the body's faces that reach into the lip's height may enter the
  lip, which is an exact intersection. Only the walls the lip runs along are
  left to the points, since intersecting two curved walls side by side takes
  seconds.
- Moving a corner by exactly its radius fails beside a spline, so the step then
  tries a thousandth less. A smaller corner beside a spline still fails, and the
  dialog says that the app can't build the lid.

- Ridges and grooves are made without a boolean where the wall runs straight down
  from the edge of the rim: the wall gets a hole and the faces of the ridge close
  it. On spline walls a boolean took 5 to 12 s for this, which takes under one. A
  leaning wall or a rounded edge of the rim is cut with a boolean.
- A few points in the wall tell most walls that are too thin. What passes is
  measured with the groove itself, since a slot can lie between the points. At the
  end no face of a groove may cross another face of the box.

## What is stored

A new step kind, so nothing saved before changes, and a higher version of the
modeling module (`saved-format.md` section 2):

```rust
ModelingOperation::Lid(Lid)      // appended
ModelingChange::Lid(LidChange)   // appended

#[serde(default)]
pub struct Lid {
    pub rim: Option<TopoRef>, // the face or one of its edges
    pub thickness: f64,       // in mm like the others, 2 by default
    pub lip_height: f64,      // 4
    pub lip_thickness: f64,   // 1.6
    pub gap: f64,             // 0.2
    pub snap: bool,           // false
    pub snap_size: f64,       // 0.5, kept while snap is off
}
```

`LidChange` sets one field each.

## Left out

- A lid sunk into a step of the rim.
- A notch or slot to open a snapped lid with a coin or a screwdriver.
- Screw holes in the lid above the posts of the box.
- A rim that is not flat or has a gap.

## Debug driver

`msg add:lid` opens the dialog, `msg field:rim` picks its Rim,
`msg value:MM` sets the Thickness, `msg value:lip_height=MM`,
`msg value:lip_thickness=MM` and `msg value:gap=MM` the others, and
`msg gap:<tight|sliding|loose>` presses a button under the Gap. `msg snapfit`
toggles Snap fit, and `msg value:snap_size=MM` sets its size.
