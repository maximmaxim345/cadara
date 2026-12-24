# Sketch Trim and Extend

Scope: the Trim and Extend tools of the sketch's Modify group. How a
trimmed line keeps its id and constraints is in `naming.md` section 11.

## Trim

- Trim acts only on the editable line, arc or circle under the cursor
  (within the entity snap radius). Clicks on empty space do nothing.
- Trim removes the piece between the crossings around the click (a circle
  becomes an arc), keeps the id on the piece at the start and holds each
  new end on the curve that cut it. A new end takes a point already there,
  but not one that moves with a pattern measured from the trimmed curve
  (`sketch-patterns.md` section 1).
- Construction curves cut and get trimmed too.
- Trimming a circle changes no other piece of the sketch, so bodies built
  on the regions beside the removed piece stay as they are.
- A line or arc crossing nothing, or a circle crossed at most once, is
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

- Extend acts only on the editable line, arc or circle under the cursor
  (within the entity snap radius). Clicks on empty space do nothing.
- It moves the nearer end of the line or arc along its line or circle to
  the first curve it meets.
- While Extend is armed the piece a click adds draws like a drawing
  preview (`sketch_mode::edit_preview`).

## Patterns and polygons

- Trimming or extending a pattern copy does nothing
  (`sketch-patterns.md`).
- Trim and Extend skip a polygon's geometry with a notice naming Take
  control (`sketch-polygons.md`).
