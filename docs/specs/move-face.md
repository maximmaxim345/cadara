# Move face

Scope: the Move face step of a Part, Onshape's Move face with Translate and
Rotate. It moves picked faces along an axis or turns them around an edge or
an axis, and the faces around them grow or shrink to meet them. It shifts a
hole, a pocket or a boss and leans a side, on a body the part's own steps
made and on an imported one, which has no steps to edit.

Builds on: Offset face (`offset-face.md`), the connected faces of Delete face
(`delete-face.md`), pick fields and Axis fields (`picking.md`), face names
(`naming.md`), the step dialogs (`steps.md`), handles (`ux-core.md`).

## What the user does

1. Move face sits in the Create group after Offset face, in the toolbar and
   the tool gallery. The tool search also finds it by move hole, rotate face, tilt
   face and draft angle. It is greyed with "Make a body first" while the
   part has no body. It has no key.
2. The dialog shows a Faces field, a `Connected faces` checkbox under it,
   the Type (Move or Turn), and
   - with Move the Direction and the Distance in mm,
   - with Turn the Axis and the Angle in degrees.
3. A click on a face picks or drops that face alone. Only a cylinder, cone
   or ball that comes in several pieces, like a hole whose wall another CAD
   program wrote as two halves, is picked and dropped whole, since its
   pieces can't move apart. The round end of a slot still comes without the
   rest of the slot. With Connected faces on, a click picks or drops the
   whole hole, pocket, boss or run of fillets the face belongs to, as in
   Delete face. It is off whenever the dialog opens. The selection seeds the
   field the same way as single clicks.
4. The Direction fills in with the first face: a flat face moves straight
   out of the body, a round one along the one of X, Y and Z that lies most
   across its own axis, X first. When the first face is dropped, it changes
   to that of the next one still picked, or empties with the Faces. The user
   picks another edge, face or origin axis, or presses X, Y, Z or Flip, as in
   every Axis field, and that one stays when the faces change. A new step
   starts with about a tenth of the body's smallest side.
5. Turn starts with no axis, since the direction a face moves along is
   seldom one to turn it around, and the field picks one: "Pick the edge or
   axis to turn the faces around." An axis the user chose themselves stays
   when the Type changes. A new step turns by 10 degrees, by the right hand
   rule around the axis.
6. Both numbers can be negative, which goes the other way, and take
   expressions. The number of the other Type is kept.
7. An arrow, or a knob on an arc for a turn, stands on the largest picked
   face, and dragging it sets the number. It stays in place when the faces
   can't move that far, so the user can drag back.
8. While a field picks, the body shows as before the step. Stopping to pick
   or typing a number shows the preview, what the step adds in green and
   what it takes in red.
9. Faces of several bodies can go in one step.

## What the step makes

- Every picked face moves as it is, by the same motion, and keeps its size
  and shape. The faces around it keep their surface and are cut or grown to
  where they meet it now. A hole turned out of the vertical stays a round
  hole and opens in ellipses. For another radius there is Offset face.
- A fillet between a picked face and one that stays comes along when the
  edge between the two can't stay where it is: a side takes the fillet along
  its top, a boss the one at its foot. The fillet keeps its radius.
- A picked face that only slides along itself, like a pocket's floor moved
  sideways, stays where it is and grows or shrinks like the ones around.
- Every face, edge and corner is the successor of one before, so all names
  stay and later steps, sketches and joints follow the moved faces.
- A distance or angle of 0 leaves the body as it is and says "With a
  distance of 0 mm this step changes nothing." When all picked faces only
  slide along themselves, like a hole along its axis, it says "The picked
  faces only slide along themselves this way, so this step changes nothing.
  Pick another axis."

## When faces can't move

The step fails and leaves the body as it was. It never moves only some of
the picked faces.

- "The faces can't move that far, since a flat face facing up would pass
  through a round face. Enter a smaller value.": two faces would cross,
  picked ones or not. The faces are named as in Offset face.
- "The faces can't move that far, since a face would vanish or the body
  would cross itself. Enter a smaller value.": a hundredth of the way works.
  A hole moved past the side of the plate, a side turned until it no longer
  reaches the top.
- "The faces around the picked ones can't follow them this way. Pick those
  faces too, like a chamfer beside them, or another axis.": not even a
  hundredth of the way works.
- "A picked face or its fillet runs smoothly into a face that can't follow
  it this way. Pick that face too, or delete the fillet first.": a side
  turned away from the fillet along it, or half of a slot's wall.
- "A picked face is no longer in the model. Pick the faces again."
- An axis that is gone or gives no direction fails like in Pattern.
- "Move face needs a body. Make a body first.", without Pick again.

## How the kernel side works

OpenCASCADE has no function for this. `BRepOffset_MakeOffset` moves a face
along its normals only, and cutting and joining swept faces leaves bodies
without the old names. So `cpp/move_faces.cpp` rebuilds the solid from the
one before with the same faces, edges and corners:

- A picked face takes its surface along. Every other face keeps its own.
- An edge between two faces that move alike, or slide along each other,
  keeps its curve. Every other edge gets the curve in which its two faces
  meet now.
- A corner is followed in 16 steps from where it was to where its faces
  meet, so it stays on the right side of a round face.
- A round face that stays turns its seam out of the way when a moved hole
  or boss would come to lie across it. Round faces whose seams run on from
  it on the same axis, like a chamfer or fillet at the end of a shaft, turn
  with it.
- A corner, edge or loop that finds no place makes the call an error.

The step then checks the result like Offset face does
(`walk/moved_faces.rs`): it is one valid solid with every face, and no face
that moved or changed with a moved one meets one it shares no corner with.
While the handle is dragged the last check waits for the release.

## What was measured

20 bodies, among them blocks with pockets, bosses, holes, fillets and
chamfers, shafts with chamfered ends and rods with a flat side, each written
to a STEP file and read back, the last two with the seam at three angles.
Their faces, holes, pockets and bosses moved along X, Y and Z and turned
around their edges, by small and large amounts, 11,798 builds in all:

- 4,980 made a body. Every one was one valid solid with as many faces as
  before that does not cross itself.
- 3,634 changed nothing, since the faces only slid along themselves.
- 3,184 were refused, most of them for a neighbor that runs smoothly into a
  picked face, a corner between chamfers or a move past the body's own end.
- In a run of the kernel function alone on 336 moves half took under 1.5 ms
  and the slowest took 71 ms.

20 public STEP files, written by SolidWorks, Creo, Inventor, FreeCAD and
others, with 23 to 7,564 faces, gave 148 holes and 223 flat sides to move by
1 mm:

- 110 holes moved, picked as one face, as their whole wall or with Connected
  faces. One face of the wall alone moved 33 holes and was refused for 73
  since it runs smoothly into another. Many of these walls come as two
  halves, so a click now takes both.
- 78 flat sides moved, and 145 were refused, nearly all of them where Offset
  face refuses too.
- No body came out wrong, going by its volume against what the moved faces
  sweep. Two files hold bodies that cross themselves already, so there a new
  crossing would not have shown.

## What is stored

A new step kind, so nothing saved before changes, and a higher version of the
modeling module (`saved-format.md` section 2):

```rust
ModelingOperation::MoveFace(MoveFace)      // appended after OffsetFace
ModelingChange::MoveFace(MoveFaceChange)   // appended after OffsetFace

#[serde(default)]
pub struct MoveFace {
    pub faces: Vec<TopoRef>,
    pub axis: Option<Axis>, // the direction, or the line to turn around
    pub kind: MoveFaceKind, // Along or Turn
    pub distance: f64,      // mm, 1 by default
    pub angle: f64,         // radians, 10 degrees by default
}
```

The step stores the faces the user picked. The fillets that come along are
found when it builds.

## Decisions

- One axis per step for both types, like Pattern, instead of Onshape's three
  distances or a free transform. Two steps make a move in two directions.
- Connected faces starts off, unlike in Delete face. A click on the top of a
  boss or one wall of a pocket should move just that, and a whole pocket is
  one tick away.
- A click takes the pieces of one round surface together, but not all faces
  it runs smoothly into as in Offset face. That would pick every side of a
  plate with rounded corners, and one side or one end of a slot could no
  longer move by itself.
- A fillet comes along without a click, since the face can't move without
  it, as in Offset face.

## Left out

- Rolling a fillet anew beside a turned face. Delete the fillet, turn the
  face and add the fillet again.
- Growing past the end of a neighbor or over another hole, pocket or boss.
- A side between chamfers moved without them, which would split a corner.
  Pick the chamfer beside it too.
- Moves along two axes at once and a drag in a plane.
- Two faces that share a corner and cross away from it are not found.

## Debug driver

`msg add:moveface` opens the dialog, `msg field:faces` picks into its Faces,
`msg connected` presses Connected faces, `msg mtype:<along|turn>` sets the
Type, `msg axis:<x|y|z>`, `msg flip` and `msg field:axis` set the Direction
or Axis, and `msg value:<n>` sets the Distance or the Angle.
