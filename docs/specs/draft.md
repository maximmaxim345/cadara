# Draft

Status: built after 0.1.

Scope: the Draft step of a Part, Fusion's and Onshape's Draft for a first
release. Draft tilts picked faces of a body by an angle, so a molded part
lets go of its mold and a printed or cast wall gets its slope. The faces
turn about the line where they meet a neutral plane, where the body keeps
its size.

Builds on: pick fields and Plane fields (`picking.md`), datum planes
(`steps.md`, Datum planes), value boxes and drag handles (`ux-core.md`
section 2.4), the step dialogs (`steps.md`) and face and edge names
(`naming.md`).

## What the user does

1. Draft sits in the Create group after Shell, before Combine, in the
   toolbar and the tool gallery, and the tool search finds it by its name
   and by "taper", "tilt" and "slope". It is greyed with "Make a body
   first" while the part has no body. It has no key.
2. The dialog shows, top to bottom: Faces, Neutral plane with the origin
   planes as XY, XZ and YZ buttons and Flip beside them, and Angle (deg).
3. Faces takes one or more faces, flat, cylindrical or conical, of one or
   several bodies. A click on a picked face removes it.
4. The faces that run smoothly on from a picked face tilt with it, like
   the edges of a Fillet's chain: one side of a wall with rounded corners
   tilts the wall all the way round.
5. Neutral plane takes an origin plane, a datum plane or a flat face, by a
   click in the view, a datum's Design tree row or the buttons. One pick
   fills it. Once faces are picked it also ends picking into Faces, so the
   preview shows.
6. The pull direction is the way the neutral plane faces: an origin
   plane's or datum's normal, and out of the body for a flat face. The view
   draws it as a dashed line with an arrow head, like a Revolve's axis.
   Flip turns it around, and another plane starts with Flip off.
7. Angle is the slope of the faces away from the pull direction, whatever
   slope they had before. A positive angle narrows the body the way the
   arrow points and widens a hole that way, a negative angle does the
   reverse. It takes -89 to 89 deg other than 0 and starts at 3 deg.
8. Angle takes typing when the dialog opens, and has a drag handle: a knob
   at the far end of the first face, on the arc it turns along. The knob
   snaps to whole degrees.
9. The selection seeds the fields: selected faces fill Faces, and a
   selected origin plane or datum fills Neutral plane. The dialog then
   picks into the first empty one.
10. The preview draws what the tilt removes red and what it adds green,
    and while the knob drags the tilted body alone. While Faces or
    Neutral plane picks, the preview is off and the body shows as before
    the step, like Shell's faces.
11. Errors show in the status block and offer Pick again on the field they
    name. Esc, Accept, Cancel, undo inside the dialog and the recovery
    file work as for every step dialog (`steps.md`).

## What the user sees when it fails

- "Pick the faces to tilt." and "Pick the neutral plane." while a field is
  empty. A Draft missing either builds nothing.
- "A picked face is no longer in the model. Pick the faces again." The
  other faces still tilt.
- A neutral plane that is gone, in the words every Plane field uses.
- "Face 2 lies parallel to the neutral plane, so there is no line to tilt
  it about. Pick faces that cross the plane, or another neutral plane."
  Faces count in the order of the field.
- "Face 2 is round about an axis that is not square to the neutral plane,
  so it can't tilt. Pick a neutral plane square to its axis, or other
  faces."
- "Face 2 is not flat, cylindrical or conical, so it can't tilt. Pick
  other faces."
- "Face 2 runs smoothly into a face that can't tilt, like a fillet's. Move
  the Draft before the step that rounds it, or pick other faces."
- "The faces can't tilt this far. Try an angle between 0 and 12 deg." when
  a smaller angle of the same sign builds, tried for as long as a failing
  Fillet tries smaller radii. The angle it names builds for every picked
  face, on all bodies.
- "The faces could not be tilted. Try another angle, or fewer faces at
  once." otherwise.
- A failed Draft leaves the bodies as they were.

## What is stored

A new step kind, so nothing saved before changes (`saved-format.md`):

```rust
ModelingOperation::Draft(DraftFaces)        // appended after Coil
ModelingChange::Draft(DraftFacesChange)     // appended after Coil

#[serde(default)]
pub struct DraftFaces {
    pub faces: Vec<TopoRef>,
    pub neutral: Option<SketchPlane>,   // None until picked
    pub flipped: bool,
    pub angle: f64,                     // radians
}

pub enum DraftFacesChange {
    SetFaces(Vec<TopoRef>),
    SetNeutral(Option<SketchPlane>),
    SetFlipped(bool),
    SetAngle(f64),
}
```

Angle takes an expression like every number (`Number::DraftAngle`,
appended).

## How it builds

- Each body holding picked faces is tilted by OCCT's
  `BRepOffsetAPI_DraftAngle`, through occara's `FaceDraft`. The kernel
  follows a chain over the edges marked as smooth. Booleans leave that mark
  off, so occara marks a copy of the body first when it is missing.
- The kernel turns every face, edge and corner of the body into one of the
  result, so all of them keep their names, the tilted faces too. A Fillet,
  a Sketch or a Hole after the Draft keeps its picks when the angle
  changes, and the body keeps its id, name and color. A body extruded from
  a face of another shares that face with it. When only one of the two
  tilts, the shared face and its edges stay named on the other as well.
- The kernel also builds a tilt that runs past the point where the faces
  meet, as a body turned inside out, or through a wall behind them, as one
  that crosses itself. The step refuses a result that is not a sound solid,
  that crosses itself or in which a cone passed its tip. A body that crossed
  itself before the tilt may still do so after it. A drag of the knob skips
  the slow part of that check until its release.
- Whether a body crosses itself takes the kernel longer than the tilt on a
  body with hundreds of faces. It is asked only when a face that changed
  comes near one it shares no edge with, judged by the boxes around the
  faces and the planes of the flat ones (`walk/crossing.rs`).

## Decisions

- The angle is measured from the pull direction and not added to the slope
  a face has, as in Fusion and SolidWorks.
- The neutral plane also gives the pull direction, as in Onshape and
  Fusion's fixed plane, rather than a second field for it.
- Faces come first in the dialog, before the plane, since they are what a
  user has selected when reaching for the tool.

## Left out

- Two angles about a parting line, and a parting line that is not flat.
- Faces of a free form surface, which the kernel doesn't tilt.
- A round wall with a round hole or boss through the side opposite the
  wall's seam, the negative x side of the sketch it was extruded from. The
  kernel mixes up the rims there and can crash, so occara stops it and the
  step says the faces could not be tilted. Through the other sides both work.
