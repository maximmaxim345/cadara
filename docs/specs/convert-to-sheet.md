# Convert to sheet

Scope: the Convert to sheet step of a Part. A hollow body of one thickness with
sharp edges, like a shelled box with one open side, becomes a sheet that can be
bent and laid flat: some of its edges get a bend, the others are ripped open.

Builds on: Shell, which makes most such bodies, Flange (`flange.md`), whose
start values, edge numbers and name tags it shares, the Edges field of Fillet
(`picking.md`, `edge-pick-preview.md`), the step dialogs (`steps.md`), face and
edge names (`naming.md`), and the Flat pattern tool (`flat-pattern.md`), which
lays the result flat.

There is no sheet metal mode. The step works on every body of flat walls, from
an Extrude, a Shell, a cut or an imported file.

## What the user does

1. Convert to sheet sits in the Create group after Flange, in the toolbar and
   the tool gallery, and the tool search finds it by its name and by "sheet
   metal", "unfold", "rip", "bend" and "box". It has no key. While the part has
   no body it is greyed with "Make a body first".
2. The dialog shows, top to bottom:
   - Face, a field for the one flat face that stays where it is.
   - Edges, a field for the edges that get a bend.
   - Inside radius, Corner gap and Relief (mm).
3. A click on a face fills Face and proposes all of Edges, and Edges picks
   next. So a box needs one click and Accept. A face selected before the tool
   opens does the same. Edges picked before the face stay as they are, and
   nothing is proposed.
4. The proposal bends all edges around the face, then goes on outwards from
   wall to wall until every wall hangs on one bend. Of several edges a wall can
   hang on it takes the one nearest to the face, then the longest. Edges of one
   length are told apart by their names, so every platform proposes the same.
   Where that edge would lay the wall on another one once the sheet is flat, as
   beside an inward corner of the floor, it takes the next one that doesn't. When
   no choice of edges lies flat, it proposes the plain one and the step warns.
5. A click on another edge bends it and rips the one it replaces, so every wall
   still hangs on one bend. A click on a bent edge takes it out. Either of the
   two sharp lines of an edge stands for it, the one inside or the one outside.
   The step always holds the same one of them, that with the smallest name, and
   the view shows that one as picked.
   A click on a face adds the edges of that wall where it meets another one and
   leaves those bent already as they are. An edge where no two walls meet is
   left out with a notice.
6. The proposal is stored as picked edges. When the body changes later the
   edges stay as they are and nothing is chosen anew. Another face proposes
   anew, and clearing the face clears the edges with it.
7. Every bent edge gets the inside radius inside, and that plus the thickness
   outside. Every other edge is ripped: the two walls end square, with their
   insides Corner gap apart.
8. Where a bend ends beside another one, a square as wide and deep as Relief is
   cut out of the wall between them. Where the two bends meet slanted, the walls
   of that cut stand square to each of them. The same goes beside a bend that ends
   where its wall runs on, so the sheet doesn't tear there.
9. The numbers the user hasn't typed come from the thickness when the face is
   picked: Corner gap a quarter of it, rounded down to 1, 2 or 5 times a power
   of ten, Relief the thickness, and Inside radius the thickness too, or that of
   the newest sheet step before it, as for Flange. The thickness is measured
   and has no field.
10. The preview, errors, notes, Esc, Accept, Cancel, undo inside the dialog and
    the recovery file work as for every step dialog. While Edges is active the
    sharp body shows below the preview, as for Fillet, so its edges stay to
    pick. Bends are green, what is cut away is red.
11. On Compact and Phone the dialog opens as a sheet like every step dialog.
12. Only the body of the picked face changes.

## What it takes

Flat walls of one thickness that meet at sharp edges, upright or leaning, open
at any side or closed all around, with holes and notches in them. A slot across
an edge splits its bend in two. Bodies of one bend, like an L, work too. The
floor and every other wall may have inward corners, as an L, T or U has. What
stands free on one side of a wall, like a boss on the floor, stays there. A
pocket, a rim or another part of a wall that is thinner on one side only stays
too, though Flat pattern then warns or refuses.

An edge that Shell left sharp on one side and rounded by one thickness on the
other counts as sharp. So does a corner of the outside rounded by exactly the
thickness, which is the same shape.

## What the user sees, in errors

- "Pick the face that stays in place. The edges to bend come from it." under
  the dialog while Face is empty.
- "The picked face is no longer in the model. Pick the face again."
- "The picked face is curved. Pick a flat face of a wall."
- "The picked edges are no longer in the model. Pick the edges again." when all
  are gone. When only some are, the step warns, as Fillet does.
- "The part is 40 mm thick behind the picked face, too thick for a sheet.
  Hollow it with Shell first, or pick a face of a thin wall." for a block, and
  for the rim of a box.
- "No other wall meets the picked one, so there is nothing to bend. Bend walls
  up with Flange instead." for a flat plate.
- "One wall is 3 mm thick, the picked one 2 mm. A sheet has one thickness. Make
  them equal first."
- "A wall is only 1 mm thick in one place, 2 mm in the rest. A sheet has one
  thickness. Suppress the step that thins it." where a groove runs across a
  wall or beside an edge.
- "Three walls meet in one line, and a sheet can't branch. Make the divider a
  part of its own."
- "A corner is rounded already. Suppress that step, the bends get their own
  radius." for a fillet or a bend between two walls.
- "Something other than a sharp edge joins two walls, or stands at the rim or a
  hole of one. Suppress the step that made it." for a chamfer on the one edge a
  wall hangs on, a boss flush with a rim and a tube around a hole.
- "Something stands on a wall where it is bent or ripped. Move that step after
  this one." for a boss at an edge, and for a chamfer between two walls that
  hang together over others too.
- "A wall hangs on no bend. Pick one of its edges."
- "The bends and rips cut a piece of the part off. Enter a smaller inside
  radius, corner gap or relief." also where only a strip of a wall lies along a
  ripped edge, narrower than what is cut off there.
- "Edge 1 isn't where two walls meet. Take it out of Edges."
- "Edge 5 closes a ring of walls, which can't lie flat. Take it out of Edges."
- "Nothing is left of Edge 1 for a bend. Enter a smaller inside radius or
  relief." also where a part of a wall along the edge is a strip narrower than
  the bend.
- "The wall isn't equally thick along Edge 1. Suppress the step that cuts into
  it there." for a groove inside that ends at a bend.
- "A relief cuts into the bend at Edge 1. Enter a smaller relief."

The step still builds, with a warning:

- "A hole reaches into the bend at Edge 1, so the bend is open there. Move the
  hole, or enter a smaller inside radius."

- "Laid flat, the wall bent at Edge 1 would lie on another one. Click another of
  its edges to bend it there instead." where both walls at an inward corner bend
  from the floor, for example. Flat pattern refuses such a sheet. A body that no
  choice of edges lays flat, like a floor with walls all around a hole, keeps the
  warning whatever is clicked.

## What is stored

A new step kind, so nothing saved before changes (`saved-format.md`
section 11). It raises the modeling module's version (`saved-format.md`
section 2), so an older build refuses a project saved since.

```rust
ModelingOperation::ConvertToSheet(ConvertToSheet)     // appended after Flange
ModelingChange::ConvertToSheet(ConvertToSheetChange)  // appended after Flange

pub struct ConvertToSheet {
    pub face: Option<TopoRef>,      // the face that stays
    pub bends: Vec<TopoRef>,        // the edges to bend, any two walls may meet there
    pub bend_radius: f64,           // mm, inside
    pub gap: f64,                   // mm
    pub relief: f64,                // mm, width and depth
    pub twins: Vec<(TopoRef, u32)>, // numbers of edges as for Flange, left out when empty
}
```

`ConvertToSheetChange` has one variant for the face with its edges, one for the
edges and one per number. An edge in `bends` stands for a bend between any two
walls, also between two that both don't touch the picked face.

### Face names

- Walls, rims and holes keep their names, as they are cut from the body and not
  made anew. So does every edge that is neither bent nor ripped.
- `FlangeBend { face }` is the inside and outside of a bend and
  `FlangeFlank { side }` its two ends, with the picked edge as their parent.
  Two picked edges that share a name have numbers, as for Flange.
- `FlangeRelief { side, wall }` is a wall of a relief, with the picked edge and
  the wall it is cut into as parents.
- `SheetRip` is the end of a wall at an edge, with that wall and the other one
  as parents, each by its face outside. At a blunt inward corner the end of the
  floor beside the corner has the wall past the corner as a third parent.

An edge has a direction of its own: it runs as the face outside of one of its
walls has it on its left, that of the face with the smaller name. The start and
end in the names follow it. The wall of a shared relief that lies across both
bends is named after the one of the two edges with the smaller name. An edge is
held by its line with the smallest name, and by the first piece of that along
its direction where a slot splits it. So the names depend neither on the numbers
nor on the order of the picks, the line clicked or the face that stays. A later step that used a sharp edge which is now bent or ripped asks
for a new pick.

## How it builds

- Each build reads the walls from the picked face. The thickness is the
  distance to the nearest flat face behind it that is at least half as large. A
  neighbor counts as a wall when another face lies as far behind it and the two
  meet the picked wall's back along a line too.
- One cut opens every edge a little, which leaves each wall as a plate of its
  own, with its names. Then each plate alone is trimmed at its edges: for a rip
  so much that the insides end Corner gap apart, for a bend up to where it
  starts. Each wall ends square to itself. A trim never touches the wall across,
  which matters where walls meet slanted.
- A plate that still holds another wall, or anything else that reaches past it
  at its rim or in a hole, fails the step, so no edge the search couldn't read is
  passed over in silence.
- The largest piece the cuts leave of a wall is its plate. Any other piece fails
  the step, unless it is thinner than 0.01 mm and smaller than 0.01 mm³, or lies
  wholly in what was cut away, where the kernel sometimes leaves it.
- Before the first cut the outline of both walls is followed from each end of an
  edge to where the bend starts or the rip ends. A wall that isn't there is a
  strip that would go whole, and fails the step.
- What is left of both walls at a bend line gives the length of the bend, so a
  slot splits it. Then each plate gets its reliefs, and the bends, from their
  exact section, are joined to all plates in one go.
- At an inward corner the cuts of both edges into the floor end on the line
  where they meet, so no sliver of floor is left between them and no relief is
  needed there. At a blunt one that line can lie before the corner, as a bend is
  cut back further than a rip. The bend then goes on to the corner all the same,
  and the floor gets a square end there. Only with a Corner gap of a few
  hundredths of a millimeter a relief is cut beside it.
- Two bends that meet at the corner of a wall share one relief, and each starts
  as far from the corner as Relief is wide. Where the walls of the relief would
  meet deeper than twice that, it ends as deep as it is wide.
- The proposal and the warning lay the walls out flat around the picked face:
  the outline of each wall, cut back at the edge it hangs on to where the bend
  starts and at all others as for a rip, turned into the plane of the wall it
  hangs on and moved by the length of the bend, with the K factor 0.44 Flat
  pattern starts with. Two walls that share more than a hundredth of a millimeter
  overlap. A hole counts as free room. The bends themselves and the reliefs are
  left out of this.
- The proposal hangs one wall after the other. When a wall lies free on none of
  its edges, it goes back and tries the next edge of the wall before, up to
  10,000 tries. Walls that touch no others but the picked one and each other, like
  those of a hole, are tried by themselves first. When they never lie free the
  search ends there.
- The join is judged by its volume and by points in the bends, and tried again
  with a tolerance of 0.0001 mm. One that leaves two bodies fails the step.
- A step that fails leaves the body as it was.

## Decisions

1. One click proposes everything, since a first time user doesn't know which
   edges a box needs.
2. The proposal is stored and not made anew by each build, so a change of an
   earlier step never bends another edge without a word.
3. Rips have no field. An edge that isn't bent is ripped, and nothing else could
   happen to it.
4. One relief number for width and depth, and only square ones. Flange has more
   where the look of a tab's corner matters.
5. The sheet keeps the outside size of the body. A box becomes the tray that
   Flange makes flush with the same numbers.
6. Two walls on the same spot warn and don't fail the step. The bent part is
   right and can be exported, only its flat sheet isn't, and the next click on an
   edge may settle it.

## Left out

- Cutting a sheet that can't lie flat into two parts.
- Round reliefs, a relief width apart from its depth, a gap per edge.
- Rips where one wall covers the end of the other.
- Drag handles and Convert to sheet on the suggestion bar.
