# Sketch Trim and Extend

Scope: the Trim and Extend tools of the sketch's Modify group. How a
trimmed line keeps its id and constraints is in `naming.md` section 11.

## Trim

- Trim acts only on the editable curve under the cursor (within the entity
  snap radius). Clicks on empty space do nothing. A text says to work on the
  line below it.
- Trim removes the piece between the crossings around the click (a circle
  becomes an arc, an ellipse an elliptical arc), keeps the id on the piece at
  the start and holds each new end on the curve that cut it. A new end takes a
  point already there, but not one that moves with a pattern measured from the
  trimmed curve (`sketch-patterns.md` section 1).
- Construction curves cut and get trimmed too. Both pieces of a split
  construction curve stay dashed and form no regions.
- Trimming a circle changes no other piece of the sketch, so bodies built
  on the regions beside the removed piece stay as they are.
- What is left of a spline runs exactly where it ran. Points held on it and
  Tangents along it go with the part they lie on, and those on the removed
  piece go (`sketch-splines.md`, Trim and Extend). A length dimension on an arm
  the cut shortens goes too.
- A line, arc or spline crossing nothing, or a circle crossed at most once, is
  deleted.
- A removed end another curve still uses stays, held on the trimmed curve,
  and a removed end hands its constraints and dimensions to the point it
  was coincident with, each keeping its place in the list and so its
  name (`SketchChange::SetConstraint`), else they go and a notice names the user ones
  ("Trim removed Distance 12 mm"), in the same undo step. The notice also
  names the patterns, polygons and fillets that go with the trimmed curve
  (`sketch.md`, What an edit takes along).
- A circle's diameter dimension stays on the arc as its radius, so an
  expression is halved in the same undo step (`pipe+2*wall` becomes
  `(pipe+2*wall)/2`, `Step::halved_by`) and the arc keeps the circle's size.
- A trimmed line whose removed end held its direction keeps it as
  Horizontal or Vertical, when that takes freedom
  (`sketch_solve::taking_freedom`).
- While Trim is armed the piece a click removes draws in `DANGER`.

## Extend

- Extend acts only on the editable line, arc, elliptical arc or spline under
  the cursor (within the entity snap radius). Clicks on empty space do nothing.
- It moves the nearer end of a line or arc along its line, circle or ellipse
  to the first curve it meets. A spline runs straight on from its nearer end to
  a new point there, and its old end stays one of its points. An arm that gets
  shorter loses its length dimension, as in Trim.
- An end held on a curve, as Trim leaves it on the curve that cut it, lets go
  of that curve when that keeps it from the hit.
- If the constraints conflict or pull the end away from the hit, Extend
  leaves the sketch and undo history alone and says why. A driven
  measurement follows the new length. In a sketch that already fails to
  solve the end goes to the curve, and the sketch keeps its error.
- While Extend is armed the piece a click adds draws like a drawing
  preview (`sketch_mode::edit_preview`).

## Patterns and polygons

- Trim and Extend change no pattern copy and no projected curve. A click on one
  that takes no other curve says "Copies and projected curves stay as they are.
  Trim or extend the curves that meet them instead."
- Trim and Extend skip a polygon's geometry with a notice naming Take
  control (`sketch-polygons.md`).
