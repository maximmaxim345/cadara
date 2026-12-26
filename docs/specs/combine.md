# Combine

Scope: the Combine step of a Part, Fusion's Combine and Onshape's Boolean
for a first release. Combine joins, cuts or intersects bodies that already
exist, like two bodies made with New body, or an imported body and a native
one.

Builds on: pick fields and the Parts panel (`picking.md`,
`design-panel.md`), body identity (`design-panel.md`, Parts panel), face
and edge names (`naming.md`), the step dialogs (`steps.md`).

## What the user does

1. Combine sits in the Create group after Shell, in the toolbar and the
   tool gallery, and the tool search finds it by its name. It is greyed
   with "Make two bodies first" while the part has fewer than two bodies.
   It has no key.
2. The dialog shows, top to bottom: Operation as segment buttons Add,
   Subtract and Intersect, a Body to keep field, an Other bodies field and
   a Keep the other bodies too checkbox. A new Combine starts as Add with
   the checkbox off. The words are those of Extrude and the other steps.
   Fusion calls them Join, Cut, Target, Tools and Keep tools, and the tool
   search finds Combine by those.
3. Body to keep takes one body, picked by any of its faces or its row in
   the Parts panel, and ends picking once it holds one, moving picking on
   to Other bodies when that is empty. A pick on another body replaces it.
4. Other bodies takes one or more bodies the same way. A pick on one of
   them removes it again. A pick on the body to keep does nothing there,
   and a body picked as the one to keep leaves Other bodies. Picked bodies
   highlight whole, like Pattern's Bodies, those of both fields while
   either one picks.
5. The selection seeds the fields like every tool: with bodies selected
   (Parts rows, or faces of different bodies) the first becomes the body
   to keep and the rest the other bodies. One selected body fills Body to
   keep and the dialog picks Other bodies.
6. Keep the other bodies too leaves them in the model as they were. Off,
   they disappear into the result.
7. The preview draws what the step adds green and what it removes red,
   like other steps: for Add the part of each other body outside the body
   to keep, for Subtract what the other bodies take out of it, for
   Intersect what of it some other body doesn't cover. While either field
   picks, the preview is off and the bodies show as before the step, like
   Move's Body.
8. The rows keep their place: the Operation buttons, fields and checkbox
   are the same for every operation.
9. Errors and warnings show in the status block. A body that is gone
   offers Pick again on its field, and an error that asks for other bodies
   offers it on Other bodies. Esc, Accept, Cancel, undo inside the
   dialog and the recovery file work as for every step dialog
   (`steps.md`): Accept makes the whole draft one undo step.

From here on the Target is the body to keep, the Tools are the other
bodies, and Join, Cut and Keep tools are Add, Subtract and Keep the other
bodies too, as the code names them.

## What the operations make

- Join fuses the Tools into the Target.
- Cut removes from the Target what any Tool covers.
- Intersect keeps only what the Target and every Tool share.
- The result is the Target body: it keeps the Target's body id, its part
  name and number, its hidden state and its material, as a body keeps them
  when an Extrude joins onto it. A Cut that splits the Target leaves its
  piece with the oldest faces as the Target and the others as new parts,
  as a cut Extrude does.
- The Tools disappear unless Keep tools is on. Tool bodies picked by later
  steps (a Move, a Pattern of bodies) are then lost, and those steps fail
  with their usual "no longer in the model" error and Pick again.
- The order the Tools were picked in never changes the result or its
  names.

## What the user sees, in errors and warnings

- "Pick the body to keep." and "Pick the other bodies." while a field is
  empty. A Combine missing either builds nothing.
- "The body to keep is no longer in the model. Pick it again." (Pick
  again on Body to keep) and "One of the other bodies is no longer in the
  model. Pick them again." (Pick again on Other bodies).
- Join: "One of the other bodies doesn't touch the body to keep, so it
  stays a separate part." as a warning, since a Join is picked to join,
  where an Extrude that touches no body only says so in an info line
  (`sketch.md`), and "This adds nothing." when every tool lies inside the
  Target.
- Cut: "This cut removes nothing." as a warning, like Extrude's, when no
  tool overlaps the Target, and "This would remove the whole body to keep.
  Pick other bodies, or delete it instead." as an error when nothing of
  the Target is left, like Extrude's "This cut would remove the whole
  body".
- Intersect: "The other bodies don't overlap the body to keep, so nothing
  would be left. Pick bodies that overlap it." as an error when a Tool
  shares nothing with the Target, and "Each other body overlaps the body
  to keep, but no part of it lies in all of them, so nothing would be
  left. Pick bodies that overlap each other inside it." when each Tool
  overlaps the Target but no part of it lies in every Tool. An Intersect
  never deletes the Target.
- "The bodies could not be combined. Try a slightly different size or
  position." when the kernel fails, like Extrude's.
- A failed Combine leaves the bodies as they were.

## What is stored

A new step kind, so nothing saved before changes (`saved-format.md`):

```rust
ModelingOperation::Combine(Combine)        // appended after Import
ModelingChange::Combine(CombineChange)     // appended after ToFillet

#[serde(default)]
pub struct Combine {
    pub target: Option<BodyId>,   // None until picked
    pub tools: Vec<BodyId>,
    pub mode: CombineMode,        // Join by default
    pub keep_tools: bool,         // false by default
}

pub enum CombineMode { Join, Cut, Intersect }

pub enum CombineChange {
    SetTarget(Option<BodyId>),
    SetTools(Vec<BodyId>),
    SetMode(CombineMode),
    SetKeepTools(bool),
}
```

Bodies are stored by `BodyId` and found like a Move finds its body
(`Origins::find`), also after a line of its profile was drawn again,
with a warning (`naming.md` section 16). A piece of a cut body is stored
with a mark that tells it from the other pieces (section 16 there).
The Combine references the steps that created its bodies, so the Design
tree refuses to move it above them, like a Move.

## How it builds

- Join and Cut make one boolean of the Target with every Tool
  (`Shape::fuse_all_op`, `subtract_all_op`), which takes the Tools as one
  group, so the picking order doesn't matter. Intersect intersects the
  Target with one Tool after another, each boolean keeping the names of
  the one before, and a test shows that the order of the Tools changes
  neither the result nor its names.
- Faces and edges of the Target and the Tools keep their names through the
  boolean's history, as the body and tool of an Extrude Join or Cut keep
  theirs. New edges where the Target and a Tool meet are named after the
  faces they lie between (`naming.md`), as an Extrude's are. Coplanar
  faces merge after the boolean like an Extrude's. So a Fillet on such an
  edge, a Sketch on a face of the result or a Hole keep their picks when
  an earlier step changes a size.
- With Keep tools on, the boolean takes copies of the Tools, whose faces,
  edges and vertices are named as copies of the tool's
  (`NameTag::CombineTool`, the first parent the tool subshape's name), so
  the kept tools keep their own names and body ids.
- The solid holding the Target's faces keeps the Target's body id, also
  when a Tool was made before the Target (`BodyTracker::update` with the
  Target as its heir). Every piece a Cut or an Intersect leaves lies
  inside the Target, so it claims the Target also when it holds none of
  its faces, like an Intersect with a Tool inside the Target.

## Decisions

- Intersect with several Tools keeps what the Target shares with every
  Tool, which users of other CAD programs expect, rather than what any
  Tool covers.
- Keep tools keeps the tools as they were (their ids and names) and gives
  the result's faces from the tools new names, rather than the reverse,
  so later steps on a kept tool keep working.

## Left out

- Combine across documents or with bodies of an Assembly.
- A New body output (Fusion's New Component option).
