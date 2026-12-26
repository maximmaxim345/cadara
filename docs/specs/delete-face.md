# Delete face

Scope: the Delete face step of a Part. It removes picked faces of a body, a
hole, a pocket, a boss, a fillet or a chamfer, and the faces around them
grow back together. It works the same on a body the part's own steps made
and on an imported one, which has no steps to edit.

Builds on: STEP import (`attachments-and-step-import.md`), pick fields
(`picking.md`), face names (`naming.md`), the step dialogs (`steps.md`).

## What the user does

1. Delete face sits in the Create group after Import, in the toolbar and the
   tool gallery. The tool search also finds it by remove face, heal, defeature
   and fill hole. It is greyed with "Make a body first" while the part has
   no body. It has no key.
2. The dialog shows a Faces field and under it a `Connected faces`
   checkbox, on whenever the dialog opens.
3. With Connected faces on, a click on a face picks the whole feature the
   face belongs to (below), and a click on a picked face drops its feature.
   With it off a click picks or drops the one face. Turning it on or off
   keeps what is picked. Every click is one undo step of the dialog.
4. The selection seeds the field: one selected face brings its feature, as
   a click would, and several selected faces are taken as they are. The
   suggestion bar offers Delete face for one face and Delete faces for
   several.
5. While the field picks, the body shows as before the step, so the picked
   faces stay in view, like Shell's. A pick that can't be deleted says so
   right away. Stopping to pick (a click on the field, Esc) shows the
   preview: what fills up in green inside the open hole or pocket, what goes
   in red.
6. Faces of several bodies can go in one step, and each body closes on its
   own.

## Which faces are connected

Read from the shape alone (`connected_faces.rs`), so an imported body gives
the same picks as one built here:

- A fillet, a round face running smoothly into at least two others, brings
  the fillets of the same radius it runs smoothly into, around corners and
  along bends. So a rounded rim is one click.
- A round face that turns by half a turn or more, like the round end of a
  slot or the wall of a hole or boss with rounded rims, is no fillet. Files
  often split such a face in two along its axis, and the pieces count as one.
- Any other face brings the faces around it, up to where they come out of a
  hole in another face: the walls and the floor of a pocket with its rounded
  corners, the wall and floor of a blind hole, a boss with its top. What
  sits inside comes along, like a hole in the floor of a pocket.
- The lower bore of a counterbore is a hole in the ledge, so it comes alone.
  A click on the upper wall or the ledge brings all of it.
- A face no such border closes in, like a side of a block, a chamfer or a
  slot open at an end, comes alone. Their other faces are picked one by one.
- A face of a closed void inside a body brings the whole void.
- Pieces of one face that a later step cut apart, like the top of a boss with
  a slot across it, are faces of their own, and each of them comes along.

## What the step makes

- The kernel's `BRepAlgoAPI_Defeaturing` removes the faces and extends the
  ones around them until they meet. Flat faces split by an open slot become
  one again.
- The faces and edges that stay keep their names, so later steps keep their
  picks. A later step that used a deleted face or its edges fails with its
  usual message and Pick again.
- A deleted floor of a blind hole or pocket leaves it going through the
  body, since its walls meet the far side.

## When faces can't go

The step fails, leaves the body as it was and offers Pick again on Faces. It
never deletes only some of the picked faces and never does nothing without
saying so.

- "The faces around this face don't meet without it, so the body would stay
  open. Pick all faces of a hole, pocket, boss, fillet or chamfer.": a side
  of a block. With several picks it reads "The faces around the picked ones
  don't meet without them", or for a hole picked together with a side "1 of
  the 2 picked faces can't go, since the faces around them don't meet without
  them". The kernel leaves such faces in place and only notes it.
- "Only part of a hole, pocket, boss or fillet is picked. Turn on Connected
  faces and pick it again, or pick its other faces too.": the picks fail, and
  with their connected faces they would go. One wall of a pocket counts too,
  where the kernel would fill the whole pocket.
- "Without the picked faces, faces next to them would vanish too. Pick those
  faces as well, or pick other faces.": the same without a feature to name.
- "These are all the faces of the body, so nothing would be left. Pick fewer
  faces."
- "The body could not be closed without these faces. Pick fewer faces, or
  remove them in several steps.": the kernel fails or its result is not one
  sound solid.
- "A picked face is no longer in the model. Pick the faces again."
- "Delete face needs a body. Make a body first.", without Pick again.

## What is stored

A new step kind, so nothing saved before changes, and a higher version of the
modeling module (`saved-format.md` section 2):

```rust
ModelingOperation::DeleteFace(DeleteFace)      // appended after Draft
ModelingChange::DeleteFace(DeleteFaceChange)   // appended after Draft

#[serde(default)]
pub struct DeleteFace {
    pub faces: Vec<TopoRef>,
}

pub enum DeleteFaceChange {
    SetFaces(Vec<TopoRef>),
}
```

The step stores every face it deletes, not the rule that picked them, so a
change to the rule never changes a saved project. Connected faces is not
stored.

## Decisions

- One checkbox instead of a list of features to choose from: it follows
  Sweep's Chain selection, and what it picked shows before Accept.
- A step with one face that can't go deletes nothing, as Fusion's Delete
  does, rather than the faces that can.

## Left out

- The Delete key on a selected face.
- Recognizing a slot open at an end, a run of chamfers and fillets the file
  stores as free surfaces.
- Leaving the body open or closing the gap with a new face.

## Debug driver

`msg add:deleteface` opens the dialog, `msg field:faces` picks into its
Faces and `msg connected` presses Connected faces.
