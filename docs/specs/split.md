# Split

Scope: the Split step of a Part, Fusion's Split Body and Onshape's Split
for a first release. Split cuts one or more bodies with a plane or a face
and keeps every piece as its own part, for example to print a tall part in
two halves.

Builds on: plane fields and the selection (`picking.md`), body identity and
the Parts panel (`design-panel.md`), face and edge names (`naming.md`), the
step dialogs (`steps.md`).

## What the user does

1. Split sits in the Create group after Combine, in the toolbar and the
   tool gallery. The tool search finds it by its name and by "split body",
   "divide", "slice" and "cut in two". It is greyed with "Make a body
   first" while the part has no body. It has no key.
2. The dialog shows a Bodies field and a "Split with" field, the origin
   planes as XY, XZ and YZ buttons under the second.
3. Bodies takes one or more bodies, picked by any of their faces or their
   row in the Parts panel, and lights them whole. A second pick on a
   body removes it. A new Split starts with the only body of the part, so
   it opens picking what to split with.
4. "Split with" takes one origin plane, datum plane (in the view or by its
   Design row), flat face or curved face, of another body or of the body
   itself. One pick fills it and ends picking. While either field picks, the
   bodies to split are light orange and what cuts them is blue
   (`picking.md`, "How picks look").
5. The selection seeds the fields. Selected faces choose the bodies they
   belong to while the part has several bodies. A selected Parts row
   chooses its body, and a face selected beside it, or any face while the
   part has one body, becomes what the Split cuts with. A selected datum
   plane fills "Split with" too.
6. The preview tints the new parts and the cut faces, since a Split changes
   no volume. It hides while a field picks, as the pieces it shows can't be
   picked as the bodies to split.
7. Accept makes the whole draft one undo step. The dialog, its drafts,
   undo inside it and the recovery file work as for every step
   (`steps.md`).

## What it cuts with

- A plane cuts without end. Where the kernel can't cut exactly along it, the
  cut lies 0.00000001 mm beside it.
- A flat face cuts along its whole plane, and a cylinder's, cone's,
  sphere's or torus' face along its whole surface, past the edges of the
  picked face. A cone's surface ends at its tip. So the top of a small
  block splits a wide one beside it, and the wall of a rod splits the
  plate it stands on into a disc and a ring.
- Any other curved face (a loft, a sweep, a spline side) cuts as it is and
  has to reach through the body, as its surface has no natural end.
- The body a face belongs to stays as it is, unless Bodies holds it.
- A piece an earlier cut left is found again after an edit above like in a
  Move, with a warning when it may be another one (`naming.md` section 16).

## Which piece stays the part

- The piece in front stays the part it was: it keeps the body id and with
  it the name, the number, the eye and every later step that picked the
  body. Front is the side the plane's normal points to, or the side the
  picked face looks to. The other pieces become new parts named `Part N`.
- A face of the body itself is the exception. The piece behind it stays
  the part, so splitting a boss off its plate with the top of the plate
  leaves the plate the part it was.
- The size of the pieces plays no role. The larger piece changes when a
  dimension or the plane moves, and then the name, the eye and the picks of
  later steps would jump to the other piece. The side of a plane stays.
- Several pieces on the front side: the one known by the oldest face stays
  the part (see below for what a piece is known by), as when an Extrude cuts
  a body apart (`combine.md`). So a cut that passes another face, or a step
  put in front of the Split, doesn't change which one it is.
- Three changes make another front piece the part. The later steps that
  picked the part then act on that piece, and those that picked it as a new
  part fail:
  - The cut moves past the part's piece. The next one stays the part, since
    the part has to go on.
  - The cut frees a new piece in front that is known by an older face.
  - A dimension puts another face of a front piece farther from the cut, so
    the piece is known by that one and comes earlier or later.
- A piece cut from the inside of a body has none of its faces, like the
  ball a round wall cuts from a block. In front it stays the part all the
  same.

## Names of faces and edges

- The piece that stays the part keeps all its face, edge and vertex names.
  Those of every other piece are named as split off
  (`NameTag::SplitOff`), the first parent the name in the whole body, so a
  face the cut runs through has one name on each piece and a pick never
  jumps from one piece to the other.
- A face the Split makes is named after the piece it is on
  (`NameTag::SplitCut`), with the body's own seed face as its parent. It is
  told apart from other cut faces of the piece by a face beside it that none
  of them touches, like the side of the tooth it cut. So a sketch, a joint
  or a tenon on it never moves to the next cut face when one goes. Cut faces
  without such a neighbor are numbered by the faces around them.
- A piece is known by something the body had before that no other piece has a
  part of: a face, else an edge, else a vertex. A tooth with a flat end is
  known by that end, a pointed one by the edge at its tip. Of several it is
  one of the earliest step, and of those the farthest from the cut. So a
  later step's picks on any piece hold while the plane moves past other
  faces, an earlier step changes a size, or a new step in front of the Split
  adds something to the piece. A piece the plane leaves out hands its names
  and its id to no other one: picks on it fail with their usual message, or
  are repaired with a warning.
- What a piece is known by can change, when a dimension puts another of its
  faces farther from the cut or the sketch gets a new line there. A stored
  pick or id still finds the piece as long as it has the face it was known by
  and no other piece on its side has a part of it. When that face goes (the
  plane passes it, or an earlier step removes it), the piece counts as a new
  part, and picks on it fail or warn the same way.
- A piece with none of these, like half a turned body, is known by a face no
  other piece on its side has. Another piece that has a part of that face can
  take over its id when the cut or an earlier step changes, without a
  warning. One without such a face either is numbered by its place among
  those on its side, and that number moves to another piece when one
  disappears. A face, edge or vertex pick on a numbered piece follows the
  piece its fingerprint matches, and warns when it follows one or when
  nothing matches. A body pick can't tell.
- The piece that stays the part keeps the plain names. A pick on a face the
  cut runs through, like the top that all teeth of a comb share, belongs to
  the part, so it moves with it to the next piece when the part's piece
  disappears. A pick on a cut face stays with its tooth.
- A pick made on the whole body and now built after a Split put in front
  of it finds its face or edge on the piece that has it. Where the cut runs
  through it, it stays on the part that keeps the name.
- A new part is known by its cut face, so it keeps its name in the Parts
  panel while the cut moves, and also when another plane or face takes the
  place of the first and cuts off the same end. One that cuts off another
  end makes a new part.
- Suppressing or deleting the Split makes one body again. Picks later steps
  made on a new part then fail with their usual message and Pick again. A
  step that picked the piece that stayed the part takes the whole body then,
  with a warning (`naming.md` section 16), also when the Split fails.

## What the user sees, in errors and warnings

- "Pick the bodies to split." and "Pick the plane or face to split with."
  while a field is empty. A Split missing either builds nothing.
- "A body to split is no longer in the model. Pick the bodies again." (Pick
  again on Bodies).
- A plane or face that is gone says so as in a Datum, with Pick again on
  "Split with".
- "The plane or face doesn't pass all the way through the bodies. Pick
  another one, or move it." as an error when no body reaches both sides of
  the plane, or no body splits along the curved face.
- "The cut doesn't pass all the way through a body, so it stays whole." as
  a warning when some split and others don't.
- "The bodies could not be split here. Try a slightly different position."
  when the kernel fails, its pieces don't add up to the body or one of them
  is unsound. An imported body that is unsound already splits all the same.
- "A body to split crosses itself, so it can't be split here. Change the step
  where it crosses itself." when that is why the kernel fails.
- A failed Split leaves the bodies as they were.

## What is stored

A new step kind, so nothing saved before changes (`saved-format.md`):

```rust
ModelingOperation::Split(Split)        // appended after Coil
ModelingChange::Split(SplitChange)     // appended after Coil

#[serde(default)]
pub struct Split {
    pub bodies: Vec<BodyId>,
    pub tool: Option<SplitTool>,       // None until picked
}

pub enum SplitTool { World(Plane), Datum(Uuid), Face(Box<TopoRef>) }

pub enum SplitChange {
    SetBodies(Vec<BodyId>),
    SetTool(Option<SplitTool>),
}
```

The Split references the steps that made its bodies and its plane or face,
so the Design tree refuses to move it above them.

## Left out

- Splitting faces without cutting the body. `Split` has room for it as a
  field with a default.
- Choosing which piece stays the part. Renaming the parts gives the same
  names.
- Splitting with a sketch curve or a whole body. A Combine cut with Keep
  tools does the latter.
- Splitting along several planes at once: one Split per plane, each
  splitting the pieces of the one before.
