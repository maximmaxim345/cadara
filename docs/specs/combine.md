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
2. The dialog shows, top to bottom: the mode as segment buttons Join, Cut
   and Intersect, a Target field, a Tools field and a Keep tools checkbox.
   A new Combine starts as Join with Keep tools off.
3. Target takes one body, picked by any of its faces or its row in the
   Parts panel, and ends picking once it holds one, moving picking on to
   Tools when Tools is empty. A pick on another body replaces it.
4. Tools takes one or more bodies the same way. A pick on a tool removes
   it again. A pick on the Target while Tools picks does nothing, and a
   body picked as the Target while it is a tool leaves Tools. Picked
   bodies highlight whole, like Pattern's Bodies, those of both fields
   while either one picks.
5. The selection seeds the fields like every tool: with bodies selected
   (Parts rows, or faces of different bodies) the first becomes the
   Target and the rest the Tools. One selected body fills the Target and
   the dialog picks Tools.
6. Keep tools leaves the tool bodies in the model as they were. Off, the
   tools disappear into the result.
7. The preview draws what the step adds green and what it removes red,
   like other steps: for Join the part of each tool outside the Target,
   for Cut what the tools take out of the Target, for Intersect what of
   the Target some tool doesn't cover. While Target or Tools picks, the
   preview is off and the bodies show as before the step, like Move's
   Body.
8. The rows keep their place: the mode buttons, fields and checkbox are the
   same for every mode.
9. Errors and warnings show in the status block. A body that is gone
   offers Pick again on its field, and an error that asks for other tools
   offers it on Tools. Esc, Accept, Cancel, undo inside the
   dialog and the recovery file work as for every step dialog
   (`steps.md`): Accept makes the whole draft one undo step.

## What the modes make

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

- "Pick the target body." and "Pick the tool bodies." while a field is
  empty. A Combine missing either builds nothing.
- "The target body is no longer in the model. Pick it again." (Pick
  again on Target) and "A tool body is no longer in the model. Pick the
  tools again." (Pick again on Tools).
- Join: "A tool doesn't touch the target, so it stays a separate part."
  as a warning, since a Join is picked to join, where an Extrude that
  touches no body only says so in an info line (`sketch.md`), and "This
  adds nothing." when every tool lies inside the Target.
- Join of bodies that touch only along a line, as the flat end of a handle
  lies against a round neck: when the kernel's own result is wrong, as it is
  for most handles that reach past the rim of the neck, the tool is moved
  about 0.000001 mm off the line and joined where else it reaches the
  Target. The Combine warns "The bodies touch only along a line, so they
  aren't joined there. Move one into the other." What reaches the Target
  nowhere else stays a separate part. When that gives no right result, or
  the move would open a flat contact, the same is tried with the Target and
  the Tool the other way round. When that doesn't help either, the Combine
  fails with "The bodies can't be joined where they touch only along a line.
  Move one into the other or away from it." What counts as wrong is the same
  as for an Add
  (`steps.md`, Adds that touch the body only along a line). A Join that was
  right builds as before.
- Cut: "This cut removes nothing." as a warning, like Extrude's, when no
  tool overlaps the Target, and "This cut would remove the whole target.
  Pick other tools, or delete the target instead." as an error when
  nothing of the Target is left, like Extrude's "This cut would remove
  the whole body".
- Intersect: "The tools don't overlap the target, so nothing would be
  left. Pick tools that overlap it." as an error when a Tool shares
  nothing with the Target, and "Each tool overlaps the target, but no part
  of it lies in all of them, so nothing would be left. Pick tools that
  overlap each other inside the target." when each Tool overlaps the
  Target but no part of it lies in every Tool. An Intersect never deletes
  the Target.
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
  group, so the picking order doesn't matter. Only when bodies touch along
  a line and that boolean is wrong does a Join fuse the Tools one after
  another, the oldest first (`walk/join.rs`). Intersect intersects the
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
