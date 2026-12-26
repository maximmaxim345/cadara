# Flange

Scope: the Flange step of a Part. Picked straight edges of a sheet get a wall
bent up from them, with the bend, the reliefs beside it and the gap at corners
made in one go: a lip, a bracket, a tray.

Builds on: the Edges field of Fillet (`picking.md`, `edge-pick-preview.md`),
value boxes and drag handles (`ux-core.md` section 2.4), the step dialogs
(`steps.md`), face and edge names (`naming.md`), Contour flange
(`contour-flange.md`), which makes the first sheet of many parts, and the Flat
pattern tool (`flat-pattern.md`), which lays the result flat.

There is no sheet metal mode. The step works on every body with a flat part of
one thickness, whether it came from an Extrude, a Contour flange, another
Flange or an imported file.

## What the user does

1. Flange sits in the Create group after Contour flange, in the toolbar and the
   tool gallery, and the tool search finds it by its name and by "sheet
   metal", "edge flange", "bend", "tab" and "hem". It has no key. While the
   part has no body it is greyed with "Make a body first".
2. The dialog shows, top to bottom:
   - Edges, a field for edges like that of Fillet. A click on a face takes all
     its edges.
   - Position, segment buttons Beyond edge and Flush.
   - Length (mm), Angle (degrees) and Inside radius (mm).
   - Start inset and End inset (mm).
   - Relief, segment buttons Square, Round and None, with Relief width and
     Relief depth (mm) below. They show while an inset is above 0, and the
     two sizes only with Square and Round.
   - Corner gap (mm), with two or more edges.
3. Edges selected before the tool opens fill Edges.
4. A sheet has two edges along each rim. The flange bends to the side the
   picked edge lies on: up from the top edge, down from the bottom one. To
   bend it the other way, pick the other edge.
5. Beyond edge starts the bend at the edge, so the part grows by it. Flush
   starts it so far behind the edge that the sharp corner of the flange's
   outside lies at the edge. From 90 degrees up nothing passes the edge, and
   the part keeps its outside size. Below 90 degrees the flat part leans out
   past the edge from that corner.
6. Length runs along the outside of the flange from the sharp corner the
   outsides would meet in, as the lines of Contour flange do. Past 90 degrees
   that corner runs away, so there it counts from where the bend reaches
   furthest.
7. Angle is how far the flange turns out of the sheet's plane, 90 for a wall
   that stands on it, from 2 to 170.
8. The insets leave that much of every picked edge free at its start and its
   end. Start is the left end seen from outside the sheet with the flange
   bending up. The relief is a cut beside the bend, so the sheet doesn't tear
   there: Square, or Round with a half circle at its end. At a square end it
   stops at the end of the edge, so an inset smaller than Relief width gives a
   narrower relief and nothing is cut across a slit or beside a tab. None
   leaves the relief out with a note, and isn't possible with Flush, as the bend would start inside
   the sheet.
9. Two picked edges that meet at a square corner get flanges that end along
   the corner's diagonal, Corner gap apart, with a square as wide as the sheet
   is thick cut out of the corner. All four edges of a plate make a tray. Two
   edges set in at their corner get their own reliefs instead. The corner may
   have any angle then, or be rounded or chamfered, as long as no relief
   reaches the other flange's bend and the reliefs don't cut a piece of the
   sheet off.
10. The first edge at the rim of a sheet a new flange takes sets the numbers
    the user hasn't typed. An edge no flange can be bent from sets none, so a
    wrong click before it doesn't matter:
    Length to ten times the thickness and Corner gap to a quarter of it, both
    rounded down to 1, 2 or 5 times a power of ten, and Inside radius, Relief
    width and Relief depth to the thickness. Inside radius is that of the
    newest Contour flange, Flange or Convert to sheet before it instead, if there
    is one that isn't suppressed. In the same way a new Contour flange takes the inside
    radius of a Flange.
11. The flange at the first picked edge has a drag handle for the length, an
    arrow along it, and one for the angle, an arc around the bend. Both sit at
    the middle of the flange, also when the insets differ.
12. The preview, errors, notes, Esc, Accept, Cancel, undo inside the dialog
    and the recovery file work as for every step dialog. While Edges is active
    the sheet shows without the flange below the green preview, as for Fillet,
    so its edges stay to pick.
13. On Compact and Phone the dialog opens as a sheet like every step dialog,
    with the three Relief buttons on one line at 390 px width.
14. A flange cuts and joins only the body its edge belongs to. Another body
    keeps its shape and stays a body of its own, also when the flange touches
    or crosses it. An Extrude with Add merges the bodies it touches
    (`steps.md`), but there the user picks Add or New body, and a flange has
    no such choice, like Fillet. Edges of several bodies may be picked in one
    step.

## What the user sees, in errors

- "Pick the edges of the sheet to bend flanges up at." under the dialog while
  Edges is empty.
- "The picked edges are no longer in the model. Pick the edges again." when all
  are gone. When only some are, the others keep their flanges and the step
  warns, as Fillet does.

Sizes in these texts read in the document's unit. A least size is rounded up to
two digits there, so typing it is enough ("by 0.079 in or more" for 2 mm).

An edge no flange can be bent from is named, and the text says what to pick:

- "Edge 1 is curved. Pick a straight edge at the rim of a sheet."
- "Edge 1 runs along a bend or a rounding. Pick a sharp edge where a flat part
  of the sheet ends."
- "Edge 1 isn't at the rim of a sheet. Pick an edge where a flat part of the
  sheet ends." for the foot of a wall.
- "Edge 1 runs through the thickness of the sheet. Pick a long edge of its
  rim."
- "The part is 30 mm thick at Edge 1, too thick for a sheet of its size. Pick
  an edge of a thin flat part." A sheet reaches back from the picked edge by at
  least three times its thickness, measured to the furthest point of its far
  side, also when that is round. A block can pass at its short edges and not at
  its long ones, as it reaches further back from the short ones. Judging it by
  its shorter side instead would refuse a flange at the end of a narrow strip.
- "The rim at Edge 1 isn't square to the sheet. Pick an edge with a square rim,
  or suppress the step that slants it."
- "The other side of the rim at Edge 1 is rounded or chamfered. Suppress that
  step, or put the flange before it."
- "The sheet isn't equally thick all along Edge 1. Set the flange in from the
  ends, or pick another edge."
- "The sheet goes on past an end of Edge 1, where a flange would tear it. Set
  the flange in there by 2 mm or more. For flanges that meet at a corner, pick
  their edges in one step." beside a flange of an earlier step, a wall or an
  inner corner, and with Flush at the end of a tab that stands out less than
  the bend takes.
- "Edge 1 ends at a corner that isn't square, so its flange can't lie flush
  there. Pick Beyond edge, or set the flange in there by 8.1 mm or more."
- "The sheet gets narrower right behind an end of Edge 1, so its flange can't
  lie flush there. Pick Beyond edge, or set the flange in there by 11 mm or
  more."
- "The relief at Edge 1 cuts the corner beside it off. Set the flange in there
  by 4.1 mm or more, or enter a smaller relief." at a sharp corner.
- "The reliefs at Edge 1 cut a piece of the sheet off. Enter a smaller relief,
  or other insets." where they reach a slot behind the edge.

Sizes and pairs that don't work:

- "The flange is too short for its bend, which needs 4.1 mm. Make it longer, or
  enter a smaller inside radius."
- "A flush flange on part of an edge needs reliefs. Pick Square or Round, or
  Beyond edge."
- "A round relief is at least half as deep as it is wide. Enter a depth of 2 mm
  or more."
- "Nothing is left of Edge 1 for a bend. Enter smaller insets."
- "The flush bends beside Edge 1 leave nothing of it for its own. Enter a
  smaller inside radius, or pick Beyond edge." on the short side of a narrow
  tray.
- "Edge 1 is too short for the corners with the flanges beside it. Enter a
  smaller corner gap, or take the edge out of Edges."
- "A flush bend takes 5 mm of the sheet at Edge 1, more than there is. Pick
  Beyond edge, or enter a smaller inside radius."
- "A flush bend takes 4 mm of the sheet at Edge 1, where the part gets thicker.
  Pick Beyond edge, or enter a smaller inside radius." for a lid that hangs
  over its block by less than the bend takes, or with something standing on the
  sheet there. What a flange cuts away is always one thickness of the sheet.
- "The part gets thicker than the sheet within the relief at Edge 1. Enter a
  smaller relief."
- "The part gets thicker than the sheet within the corner cut out beside
  Edge 1. Set the flanges in there."
- "The flange at Edge 1 is too long for the angle, as its neighbors meet above
  it. Make the flanges shorter."
- "Edge 1 and Edge 2 are the two sides of one rim. Keep only the one on the
  side to bend to."
- "Edge 1 and Edge 2 meet at a corner that isn't square. Set both flanges in
  there by 6.9 mm or more, or give each its own step."
- "The flanges at Edge 1 and Edge 2 take each other's sheet at their corner.
  Set both in there by 9.1 mm or more, or neither." Without "or neither" where
  the corner isn't square. The inset is the least one with which each flange
  and its relief stay on their side of the corner's bisector. At a rounded or
  chamfered corner the lines of the two edges make that corner, and an error
  that names one of them gives the inset that suits its neighbor too. Smaller
  insets that work, such as two reliefs that share the square at a corner, are
  taken as well.
- "The sheet between Edge 1 and Edge 2 is too narrow for two flush bends. Enter
  a smaller inside radius or relief, or pick Beyond edge."
- "The sheet between Edge 1 and Edge 2 is too narrow for the reliefs. Enter a
  smaller relief."
- "The flanges at Edge 1 and Edge 2 run into each other. Make them shorter, or
  set them in at their corner."

The step still builds, with a warning:

- "The sheet has a hole or a cut where the flange bends, which the bend closes.
  Pick Beyond edge, or move the hole." with Flush. Beyond the edge the bend
  leaves a hole beside it alone, however close it is.
- "The flange runs into the part and joins it there. Make it shorter, or set it
  in."

And with a note, "Without a relief the sheet tears where the flange ends beside
it."

## What is stored

A new step kind, so nothing saved before changes (`saved-format.md`
section 11). It raises the modeling module's version (`saved-format.md`
section 2), so an older build refuses a project saved since.

```rust
ModelingOperation::Flange(Flange)     // appended after ContourFlange
ModelingChange::Flange(FlangeChange)  // appended after ContourFlange

pub struct Flange {
    pub edges: Vec<TopoRef>,      // empty until picked
    pub length: f64,              // mm
    pub angle: f64,               // radians
    pub bend_radius: f64,         // mm, inside
    pub position: FlangePosition,
    pub inset: [f64; 2],          // mm, start and end
    pub relief: Relief,
    pub relief_width: f64,        // mm
    pub relief_depth: f64,        // mm
    pub gap: f64,                 // mm
    pub twins: Vec<(TopoRef, u32)>, // numbers of edges, see Face names, left out when empty
}

pub enum FlangePosition { Beyond, Flush }
pub enum Relief { None, Square, Round }
```

`FlangeChange` has one variant per field. The start of an edge is where it
begins walking around the picked side of the sheet with the sheet to the left.
It doesn't depend on how the edge was made or picked. The thickness isn't
stored, each build reads it from the sheet at the edge.

### Face names

```rust
NameTag::FlangeBend { face: BendSide }                     // the inside and outside of the bend
NameTag::FlangeLeg { face: BendSide }                      // the same of the flat part
NameTag::FlangeTip                                         // its free end
NameTag::FlangeFlank { side: CapSide }                     // its rim at the start or end
NameTag::FlangeBendFlank { side: CapSide }                 // the end of the bend at a corner with another flange
NameTag::FlangeRelief { side: CapSide, wall: ReliefWall }  // the walls of a relief

pub enum BendSide { Inside, Outside }
pub enum ReliefWall { Inner, Back, Outer }  // Inner beside the bend, Outer away from it
```

The only parent of each is the picked edge, by the name it was picked with. So
the names of one flange don't depend on the other picked edges or their order.
They hold through changes of every number, of Position and of the sheet's size.

The pieces of an edge that a later step split share one name (`naming.md`
section 13). So that their flanges don't, every picked edge has a number among
the picks with its name. It is 0 for nearly all of them. A new pick gets the
lowest number no pick of its name ever had in this step, and keeps it while
other edges are added, dropped or put in another order. A number once given
never goes to another edge, or a pick on the old flange would move to the new
one without a word. So `twins` stores the numbers above 0, and a dropped edge
stays in it with its number, 0 too. Picked again it gets the number back.

An edge counts as the same one while its stored pick is the same. Picked again
after the sheet changed its size there it is a new one and gets a new number,
also when the edge was never split. What was picked on its flange then goes
through the repair, which warns (`naming.md` section 10). Looks right on a
repaired edge keeps its number. When the edge has another name now, it gets one
that is free among those, and the edges that had the name keep theirs.

The parent of the names is `SplitPiece { index: number }` of this step for
numbers above 0, with the picked edge as its parent. Applying `SetEdges`, a new
step or a replaced reference sets the numbers, so each replay sets the same
ones.

Edges are named after the faces they lie between (`naming.md` section 2). When
an edge is added at a corner or an inset leaves 0, the edges at the end that
changes get other neighbors and may need a new pick.

## How it builds

- Each build finds the sheet at a picked edge: two flat faces square to each
  other, of which the rim is the one that is narrow for how far the other
  reaches back. The sheet is as thick as the rim is wide.
- What the flanges take of the sheet, their strips, reliefs and corner squares,
  is compared as rectangles on it before anything is cut, a round relief by its
  round shape where the rectangles overlap. No pair may cut away the sheet
  right behind the other's bend.
- Whether the cuts take a piece of the sheet off is read from the cut sheet,
  which has to stay one piece. The step then finds the flange or the pair that
  does it, and names an inset where one helps.
- The cuts pass the sheet by 0.01 mm, so nothing the kernel rounds off its
  faces stays behind, and something 1 mm away isn't touched. When the body has
  material in that hundredth above or below the sheet, the sheet isn't one
  thickness there and the step says so.
- Bend and flat part are extruded from their exact section, so the flat pattern
  reads radius and angle without a tolerance.
- Reliefs, corner squares and the strip a flush bend replaces are cut first in
  one cut, then all flanges of one body are joined in one go. A join that fails
  is tried again with a tolerance of 0.0001 mm. One that still leaves two
  bodies fails the step, so a flange never ends up beside its sheet.
- A step that fails leaves the body as it was.

## Decisions

1. The bend goes to the side of the picked edge, so the click says it all and
   no Flip is needed.
2. The angle ends at 170 degrees and starts at 2, as the flat pattern can't
   read bends outside of that. A closed hem comes later.
3. Nothing of the flange reaches into the sheet, as it would fill a hole beside
   the rim.
4. One set of numbers for all edges of a step. Another length is another step.
5. A corner between flanges always gets its relief, as wide as the sheet is
   thick. Without one the flat sheet tears in a point.
6. Two flanges of one step don't meet at a slanted corner, as its relief and
   its gap would need sizes of their own. Set in there they build.

## Left out

- A flip, an inset per edge and a different gap per corner.
- Corners where one flange covers the end of the other, and closed hems.
- Flange on the suggestion bar.
