# Rib

Status: built after 0.1.

Scope: the Rib step of a Part, like Fusion's Rib. An open sketch curve
becomes a thin wall that grows in the sketch's plane until it meets the
body, and joins it: a gusset in the corner of a bracket or a stiffener
between a boss and the wall of a housing, without drawing the closed shape
an Extrude needs.

Builds on: the sketch curve fields of Sweep (`sweep-path.md`), value boxes
and drag handles (`ux-core.md` section 2.4), the step dialogs
(`steps.md`), face and edge names (`naming.md`) and the selection seeding
(`picking.md`, The selection seeds the tool).

## What the user does

1. Rib sits in the Create group after Gear, before Contour flange, in the toolbar
   and the tool gallery, and the tool search finds it by its name and by
   "web", "gusset" and "stiffener". It has no key. While the part has no
   body or no sketch it is greyed with the reason, like Sweep and Hole.
2. The dialog shows, top to bottom:
   - Curve, a sketch curve field.
   - Direction, with Flip, which grows the rib to the other side of the
     curve. Flip never shows as pressed, as a rib starts on whichever side
     the body lies nearer on.
   - Side, segment buttons Both sides, One side and Other side.
   - Thickness (mm).
3. A click in Curve takes the clicked line or arc with every curve joined
   to it end to end, corners included, up to a branch. A click on
   another curve replaces them, a click on a picked one clears the field.
   Construction curves join no chain. A projected edge joins no chain
   either, as it lies on the body, so a drawn line across a corner is taken
   without the edges projected beside it. A click on a projected edge itself
   takes that edge alone. Circles and closed chains make no rib.
4. The selection seeds Curve like every tool: sketch curves selected
   before Rib opens fill it with the chain of the last of them.
5. The curve is the free edge of the rib. Its ends need not reach the body: they
   run on, a line straight ahead and an arc along its tangent, until they
   meet it. Where they cross into the body the rib stops at its surface.
   An end may not run on across the curve itself, though, also when that is
   behind the body, as for a hoop over a post with one end higher than the
   other. Ends that cross each other behind the body are fine.
6. The rib fills the plane between the curve and the body on one side of
   the curve. A new Rib takes the side on which the body lies nearer to
   the middle of the curve, so it mostly needs no Flip. Taking another
   curve decides again, editing the thickness or the sketch never does.
7. Side says where the thickness goes from the sketch's plane: half to
   each side with Both sides, along the plane's normal with One side,
   against it with Other side.
8. Thickness takes lengths above 0. The first curve a new Rib takes sets it
   to a tenth of the curve's length, rounded down to 1, 2 or 5 times a power
   of ten, unless the user typed a thickness before. It has a drag handle: an arrow
   across the sketch's plane at the middle of the curve.
9. A rib always adds, so the dialog has no Operation. It joins every body
   it meets, so a rib between two bodies makes them one. It never makes a
   body of its own.
10. The preview draws the rib green and translucent, like an Extrude's Add.
    Errors and notes show in the status block. Esc, Accept, Cancel, undo
    inside the dialog and the recovery file work as for every step dialog.
11. On Compact and Phone the dialog opens as a sheet like every step
    dialog, with the three Side buttons on one line at 390 px width.

## What the user sees, in errors and notes

- "Pick a sketch curve for the rib." under the dialog while Curve is empty.
- "The sketch or a curve of the rib was deleted. Pick the curve again."
- "The curves don't join end to end. Pick curves that form one chain
  without branches."
- "A rib can't follow a spline or an ellipse yet. Draw its edge with lines and arcs."
- "The curve is closed. Pick an open curve, or extrude the closed shape."
- "The curve crosses itself. Pick curves that don't cross."
- "An end of the curve runs on across the curve itself, in front of the
  body or behind it. Point both ends at each other, or turn them clear of
  the curve."
- "The ends of the curve cross before they reach the body. Turn them apart,
  or draw them up to the body."
- "Rib needs a body to grow to. Make a body first."
- "The body doesn't close the rib on this side of the curve. Press Flip to
  grow it the other way." when the other side builds.
- "An end of the curve runs past the body. Turn it toward the body, or draw
  it up to the body." when no side builds and an end misses the body.
- "The body doesn't close the rib on either side of the curve. Move the
  curve so the body lies all along one side of it." when no side builds
  though both ends meet the body, as between two posts without a floor.
- "The rib is thicker than the body it grows to. Enter a smaller
  thickness, or change its side." when a thin wall would close but this
  one reaches past the body's side, also when it runs around a boss and
  another wall closes it there.
- "The curve lies in the body, so the rib adds nothing. Draw it beside the
  body." also when it lies on a face of the body and grows into it, with
  Flip named as above when the other side builds.
- "The rib could not be combined with the body. Try a slightly different
  thickness or curve." when the boolean fails or gives a body the step
  can't vouch for.
- As an info line, "Part of the curve has no body behind it, so the rib
  leaves it out." when some stretches of the curve close and others don't.

## What is stored

A new step kind, so nothing saved before changes (`saved-format.md`
section 11): projects saved before it load and build as they did. It
raises the modeling module's version (`saved-format.md` section 2), so an
older build refuses a project saved since.

```rust
ModelingOperation::Rib(Rib)        // appended after Gear
ModelingChange::Rib(RibChange)     // appended after Import

pub struct Rib {
    pub curve: CurveChain,   // as Sweep's guide rail, empty until picked
    pub flipped: bool,       // grows right of the first curve, else left
    pub side: RibSide,
    pub thickness: f64,      // mm
}

pub enum RibSide { Both, One, Other }

pub enum RibChange {
    SetCurve(CurveChain),
    SetFlipped(bool),
    SetSide(RibSide),
    SetThickness(f64),
}
```

Left and right are those of the first picked curve seen against the
sketch plane's normal, a line walked from its start to its end and an arc
counterclockwise. They don't depend on where the body is, so a later
change of the body never turns a rib around, it fails with Flip named.

The thickness is `Number::Thickness`, as a Shell's, and takes parameters
and expressions.

### Face names

```rust
NameTag::RibEdge { entity: Uuid }  // the free face along one curve
NameTag::RibEnd { side: CapSide }  // the free face where the curve's Start or End runs on
NameTag::RibFlank { side: CapSide } // the flat side at the lower (Start) or upper (End) end of the thickness
```

They hold through changes of the thickness, the body and the sketch's
dimensions. A line that runs on straight is one face and keeps the name of
its curve. The chain is walked so that its first stored curve runs from its
own start to its end, as for left and right. Start is the end the chain
comes from, End the one it goes to. Edges are named after the faces they lie between (`naming.md` section 2).

## How it builds

- A band is made in the sketch's plane: the curve with its ends run on to
  a circle around the body and the curve, closed along the circle on the
  side the rib grows to. Extruded by the thickness, with the body cut out
  of it, it falls into pieces. The pieces that touch the picked curve and
  not the circle are the rib. A piece that reaches the circle is not
  closed by the body.
- Where the two ends cross before they reach the circle they stop there.
  A rib that would reach the crossing is refused.
- A rib the body leaves open anywhere is tried as a thin wall, on both
  sides of the sketch's plane, and one that builds nothing then on the
  other side of the curve, to name what helps.
- A rib that closes is compared with the thin wall only when the line of an
  end comes out behind the body along the rib. Where the thin wall leaves a
  piece behind the body that the rib joins, the rib is thicker than the
  body.
- The pieces are fused with the bodies they touch through the checked
  boolean of Coil, so the step gives a body the kernel's checks accept, with
  the rib's volume added, or fails.
- The kernel's own rib feature (`BRepFeat_MakeLinearForm`) is not used. On
  a housing with a boss, a post on a plate and a curve inside a wall it
  crashed, a curve ending short of the body it refused, and a line drawn
  in the other direction gave a wrong body it called valid. The band
  built all of them with the expected volume.

## Decisions (Fusion where the issue left a choice)

1. One mode, the wall in the sketch's plane. Fusion's Web, which grows
   across the plane, is left out.
2. The rib always runs to the body. Fusion's depth option is left out.
3. One rib is one chain. Several separate curves take several steps.
4. The whole joined chain is taken by one click, as a rib across a corner
   needs both lines.
5. The chosen side is stored, not found again on each build.
6. The rib fills what lies between the curve and the body, also behind a
   protrusion, as Fusion does. It is not a straight shadow of the curve.

## Left out

- Draft on the flanks and fillets at the root, made by later steps.
- Circles as the curve.
- Rib on the suggestion bar.
