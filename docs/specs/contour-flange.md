# Contour flange

Scope: the Contour flange step of a Part. An open sketch curve becomes a
sheet of one thickness, bent at the curve's corners: a bracket, a channel or
a clip from one line drawing, without rounding every corner twice by hand.

Builds on: the sketch curve fields of Sweep (`sweep-path.md`), value boxes
and drag handles (`ux-core.md` section 2.4), the step dialogs (`steps.md`),
face and edge names (`naming.md`), the selection seeding (`picking.md`, The
selection seeds the tool) and the Flat pattern tool (`flat-pattern.md`), which
lays the sheet flat.

There is no sheet metal mode. The step makes an ordinary body, so every
other step works on it.

## What the user does

1. Contour flange sits in the Create group after Rib, before Flange, in the
   toolbar and the tool gallery, and the tool search finds it by its name and
   by "sheet metal", "bent sheet", "bend" and "bracket". It has no key.
   While the part has no sketch it is greyed with "Draw a sketch first".
2. The dialog shows, top to bottom:
   - Curve, a sketch curve field.
   - Sheet side, with Flip, which puts the sheet on the other side of the
     curve. Flip never shows as pressed, as the sheet starts on whichever
     side the curve turns to.
   - Width goes, segment buttons One side, Symmetric and Other side.
   - Width, Thickness and Inside radius (mm), the radius of the bends on their
     inside.
   - Operation: Add, Subtract or New body.
3. A click in Curve takes the clicked line or arc with every curve joined to
   it end to end, corners included, up to a branch. A click on another curve
   replaces them, a click on a picked one clears the field. Construction
   curves and projected edges join no chain. A click on a projected edge
   itself takes that edge alone. Circles and closed chains make no sheet.
4. The selection seeds Curve like every tool: sketch curves selected before
   the tool opens fill it with the chain of the last of them.
5. The drawn curve is one face of the sheet with its corners still sharp, so
   its lines have the sizes a drawing gives them. The sheet starts on the side
   the curve turns to, where the lines are the outside of the bends. Flip
   makes them the inside.
6. Every corner between two lines gets a bend with the Inside radius. Its
   outside is rounded by that radius and the thickness, so the sheet has one
   thickness everywhere. A line that goes straight on gets no bend. A drawn
   arc that joins its neighbors without a corner is a bend of its own radius,
   which Inside radius doesn't change.
7. Width goes says where the width goes from the sketch's plane: along its
   normal with One side, against it with Other side, half to each side with
   Symmetric.
8. The three lengths are above 0. The first curve a new flange takes sets the
   width to half the curve's length, rounded down to 1, 2 or 5 times a power
   of ten, unless the user typed a width before. The first flange of a part
   starts 2 mm thick with an inside radius of 2 mm, both less on a curve
   shorter than 40 mm, unless they were typed. A later one starts with the
   thickness and inside radius of the newest one before it that isn't
   suppressed, as a part is mostly bent from one sheet. Before means above the
   place the new step goes in, so flanges below the rollback bar don't count.
   It takes the values these have now as plain numbers, never the expression
   or parameter behind them. A Flange (`flange.md`) and a Convert to sheet
   (`convert-to-sheet.md`) count for the inside radius too, but not for the
   thickness.
9. The width and the thickness have a drag handle in the middle of the curve,
   an arrow across the sketch's plane and one across the sheet.
10. Picking the curve again after its sketch changed keeps the side of the
    sheet, as long as the curve still has one of the lines or arcs it had,
    whichever that is and whichever one is clicked. Another curve, or one
    picked after the field was cleared, decides the side again. Editing a
    number or the sketch never does.
11. The preview, errors, notes, Esc, Accept, Cancel, undo inside the dialog
    and the recovery file work as for every step dialog. Add joins the bodies
    the sheet touches, like an Extrude.
12. On Compact and Phone the dialog opens as a sheet like every step dialog,
    with the three Width goes buttons on one line at 390 px width.

## What the user sees, in errors

Sizes in these texts read in the document's unit, rounded up to two digits
there, so typing them is enough ("which need 0.28 in" for 7.1 mm).

- "Pick a sketch curve for the sheet." under the dialog while Curve is empty.
- "The sketch or a curve of the contour flange was deleted. Pick the curve
  again."
- "The curves don't join end to end. Pick curves that form one chain without
  branches."
- "The curve is closed. A bent sheet needs two free ends, so leave a gap in
  the curve."
- "The curve crosses itself. Pick curves that don't cross." also where the
  curve only touches itself.
- "The sheet runs into itself. Draw the curve further apart there, enter a
  smaller thickness, or press Flip." where the curve is fine but the sheet
  along it is not, also when it only touches itself.
- "A line is too short for the bends at its ends, which need 7.1 mm. Make it
  longer, or enter a smaller inside radius."
- "A line is too short for the bends of a sheet this thick, which need 5 mm.
  Make it longer, enter a smaller thickness, or try Flip." where no inside
  radius is small enough.
- "The curve meets an arc at a corner. Make them tangent, or draw lines there,
  whose corners get the inside radius."
- "An arc of the curve is too tight for this thickness. Draw it with a radius
  above 2 mm, or press Flip." for an arc whose inside lies past its center.
- "The sketch no longer draws the projected edge this sheet follows. Repair the
  edge in the sketch, or pick another curve." for an edge that is gone or that
  the sketch now sees end-on.

## What is stored

A new step kind, so nothing saved before changes (`saved-format.md`
section 11). It raises the modeling module's version (`saved-format.md`
section 2), so an older build refuses a project saved since.

```rust
ModelingOperation::ContourFlange(ContourFlange)     // appended after Lid
ModelingChange::ContourFlange(ContourFlangeChange)  // appended after Lid

pub struct ContourFlange {
    pub curve: CurveChain,   // as Sweep's guide rail, empty until picked
    pub right_of: Vec<Uuid>, // the curves with the sheet to their right, sorted
    pub width: f64,          // mm
    pub side: WidthSide,
    pub thickness: f64,      // mm
    pub bend_radius: f64,    // mm, inside
    pub mode: ExtrudeMode,
}

pub enum WidthSide { One, Symmetric, Other }
```

`ContourFlangeChange` has one variant per field. Left and right are seen
against the sketch plane's normal along each curve on its own, a line walked
from its start to its end and an arc counterclockwise. A curve not in
`right_of` has the sheet to its left. Building reads the first curve only. The
others are stored for the next pick, which finds the side by any of them when
the first one was deleted.

### Face names

```rust
NameTag::ContourLeg { entity: Uuid, face: SheetFace }       // a flat part or drawn arc
NameTag::ContourBend { curves: [Uuid; 2], face: SheetFace } // the bend between two lines, sorted
NameTag::ContourEnd { entity: Uuid, side: CapSide }         // the rim at the free start or end of a curve
NameTag::ContourFlank { side: CapSide }                     // the rim at the lower (Start) or upper (End) end of the width

pub enum SheetFace { Drawn, Offset }  // along the drawn curve, or the other side of the sheet
```

They hold through changes of every number, of Width goes and of the sketch's
dimensions, and when lines are added or removed elsewhere in the curve. None
depends on which curve was clicked: an end is named after the curve it closes
and which end of that curve it is. When a line is added or removed at an end,
that end's name goes, and a step that used it fails and asks for another pick,
as the sheet has no face there any more. When the last line is drawn anew in
the same place, the pick stays on its end with a warning. Edges are named after
the faces they lie between (`naming.md` section 2).

## How it builds

- The section of the sheet is made in the sketch's plane: the curve with its
  bends, the same moved over by the thickness, and two straight ends. Lines
  become lines and bends arcs about one center, so the flat pattern reads the
  bends without a tolerance.
- The section is checked for meeting itself before it is extruded, as the
  kernel would make a wrong body of it.
- It is extruded over the width and joined, cut or kept apart like the solid
  of an Extrude.

## Decisions

1. The bends follow from the corners, so a sketch needs no arcs and a new
   inside radius is one number.
2. A sheet that only touches itself is refused as well, since it would be one
   closed body that no flat pattern can lay flat.
3. Thickness and inside radius belong to each step. A new one copies them from
   the last, which saves setting up a sheet metal rule. Changing the first one
   doesn't change the others; a parameter in both does.
4. The curve is a face of the sheet, never its middle.
5. An arc met at a corner is refused rather than bent, as a sheet can't be
   bent across a bend.

## Left out

- A radius per corner. A corner drawn as an arc has its own.
- Flanges on the edges of a body and reliefs, which are their own step
  (`flange.md`).
- Contour flange on the suggestion bar.
