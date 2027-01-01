# Offset face

Scope: the Offset face step of a Part, Fusion's Press Pull and Onshape's
Move face with Offset. It moves picked faces along their normals by a
distance, and the faces around them grow or shrink to follow. It works the
same on a body the part's own steps made and on an imported one, which has
no steps to edit.

Builds on: STEP import (`attachments-and-step-import.md`), pick fields
(`picking.md`), face names (`naming.md`), the step dialogs (`steps.md`),
handles (`ux-core.md`).

## What the user does

1. Offset face sits in the Create group after Delete face, in the toolbar
   and the tool gallery. The tool search also finds it by press pull, push
   pull and resize hole. It is greyed with "Make a body first" while the
   part has no body. It has no key.
2. The dialog shows a Faces field and the Offset in mm. A positive offset
   moves the faces out of the body, a negative one into it. So a positive
   offset makes a block larger and a hole smaller. A new step starts with
   about a twentieth of the body's smallest side, and with at most half the
   radius of the tightest bend when the first picked faces curve around a
   center outside the body, like the wall of a hole.
3. A click on a face picks it with every face it runs smoothly into, like
   the fillets along its edges, since it can't move without them. A click
   on a picked face drops the same faces. The selection seeds the field the
   same way, each selected face with those it runs into. The suggestion bar
   offers `Offset face` for a flat face behind `More` and for a round one in
   sight.
4. An arrow stands on the largest picked face and points out of the body.
   Dragging it sets the offset, on either side of the face. It stays in
   place when the faces can't move that far, so the user can drag back.
5. While the field picks, the body shows as before the step, like Shell's.
   Stopping to pick shows the preview, what the step adds in green and what
   it takes in red.
6. Faces of several bodies can go in one step.
7. If an earlier cut divides a picked face and the offset moves only part
   of it, the step warns about the piece left in place. Pick again lets
   the user add it. Looks right keeps just what moved. A pick made after
   the cut stays on its piece without warning. If the pick fits no piece,
   the step still fails and asks for the faces again.

## What the step makes

- The kernel's `BRepOffset_MakeOffset` moves the faces and meets them again
  with the ones around, which keep their surface: a slanted neighbor stays
  slanted, a chamfer beside a moved side gets wider or narrower.
- The kernel moves every face of the body, the ones nobody picked by 0, and
  fails when one of those does not come back, like a rounded edge far from
  the picked hole. Then the step shows it only the picked faces and the ones
  that touch them (`occara/cpp/offset_patch.cpp`) and leaves the rest of the
  body as it was. So a face whose neighbors can follow moves whatever the
  rest of the body looks like. A body the kernel moves as a whole still goes
  that way and keeps the shape and names it had.
- Both ways fail when a face meets a round one twice, like the two sides of a
  rib that stands against a boss. Then the kernel gets every face that spans
  more than half a turn in two pieces, which are joined again after the move
  (`occara/cpp/growth.cpp`).
- A fillet that moves along keeps its middle line, so its radius grows by
  the offset on an outer edge and shrinks by it on an inner one. A hole
  changes its radius by the offset.
- Every face, edge and corner is the successor of one before, so all names
  stay and later steps keep their picks.
- An offset of 0 leaves the body as it is and says "With an offset of 0 mm
  this step changes nothing."

## When faces can't move

The step fails and leaves the body as it was. It never moves only some of
the picked faces.

- "The faces can't move that far, since a flat face facing up would pass
  through a flat face facing down. Enter a smaller offset.": two faces
  would cross, picked ones or not. A pocket's floor pushed through the
  bottom or through the floor of a pocket from the other side, a hole grown
  into the next hole, a top lowered onto a hole under it. The message names
  a flat face by where it faces (up, down, left, right, front, back, or a
  slanted flat face), a cylinder as a round face and any other as a curved
  face.
- "The faces can't move that far, since a face would vanish or the body
  would cross itself. Enter a smaller offset.": a hundredth of the offset
  works. A wall past the opposite one, a side moved in past the end of a
  hole in it.
- "The offset is larger than the radius of a picked face. Enter a smaller
  offset.": a hole closed beyond its axis or a fillet smaller than the
  offset. Delete face removes a hole (`delete-face.md`).
- "The faces around the picked ones can't follow them. Pick other faces, or
  fewer.": not even a small part of the offset works. Known cases are the
  wall of a rod with a hole across it, a hole across a rod, a cone or
  another bent wall, the round wall of a revolved pocket that ends in a
  point, a rounded rim over sharp corners and a rounded pocket floor under
  sharp corners. The wall of a hole with a pointed tip moves when a Hole step
  made it and not when it came from a STEP file.
- "A picked face runs smoothly into one that is not picked, like a fillet,
  and can't move without it. Pick that face too.": only after an earlier
  step changed, since a click brings such faces.
- "A picked face is no longer in the model. Pick the faces again."
- "Offset face needs a body. Make a body first.", without Pick again.

The kernel hands out a body that crosses itself or lost a face as a sound
one, so the step checks on its own that every face is still there and looks
the same way, and that no face that moved or changed with a moved one meets
a face it shares no corner with (`walk/moved_faces.rs`). While the arrow is
dragged the last check waits for the release. The volume can't tell: a body
that crosses itself has the volume the move should give, since the part that
overlaps counts twice.

## What was measured

The kernel's offset on 29 cases with plates, pockets, holes, bosses and
rods, each also written to a STEP file and read back, moved out and in.
92 of the 116 runs gave the right volume, and all 24 others moved a face
away from a fillet it runs smoothly into. More cases then added cones,
balls, several faces at once and faces moved with their smooth neighbors:

- Right to the volume: sides, tops, pocket floors and walls, through and
  blind holes, counterbores, bosses, rods, cones and balls, slanted
  neighbors, several faces at once, and faces picked with everything they
  run smoothly into. 3 to 47 ms each.
- Wrong or no result: every face that runs smoothly into one that stays
  behind, and the cases listed under "can't follow them". So the step
  brings the smooth neighbors along and refuses the rest.
- An imported body gives the same results as one built here.

The faces around the moved ones against the rest of the body: a hole, a
blind hole, a boss, a pad and a pocket on the top and a hole across, in
five bodies (a block, a cone and three lofts, two of them with bent sides),
each plain, with one or all side edges rounded, with its top or bottom
edges rounded, hollow, and hollow with rounded side or top edges, where the
kernel builds that body whole. Each moved out and in, 700 moves, every face
compared by its area with the body built at that size:

| | Moved as one body | With the faces around as well |
| --- | --- | --- |
| Holes, bosses, pads and pockets on the flat top | 300 of 630 | 630 of 630 |
| Holes across the sides | 20 of 70 | 34 of 70 |

The other 36 are holes across a bent side, which fail in the plain body
too. Nothing that moved before failed or changed.

## What is stored

A new step kind, so nothing saved before changes, and a higher version of the
modeling module (`saved-format.md` section 2):

```rust
ModelingOperation::OffsetFace(OffsetFace)      // appended after DeleteFace
ModelingChange::OffsetFace(OffsetFaceChange)   // appended after DeleteFace

#[serde(default)]
pub struct OffsetFace {
    pub faces: Vec<TopoRef>,
    pub offset: f64, // mm, out of the body when positive, 1 by default
}

pub enum OffsetFaceChange {
    SetFaces(Vec<TopoRef>),
    SetOffset(f64),
}
```

The step stores every face it moves, the ones a click brought too.

## Decisions

- One signed Offset instead of a direction button, like the Offset of a
  datum plane.
- Smooth neighbors always come along, without a checkbox like Delete face's:
  the kernel can't move a face without them.
- The arrow on a selected flat face stays Extrude's. Between straight walls
  Offset face makes the same body. Beside a chamfer or a slanted face it
  doesn't: Extrude goes straight out from the face's outline, Offset face
  lets the slanted face run on.

## Left out

- Moving or turning faces in any direction, which Move face does
  (`move-face.md`).
- Growing past a neighbor, as a wall pushed beyond the end of the face it
  stands on.
- A new diameter typed for a hole instead of an offset.

## Debug driver

`msg add:offsetface` opens the dialog, `msg field:faces` picks into its
Faces and `msg value:MM` sets the Offset.
