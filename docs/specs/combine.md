# Combine

Scope: the Combine step of a Part, Fusion's Combine and Onshape's Boolean
for a first release. Combine joins, cuts or intersects bodies that already
exist, like two bodies made with New body, or an imported body and a native
one. A Cut can leave a gap around its tools, so two printed parts fit into
each other.

Builds on: pick fields and the Parts panel (`picking.md`,
`design-panel.md`), body identity (`design-panel.md`, Parts panel), face
and edge names (`naming.md`), the step dialogs (`steps.md`).

## What the user does

1. Combine sits in the Create group after Lid, in the toolbar and the
   tool gallery, and the tool search finds it by its name and by "boolean",
   "union", "subtract", "intersect", "join", "cut", "target body" and "tool
   body". It is greyed with "Make two bodies first" while the part has fewer
   than two bodies. It has no key.
2. The dialog shows, top to bottom: Operation as segment buttons Add,
   Subtract and Intersect, a Body to keep field, an Other bodies field,
   a Keep the other bodies too checkbox, and the Gap field with its three
   buttons. A new Combine starts as Add with the checkbox off and a Gap of 0.
   The words are those of Extrude and the other steps. Fusion calls them Join,
   Cut, Target, Tools and Keep tools.
3. Body to keep takes one body, picked by any of its faces or its row in
   the Parts panel, and ends picking once it holds one, moving picking on
   to Other bodies when that is empty. A pick on another body replaces it.
4. Other bodies takes one or more bodies the same way. A pick on one of
   them removes it again. A pick on the body to keep does nothing there,
   and a body picked as the one to keep leaves Other bodies. Picked bodies
   light whole, those of both fields while either one picks: the body to
   keep in light blue with a blue outline, the other bodies in light orange
   with an orange one (`picking.md`, "How picks look"). A dot in each field
   shows the same color, a ring for the body to keep and a filled one for
   the others, so the dialog says which body is which.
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
   Under Add and Intersect the Gap field is greyed and reads "No
   gap", and its buttons are greyed.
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

## Gap

1. Gap is how much room a Cut leaves around its tools, 0 mm in a new
   Combine. Every tool grows by it on every side before it cuts, so a 10 mm
   pin with a Gap of 0.2 mm leaves a 10.4 mm hole, also 0.2 mm deeper.
2. The buttons under the field set the usual gaps between printed parts:
   Tight 0.1, Sliding 0.2 and Loose 0.4 mm. The button of the gap the step
   has is lit. They show the values in the project's unit, and the field
   takes any other length and expressions like every number.
3. Only the cut grows. A tool left in the model by Keep the other bodies too stays exactly
   as it was, so the usual way to fit a part into another is Subtract with
   that checkbox on and a Gap.
4. Sharp outside edges and corners of a tool stay sharp: its faces move out
   and are extended until they meet, so a box leaves a box. The hole is
   therefore wider than the gap across a corner, 1.4 times the gap along the
   diagonal of a square edge and more at a sharper one. The tip of a 5 degree
   wedge moves out by 23 times the gap. Rounded edges stay rounded with a
   larger radius, inner rounded edges get a smaller one.
5. A slot in a tool gets narrower by twice the gap. One between flat faces
   that is narrower than that closes. At exactly that width the kernel can
   fail, and then the tool can't grow. A round hole closes when its radius is
   no larger than the gap, and an inner edge rounded by no more than the gap
   gets sharp.
6. A closed hollow inside a tool counts as full, so no loose piece of the
   Target stays inside it. Without a gap such a piece stays. A Target that
   lies whole in the hollow would be gone, so the step fails with "This would
   remove the whole body to keep", while a Gap of 0 leaves it alone.
7. The preview shows the cut with the gap, like the cut itself.
8. Join and Intersect have no gap. A step switched from Cut to one of them
   and back has the gap it had, but no longer an expression typed for it.
9. A Gap is 0 or at least 0.001 mm: "Enter 0 for no gap, or a length from
   0.001 mm up, like 0.2 mm."

### Tools that can't grow

A tool the app can't grow fails the step, which leaves the bodies as they
were. The line in the dialog and the tip in the Design tree start with the
name of the tool, so a Cut with several tools says which one it is. The
dialog offers Pick again on Other bodies.

- "This gap is too large for this body. A gap of 0.2 mm works." when a smaller
  gap works, for example when the mouth of an open ring would close and leave
  its inside behind. The app tries a half, a quarter and a tenth of the gap
  for about a second and names one only after the tool grew by it.
- "The app can't grow this body. Set Gap to 0, or cut with a simpler body."
  when none of the smaller gaps works either.
- "The app can't grow this body by this gap. Try a smaller gap, or cut with a
  simpler body." when the second was over before all of them were tried, or
  the kernel reached its limit of tries on one of them.
- "Growing this body took more than a minute on this device, so it was stopped.
  Change this step to try again, set Gap to 0, or cut with a simpler body."
  when the clock ended it, which takes a device about ten times slower than a
  laptop.

What grows was measured on 83 made bodies and 61 bodies of saved projects:

| Gap | made bodies | bodies of saved projects |
| --- | --- | --- |
| 0.1 mm | 70 of 83 | 52 of 61 |
| 0.2 mm | 69 of 83 | 52 of 61 |
| 0.4 mm | 68 of 83 | 49 of 61 |
| 1 mm | 64 of 83 | 37 of 61 |

- These grow: boxes, prisms, cylinders, cones, balls and rings, whole or
  halved, with holes, pockets, bosses, fillets and chamfers, open shells and
  closed hollows, revolved profiles, lofts between alike profiles, shafts with
  a keyway, bent pipes, springs, simple sweeps, screws without a thread and
  simple imported parts.
- These mostly don't: two round bodies that cross and a cross hole through a
  shaft, threads, a loft from a square to a circle, a sweep whose profile
  doesn't stand square to its path, and at a gap of 1 mm faces that meet at a
  few degrees without being tangent.
- Most tools grow in about a tenth of a second and a spring takes seconds. A
  tool that can't grow fails after about 10 seconds at most, on a very busy or
  slow device after a minute or two. The kernel can't be interrupted while it
  tries to grow a tool at once. Stop lets go of the build (`pending-nodes.md`).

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
    pub gap: f64,                 // in mm, 0 by default and then not written
}

pub enum CombineMode { Join, Cut, Intersect }

pub enum CombineChange {
    SetTarget(Option<BodyId>),
    SetTools(Vec<BodyId>),
    SetMode(CombineMode),
    SetKeepTools(bool),
    SetGap(f64),                  // appended, Part module version 63
}
```

A Combine saved before the Gap reads as one with a Gap of 0, builds the same
and is written back the same. The gap is kept under every mode and read only
under Cut. An expression of it is one of the step's expressions like any other
number's, and is dropped when the mode leaves Cut.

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
- With a Gap each tool, or its copy with Keep tools on, is grown first
  (`Shape::grow_op`): the kernel offsets its faces and extends them until
  they meet. Every face, edge and corner of the grown tool takes the name of
  the one it came from, so the names of the result don't depend on the gap
  and picks on it survive a change of the gap. That holds from and to 0 too,
  except for edges where a tool ended in a face of the Target, which a gap
  moves out of it. A pick on such an edge is found again by the faces
  beside it, with the warning to check it, and is as before once the gap is 0
  again.
- The kernel returns some broken solids as good ones, so a grown tool is used
  only when it is one valid, closed solid that doesn't cross itself, also not
  when the kernel can't tell, and has more volume than the tool. It has to
  hold points spread over all faces of the tool moved out by 0.9 of the gap,
  and at most a quarter of them moved out by 1.1 of the gap, not counting those
  the gap around another part of the tool covers, like the next winding of a
  spring. A tool that fails any of these can't grow. For a tool of flat faces
  the app then tries once more, with every new face cut by every other instead
  of only its neighbors, which is what closes a slot.
- The corners of a grown tool may lie at most 0.01 mm farther beside their
  faces than those of the tool, which matters for imported tools, and never
  more than half of the gap. Where faces meet at a few degrees the kernel
  places a corner less exactly. Such a corner is measured: its error may be a
  tenth of the gap and at most 0.05 mm, and the corner itself and points along
  each edge that ends there, inside its error, have to lie at least 0.99 of
  the gap away from the tool. So the room is there, which is what a print
  needs, but the corner isn't exact: it can lie too far out by up to that
  error, and a later Fillet or Chamfer on an edge that ends there can fail.
- Round holes and inner roundings the gap closes are removed before the tool
  grows, a hole with its floor or its drilled tip. They would close anyway, and
  the kernel turns them inside out or takes minutes over them. A bump or a post
  whose foot is rounded stays, and so does the bottom of a wider pocket.
- When the kernel can't grow a tool at once, the app splits every round face
  that spans more than half a turn in two, grows the tool and joins them
  again. The kernel fails where a hole, a keyway or a slot meets the line at
  which such a face starts, which is on the side of the x axis for a sketched
  circle.
- What comes out of these has to pass the checks above against the tool as it
  was. After every way but the first, also the one that closes slots, the shell
  has to lie at least 0.99 of the gap away from the tool's everywhere. The
  kernel moves the faces beside one that is gone on past where it was, which
  could open the room again: the wall of a shallow hole whose tip is cut off
  flat would leave 0.19 of 0.4 mm. Measuring takes at most 0.4 seconds on the
  bodies in the table above.
- Removing and splitting may ask the kernel to go on 250,000 times together for each tool. The
  kernel asks between its steps, equally often in the preview, on accepting and
  in a browser, so a tool that grows on one device grows on all. The bodies
  measured need at most 3,500 and a plate with 36 small holes 230,000, while one
  with 64 can't grow. All 250,000 took a laptop 6 seconds at most, and a clock
  of 60 seconds ends them on a device that is far slower. Changing the step
  then tries again, while Undo to the same step shows the failure again.
- A newer change waits for them like for the rest of the build, and Stop lets go
  of them with it.
- A face or edge that vanishes, like the wall of a hole that closes, leaves
  its name unused. Bent pipes keep their round faces in two pieces after the
  split, so a pick on such an edge can need a new one when the gap goes
  from or to 0.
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
- Gap grows the tool rather than moving the faces of the cut, since the
  faces of the cut have lost the parts of the tool outside the target.
- Sharp corners stay sharp rather than getting rounded, so a square pin
  leaves a square hole, which is easier to print and to measure.
- The gap is part of the Cut and not a step of its own, so the tool itself
  never changes and one step holds both numbers of a fit.
- A tool that can't grow fails the step rather than cutting with the shape
  the kernel gave, since a fit that is wrong by a fraction of a millimetre is
  not seen on the screen.

## Left out

- Combine across documents or with bodies of an Assembly.
- A New body output (Fusion's New Component option).
- A drag handle for the Gap. Growing a tool takes from 10 ms to seconds, too
  slow to follow a drag.
- A gap on some faces of a tool only.
