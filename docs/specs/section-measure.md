# Section and Measure

Scope: the Section and Measure tools, which both workspaces share with the
view controls (`crates/cadara/src/analysis.rs`). How sections are saved is
in `saved-format.md` section 6, how edges behind a cap pick in
`picking.md`.

## Measure

- Measure (`U`) picks faces, edges and, within 16 px, their ends and centers as
  points.
- A click on an edge's middle measures the edge (length, radius of an
  arc), one on a flat face the face.
- Parts selected in an Assembly count as picks, and two of them measure
  their minimum distance.
- A pick after two starts a new measurement, like Fusion.
- Esc drops Measure's picks, the next Esc closes it.

## Sections

- Sections are saved per user in `PersistentUserData`, outside undo like
  the camera.
- Each one is a row with an eye in the Sections panel, between Design and
  Parts in a Part and after Joints in an Assembly, shown once one exists.
- Shown sections cut together: the view keeps what every plane keeps. At
  most six cut at once, the open draft first, and the rows of the others
  say so.
- Section (`V`) opens the panel on a new section, a double-click or the row
  menu (Edit, Show or Hide, Delete) on a saved one.
- The panel edits a draft: Accept saves it and shows it, Cancel drops the
  changes, Esc stops picking a plane or closes an unchanged panel.
- Its Plane field has the origin planes as XY, XZ and YZ buttons under it
  like Datum's, so a plane inside the body picks too.
- Picking a plane sets the offset through the middle of the box around the
  model built to its end, along the plane's normal (into the body for a
  face), and hides the side toward the camera, so the cut shows its cap
  like Fusion's.
- The row being edited greys its eye. A row shows lost only when its face
  or datum is missing from the model built to its end, not while it is
  hidden or edited.

## Caps

- Caps draw warm paper with hatching at a different angle per plane, and a
  dark outline where the planes cut the faces and where two caps meet.
- Caps never pick.
- A sketch's slice shows a plain light slab instead.
- Caps and the slab sit just behind their plane in depth: edges on or in
  front of the plane draw over them, and what lies deeper in the cut solid
  hides behind them.
