# Scale

Scope: the Scale step of a Part, which makes bodies larger or smaller by
one factor, as Fusion's uniform Scale and Onshape's Transform by scale do.
It fixes an import in the wrong unit, makes up for shrinkage in a print or
makes a smaller model of a part.

Builds on: body fields and the selection (`picking.md`), face and edge
names (`naming.md`), the step dialogs (`steps.md`).

## What the user does

1. Scale sits in the Create group after Move, in the toolbar and the tool
   gallery. The tool search finds it by its name and by "resize",
   "enlarge" and "shrink". It is greyed with "Make a body first" while the
   part has no body. It has no key.
2. The dialog shows a Bodies field, the Scale factor, and "Scale about"
   with Body center, Origin and Vertex. Vertex adds a Vertex field.
3. Bodies takes one or more bodies, picked by any of their faces or their
   row in the Parts panel. A second pick on a body removes it. Selected
   faces and rows choose the bodies, else a new Scale starts with the only
   body of the part.
4. The factor starts at 1, the size as it is, and is typed: 2 doubles
   every length, 0.5 halves it, 25.4 makes millimetres of an import whose
   inches were read as such. It takes parameters and expressions without a
   unit. It has no handle in the view, as the handles there drag lengths
   and angles and none fits a ratio.
5. "Scale about" is the point that stays in place:
   - Body center, the default, is the middle of the box around all the
     bodies together, so several bodies keep their arrangement. The box
     lies along the origin axes.
   - Origin is the part's origin.
   - Vertex is a picked vertex of any body. Its field shows the vertices
     of the face under the cursor, takes the one nearest the cursor that
     nothing hides, and ends picking.
6. The preview shows the scaled bodies. It hides while the Vertex field
   picks, so the vertices picked are those before the Scale.
7. Accept makes the whole draft one undo step. The dialog, its drafts,
   undo inside it and the recovery file work as for every step
   (`steps.md`).

## What happens to the bodies

- Everything on them scales, holes and fillets too. The steps and sketches
  above keep their numbers, and a later step works on the scaled bodies
  with sizes of its own.
- They keep their id, name, number, eye and material, and every face, edge
  and vertex keeps its name. So picks of later steps hold when the factor
  changes.
- A piece of a cut body is found again after an edit above like in a Move,
  with a warning when it may be another one (`naming.md` section 16).
- A Pattern below the Scale that repeats a step above it copies that step at
  its old size and place, as with a Move between them.
- Planes stay planes and cylinders stay cylinders.
- The thread drawn in a hole scales with its wall (`hole.md`).

## One factor only

There is no non uniform scaling, with a factor per axis. It turns circles
into ellipses and the faces of holes, fillets and cylinders into splines,
which have no axis for a Hole, a joint or Measure to take, and which later
fillets and cuts handle worse. A length that has to change on its own is
better changed in the sketch or the step that made it.

## What the user sees, in errors

- "Pick the bodies to scale." and "Pick the vertex that stays in place."
  while a field is empty. A Scale missing either builds nothing.
- "Enter a factor from 0.001 to 1000, like 2 or 25.4." in the dialog for
  any other number, and "The scale factor has to be from 0.001 to 1000."
  on the step when a parameter takes it there.
- "A body to scale is no longer in the model. Pick the bodies again." (Pick
  again on Bodies).
- "The vertex to scale about is no longer in the model. Pick it again."
  (Pick again on Vertex).
- "The bodies could not be scaled by this factor. Try a slightly different
  one." when the kernel fails or makes an unsound body of a sound one.
- A failed Scale leaves the bodies as they were.

## What is stored

A new step kind, so nothing saved before changes (`saved-format.md`):

```rust
ModelingOperation::Scale(Scale)        // appended after ConvertToSheet
ModelingChange::Scale(ScaleChange)     // appended after ConvertToSheet
Number::Factor                         // the factor's expression

#[serde(default)]
pub struct Scale {
    pub bodies: Vec<BodyId>,
    pub center: ScaleCenter,
    pub factor: f64,                   // 1 when missing
}

pub enum ScaleCenter { Bodies, Origin, Vertex(Option<Box<TopoRef>>) }

pub enum ScaleChange {
    SetBodies(Vec<BodyId>),
    SetCenter(ScaleCenter),
    SetFactor(f64),
}
```

The Scale references the steps that made its bodies and its vertex, so the
Design tree refuses to move it above them.

Tests: `crates/modeling-module/tests/scale.rs`.

## Left out

- Factors per axis (above).
- Scaling sketches. Their dimensions do that.
- Sketch points and arc centers as the point that stays in place.
