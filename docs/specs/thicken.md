# Thicken

Scope: the Thicken step of a Part, like Onshape's and Fusion's Thicken on
faces. It grows picked faces into a solid of one thickness, to make a cover, a
liner or a soft grip that fits a curved face. Thickening an open surface needs
surfaces, which the app does not have.

Builds on: pick fields (`picking.md`), face names (`naming.md`), the step
dialogs (`steps.md`), handles (`ux-core.md`).

## What the user does

1. Thicken sits last in the Create group, in the toolbar and the tool
   gallery. The tool search also finds it by thick, offset surface, cover,
   liner and grip. It is greyed with "Make a body first" while the part has no
   body. It has no key. A selected curved face offers it in the suggestion
   bar, a flat one does not, since Extrude does the same there.
2. The dialog shows a Faces field, the Thickness in mm, Side (Outside or
   Inside) and Operation (Add, Subtract or New body). A click picks a face, a
   click on a picked one drops it, and selected faces seed the field.
3. Outside grows out of the body, Inside into it. On the wall of a hole,
   Outside makes the hole smaller. The Side stays when a thickness is typed.
4. A new step starts Outside with Add and about a twentieth of the body's
   smallest side. When the first picked faces curve around a center on that
   side, like the wall of a hole, it starts with at most half the radius of
   their tightest bend. Later steps start with the thickness and side accepted
   last, also when a face curves tighter.
5. An arrow stands on the largest picked face and points to the Side. Dragging
   it sets the thickness. It stays when the step fails, so the user can drag
   back.

## What the step makes

- Faces that share an edge grow as one piece, others apart. Sharp edges
  between flat faces, between a flat and a round one, or between a rod and a
  cone on it, stay sharp.
- The sides of a piece stand at right angles to the picked faces along their
  border.
- Add joins the pieces with the body, Subtract cuts them out of it, New body
  keeps them apart from it, like the Operation of an Extrude.
- Inside with Add lies in the material already there, so it warns "This adds
  nothing. Pick Subtract to cut it." Outside with Subtract mostly meets no
  material, then it warns "This cut removes nothing. Pick Inside to cut into
  the body."
- Names (`naming.md`): `ThickenOffset` is the moved face and `ThickenBase` the
  one on the picked face, both with the picked face as parent. `ThickenSide`
  has the border edge as parent. Faces grown from the pieces of one face that a
  later step cut apart, like the side of a rod with a groove around it, are
  told apart as twins (`naming.md` section 13).

## When faces can't be thickened

The step fails and leaves the body as it was.

- "A picked face curves with a radius of 20 mm on that side. Enter a smaller
  thickness.": the thickness reaches the center of the tightest bend of a
  face, such as a cylinder, a fillet or the waist of a loft. The radius is
  rounded to two digits. It counts the narrow end of a cone too, where a flat
  face picked with it could still cut the fold away.
- "The thickness is too large for these faces, since the walls would cross.
  Enter a smaller thickness.": a hundredth of the thickness works, or 0.001 mm
  where that is more. Two walls of a slot growing into each other. A new face
  ending inside the body close behind another picked face counts too, though
  nothing crosses there. A rod and a cone on it that meet at less than about
  6 degrees get this message as well, since the kernel takes their edge for a
  smooth one and makes only a very thin wall.
- "The thickness is too small to build. Enter at least 0.001 mm.": the kernel
  takes less than 0.0001 mm for none.
- "A picked cone ends in a point and can't be thickened. Pick faces without a
  point."
- "These faces can't be thickened together. Pick fewer faces, or round the
  sharp edges between them first.": not even a small part of the thickness
  works. Known are two round faces that cross at a sharp edge, as a rod and the
  hole across it, and a strongly twisted loft.
- "A picked face is no longer in the model. Pick the faces again."
- "Thicken needs a body. Make a body first.", without Pick again.

The kernel hands out some broken solids as sound ones: a ball thickened past
its center, a cone with an endless volume, a twisted face with gaps of
millimetres. So the step checks on its own that it got one closed solid, that
no point of a new face lies nearer to the picked ones than asked and that no
two faces cross, picked or not (`walk/thicken.rs`). While the arrow is dragged
the last check waits for the release, in the dragged step alone.

The kernel also raises the tolerances of the faces it is given, by millimetres
when it fails, so it works on a copy of them.

## What was measured

The kernel's `BRepOffset_MakeOffset` with thickening gave the exact volume on
half and whole cylinders, boxes with rounded sides and corners, a torus, a
ball, a lofted grip with a rounded top, faces with holes and sharp edges and
corners in and out, in 1 to 20 ms each.
`BRepOffsetAPI_MakeThickSolid::MakeThickSolidBySimple` was 12 to 32 % off
wherever faces met at a sharp inner edge and called the solid valid, so the
step does not use it.

## What is stored

A new step kind, so nothing saved before changes, and a higher version of the
modeling module (`saved-format.md` section 2):

```rust
ModelingOperation::Thicken(Thicken)      // appended after OffsetFace
ModelingChange::Thicken(ThickenChange)   // appended after OffsetFace

#[serde(default)]
pub struct Thicken {
    pub faces: Vec<TopoRef>,
    pub thickness: f64, // mm, out of the body when positive, 1 by default
    pub mode: ExtrudeMode,
}

pub enum ThickenChange {
    SetFaces(Vec<TopoRef>),
    SetThickness(f64),
    SetMode(ExtrudeMode),
}
```

Side and Thickness are one saved number. When one window picks a Side while
another types a thickness, the later change sets both.

## Left out

- A thickness to both sides at once. Two steps do it.
- Picking every face that runs smoothly into the clicked one with one click.
- A different thickness per face.

## Debug driver

`msg add:thicken` opens the dialog, `msg field:faces` picks into its Faces,
`msg value:MM` sets the Thickness, `msg side:<outside|inside>` the Side and
`msg emode:<add|subtract|newbody>` the Operation.
