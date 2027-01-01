# Flat pattern

Scope: the Flat pattern tool of a Part. It lays a body made of bent sheet
flat, shows its size and its bends, and writes the outline as a DXF file for
a laser cutter. A flat face or a sketch goes into a DXF file without it
(`export.md`, DXF).

There is no sheet metal mode and no sheet metal body. The tool reads the
finished body, so any step may have made it, also a STEP import, and a hole
or a cut added after the bends is in the flat sheet. It changes nothing about
the body.

## 1. What it takes

A body lies flat when it is one sheet of one thickness: flat parts joined by
round bends whose inside and outside turn around one axis. In Hinagata that is
an extruded profile with its corners rounded inside by the bend radius `r`
and outside by `r` plus the thickness, which the Contour flange step makes
from an open curve (`contour-flange.md`), the Flange step at the edges of a
sheet (`flange.md`) and the Convert to sheet step from a hollow body
(`convert-to-sheet.md`).

Anything else is refused with the reason, and the faces it is about light up
in the view. A wrong flat sheet costs material, so nothing is guessed. Sizes
in a reason read in the document's unit ("The sheet is 0.07874 in at the base
face, but 0.15748 in here."):

| On the part | What the dialog says |
|---|---|
| A corner without its radii | "This edge has no bend. Round it inside by 2 mm and outside by 4 mm with Fillet. Convert to sheet bends the edges of a hollow part at once." |
| Rounded on one side only, or with other radii | "The outside of this bend doesn't follow its inside, which has a radius of 2 mm. Round it outside by 4 mm with Fillet." |
| A corner that is a piece of a ball or a ring | "This corner is stretched, not bent. Cut a relief there first." |
| A part of which the flat sheet would leave out more than half | "This part is not one bent sheet: its flat pattern would leave out 58 % of it. Pick another base face, or export a flat face of it as DXF." |
| A tube or a frame with no gap | "The sheet closes on itself. Cut it open first." |
| A bend that goes round nearly the whole way | "This bend goes further around than can be laid flat." |
| Two tabs side by side on one edge, bent by different angles with no gap between them | "Two tabs bend by different angles from one edge. Cut a gap between them." |
| Flat parts that would lie on one another, also where narrow flanges cross | "These parts of the sheet overlap once unfolded. Trim one of them before exporting." |
| A flat part or a bend of another thickness, on whichever side the step between them lies, as where a flange of 2 mm is joined to a plate of 3 mm | "The sheet is 2 mm at the base face, but 3 mm here." |
| A bend that follows a curve, a cone | Named as such |
| A rib or boss that reaches the edge of the sheet, a tab that touches one with another radius or bent the other way | "This stands on the sheet at its rim, so where the sheet ends is unclear." |
| A rim rounded on both sides | "This rim is rounded on both sides. Suppress this rounding first." |

A step of the part that fails is named first, as in the Export dialog
(`export.md`), since the sheet lacks what it does.

A warning says what to look at before the sheet is cut. The dialog still
writes the file, and the places of every warning are marked in the view:

| On the part | In the file |
|---|---|
| An opening that runs into a bend | Its larger size, so a bolt still fits after bending. "1 opening across a bend is up to 0.8 mm wider on one side of the sheet. The file has the larger size." |
| A hole inside a bend, a slot from the rim that ends in one | The same |
| An opening cut at a slant, also a round hole drilled straight through a flat part whose middle is already in the bend | Its shape on the side of the base face |
| Two openings that lead to one on the other side | All of them. "1 opening leads to an opening on the other side that another one leads to as well. Check the shape in the file." |
| A hole or a pocket of the other side that runs out at the rim | Nothing of it. "1 opening on the other side runs out at the rim, which the file doesn't show." |
| A slanted rim | The outline on the side of the base face |
| A sheet that ends in a bend | The outline on the side of the base face |
| Two bends that meet in a point | Both. "Two bends meet here. Cut a relief of about 2 mm." |
| Material between the two sides that reaches past the edge, like a pin | The outline without it. "Material past the edge is left out." |
| A step at the rim that makes the sheet thinner | The outline without it |
| More than 0.5 % more or less material than the flat sheet, whatever the notes say | "The flat sheet leaves out 12 % of the part. The other notes say why." or "The flat sheet has 1.6 % more material than the part. …". Where the notes don't account for all of it, to 0.5 %, it ends with "The other notes don't explain all of it, check the outline." |
| Pieces that don't hang together with the one laid flat | Only the piece with the base face |

Everything else on a flat part, like pockets, countersinks and bosses,
follows the table in `export.md` with its notes, except a hole through a part
that stands on the sheet, as in a bushing or a pressed-in nut. Where it is clear
all the way the file has it at its narrowest size, and the warning about it
only shows where it is not.

Two flanges on one edge with a gap between them that are bent by different
angles are two bends, each with its own row and its own length. A bend that an
opening splits stays one.

## 2. The flat length

Each bend adds `angle * (r + K * t)` to the length, with `r` its inside
radius, `t` the thickness and the angle in radians. Flat parts keep their
size.

- `K factor` says how far from the inside of a bend the material keeps its
  length, from 0 at the inside face to 0.5 in the middle. It depends on the
  material, the radius and the tool, so the shop that bends the part knows
  it. It starts at 0.44 and holds for every bend of the body.
- The field takes 0 to 1. Above 0.5 the dialog adds "Tables that follow DIN
  6935 give twice the K factor. Halve a value taken from one."
- By hand: an angle of 2 mm sheet with outside legs of 40 and 60 mm and an
  inside radius of 2 mm has flat parts of 36 and 56 mm. The bend adds
  1.571 * 2.88 = 4.52 mm at 0.44, together 96.52 mm.

## 3. The dialog

`Flat pattern` is a tool of the Inspect group, a suggestion for a selected
part and an entry in the menu of a part's row. The tool search finds it by
"sheet metal", "unfold", "unbend", "k factor" and "development" too. While a
step is open the tool is greyed with "Press Accept or Cancel in the open
dialog first" and the menu entry with "Close the open dialog first". Without a
body the tool is greyed with "Make a body first".

- It opens on the selected part, on the part of the selected faces and
  edges, or on the only part. With several parts and none selected it asks:
  "Pick a flat face of the part to lay flat." A click on a part's row while
  it is open lays that part flat.
- The first line is the size of the box around the flat outline and the
  thickness, in the document's unit: "96.52 x 30 mm, 2 mm thick". On a phone
  the short sheet shows it with the base face, `Export DXF` and the K factor,
  and `All inputs` the rest.
- `Base face` is the flat face that stays where it is. The sheet lies in its
  plane, seen from outside the part. Without a pick it is the largest flat
  face. One flat face selected before the tool opens becomes the base face.
  The field picks another one, and its `x` goes back to the largest. A
  curved face is refused with "The base face has to be flat. Pick a flat
  face."
- `Bends` lists each bend with its angle, up or down as the sheet is seen,
  and its inside radius ("1. 90° up", "Inside radius 2 mm"). A bend that a slot
  splits is one row. Resting on a row lights the bend on the part and on the
  flat sheet, and a press keeps it lit.
- `Export DXF` writes the file, `Bend lines` says whether the bends are in
  it. It stays as set until the app closes.
- While the rollback marker is not at the end of the Design tree, the sheet
  is that of the part as the view shows it. "Shows the part as rolled back,
  later steps are missing." stands below `Export DXF` then.
- The part stays folded in the view. The flat outline is drawn in the plane
  of the base face with a dashed line through the middle of each bend, and a
  fit takes both in.
- A typed K factor counts once typing rests for 300 ms, and at once with Enter
  or when the field loses the focus. Enter accepts the dialog when nothing
  typed waits.
- The size, the bends and the outline in the view are always those of the
  choices in the dialog. After a change they go away until the new sheet is
  there, and the rows of the bends keep their place with only their number. "The model is still building." shows while the part builds and
  "Laying the part flat." while the sheet is worked out, with Accept and
  `Export DXF` greyed.

Accept saves the base face and the K factor of that body. `Export DXF` saves
them too once the file is written, so the file and the project agree. Closing
the file picker saves nothing. Cancel saves nothing. Esc stops picking the
base face first, then closes the dialog like Cancel. Opening a step, a
sketch, Measure, Section or Export closes it without saving. While a question
like "Delete Sketch 1?" is open, Enter answers that, and with a step's row
selected it edits the step.

With view only access (`sessions.md` section 3) the dialog opens, works
and exports, and nothing is saved: Accept is greyed, and a line reads "Robin
gave you view only access. The choices here are not saved."

What is saved is one entry per body in the Part (`saved-format.md`), which
Undo takes back as "set flat pattern". The flat outline itself is never
saved. When the base face is gone after an edit the dialog says "The base
face is no longer in the part." with `Pick again`. When another face was
found in its place (`naming.md`), it warns "The base face was repaired from
its position, check it." or "from its neighbors", marks the face and offers
`Pick again`, since another base can turn the sheet over. A body that takes the
place of another keeps its entry like its name.

## 4. The file

- Named after the document, or after the part when there are several, with
  "flat pattern" behind it ("Bracket flat pattern.dxf"). What no file name can
  hold becomes `-`, so "Bracket L/R" gives "Bracket L-R flat pattern.dxf".
- The outline and the openings are on the layer `CUT`, pockets on `POCKET`,
  as `export.md` says. With `Bend lines` on, the middle of each bend is a
  line on `BEND_UP` (green) or `BEND_DOWN` (red). It is cut where an opening
  crosses it. Some machines cut every line in a file, so check that yours
  leaves these layers out, or turn `Bend lines` off.
- Lines and circles on flat parts stay lines and circles. On a bend, an edge
  along it or straight around it becomes a line. Any other curve there
  becomes short lines at most 0.01 mm off.
- A straight side that runs over bends is one line.

## 5. Limits

- One K factor per body, no bend allowance or deduction and no table.
- A bulge in the middle of the rim that no edge outlines is only noticed by
  the material it adds, so one below 0.5 % of the part is not.
- Cones, rolled tubes and hems pressed flat are refused. A hem with a small
  radius works.
- An Assembly has no Flat pattern tool. Open the part, or edit it in place.
- In History the tool is greyed, as it saves its choices. A flat face of an
  earlier state can still be exported as DXF (`export.md`).
- In a part edited in place the flat sheet has the values of that placement,
  while the base face and the K factor are the part's own.
